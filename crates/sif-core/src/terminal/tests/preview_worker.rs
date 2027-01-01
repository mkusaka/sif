use std::os::unix::ffi::OsStringExt;
use std::thread::JoinHandle;

use sif_util::util_unix::Executor;

use super::*;
use crate::actions::{Action, ActionType};
use crate::terminal::Req;
use crate::terminal::placeholder::PlusList;

struct Worker {
    pane: Arc<PaneShared>,
    events: Arc<EventBox<ReqEvent>>,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    fn new() -> Self {
        let pane = Arc::new(PaneShared {
            id: PaneId::Primary,
            requests: EventBox::new(),
            command: Mutex::new(None),
            stopping: AtomicBool::new(false),
        });
        let events = Arc::new(EventBox::new());
        let config = PreviewWorkerConfig {
            req_box: Arc::clone(&events),
            cmd_wait: Arc::new(CommandWait::default()),
            metrics: TextMetrics::new(8, false),
            unicode: true,
        };
        let thread_pane = Arc::clone(&pane);
        let join = thread::spawn(move || {
            // These tests exercise process management after placeholder expansion.
            thread_pane.run_with(config, |job| {
                Ok(ExpandedCommand {
                    command: job.template.clone().into(),
                    temp_files: Vec::new(),
                })
            });
        });
        Self {
            pane,
            events,
            join: Some(join),
        }
    }

    fn enqueue(&self, generation: u64, command: &str) -> Arc<PreviewCancel> {
        let canceled = Arc::new(PreviewCancel::default());
        let request = PreviewRequest {
            canceled: Arc::clone(&canceled),
            generation,
            command: PlaceholderJob {
                template: command.to_owned(),
                strip_ansi: false,
                delimiter: Default::default(),
                print_sep: "\n".to_owned(),
                force_plus: false,
                query: String::new(),
                all_items: PlusList {
                    current: Some(PlaceholderItem::Empty),
                    ..PlusList::default()
                },
                last_action: Action::new(ActionType::Start),
                prompt: String::new(),
                executor: Arc::new(Executor::new("sh -c")),
            },
            env: vec![
                "PATH=/usr/bin:/bin".into(),
                std::ffi::OsString::from_vec(b"RAW=\xff".to_vec()),
            ],
        };
        self.pane
            .requests
            .set(PaneEvent::Enqueue(Box::new(request)));
        canceled
    }

    fn next_display(&self, want: impl Fn(&PreviewEvent) -> bool) -> PreviewEvent {
        let key = Req::PreviewDisplay(PaneId::Primary);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if self.events.peek(key) {
                let event = self.events.wait(|events| events.remove(&key));
                if let Some(ReqEvent::PreviewDisplay(event)) = event
                    && want(&event)
                {
                    return event;
                }
            } else {
                thread::sleep(Duration::from_millis(5));
            }
        }
        panic!("preview output did not arrive");
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.pane.stop();
        let result = self.join.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
        }
    }
}

#[test]
fn preview_worker_streams_clears_and_preserves_bytes() {
    let worker = Worker::new();
    worker.enqueue(
        7,
        "printf 'old\\nignored\\033[2Jrow\\033D'; printf '%s' \"$RAW\" >&2",
    );
    let event = worker.next_display(|event| event.result.spinner.is_empty());
    assert_eq!(event.generation, 7);
    assert_eq!(event.result.version, 2);
    assert!(event.result.cleared);
    assert!(event.result.empty_item);
    assert_eq!(
        event.result.lines.as_ref(),
        [Arc::from(&b"row\n"[..]), Arc::from(&b"   \xff"[..])]
    );
}

#[test]
fn preview_worker_cancels_after_output_eof() {
    let worker = Worker::new();
    let canceled = worker.enqueue(1, "printf 'done\\n'; exec sleep 15 >&- 2>&-");
    let output = worker.next_display(|event| event.result.spinner.is_empty());
    assert_eq!(output.result.lines.as_ref(), [Arc::from(&b"done\n"[..])]);
    worker.enqueue(2, "printf latest");
    canceled.cancel();
    let output = worker.next_display(|event| event.generation == 2);
    assert_eq!(output.result.lines.as_ref(), [Arc::from(&b"latest"[..])]);
}

#[test]
fn preview_worker_cancels_and_coalesces_pending_commands() {
    let worker = Worker::new();
    let canceled = worker.enqueue(1, "printf 'first\\n'; exec sleep 15");
    let event = worker.next_display(|event| !event.result.spinner.is_empty());
    assert_eq!(event.generation, 1);
    assert_eq!(event.result.lines.as_ref(), [Arc::from(&b"first\n"[..])]);

    worker.enqueue(2, "printf discarded");
    worker.enqueue(3, "printf latest");
    canceled.cancel();
    let event =
        worker.next_display(|event| event.generation == 3 && event.result.spinner.is_empty());
    assert_eq!(event.result.version, 2);
    assert_eq!(event.result.lines.as_ref(), [Arc::from(&b"latest"[..])]);
}
