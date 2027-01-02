use std::collections::{HashSet, VecDeque};
use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sif_tui::{BorderShape, Event, EventType, Input, LightInput, Renderer, Window};
use sif_util::eventbox::Events;
use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGWINCH};
use signal_hook::iterator::{Handle as SignalHandle, Signals};

use crate::actions::{Action, ActionType, BindingEvent, process_execution};
use crate::constants::{
    EXIT_BECOME, EXIT_ERROR, EXIT_INTERRUPT, EXIT_NO_MATCH, EXIT_OK, SPINNER_DURATION,
};
use crate::events::{Event as CoreEvent, QuitSignal, ReloadCommand};
use crate::options::{InfoStyle, TRACK_DISABLED};
use crate::server::{ListenAddress, start_http_server};

use super::exec::VersionedCallback;
use super::layout::{WindowId, print_label};
use super::list::block_wait;
use super::placeholder::has_preview_flags;
use super::preview::{PaneId, PreviewDrag, PreviewRefresh, PreviewWorkerConfig};
use super::{
    JumpMode, LockedState, Req, ReqEvent, SearchRequest, Shared, State, Terminal, WithNthSpec,
    is_terminal_event,
};

#[cfg(test)]
#[path = "tests/list_actions.rs"]
mod list_actions_tests;
#[cfg(test)]
#[path = "tests/list_updates.rs"]
mod list_updates_tests;
#[cfg(test)]
#[path = "tests/event_loop.rs"]
mod tests;

const MAX_FOCUS_EVENTS: usize = 10_000;

pub(super) enum LoopEvent {
    Key(Event),
    Internal(Event),
    Timer {
        interval: u32,
        accepted: mpsc::Sender<()>,
    },
    Server {
        actions: Vec<Action>,
        accepted: mpsc::Sender<()>,
    },
    Callback(VersionedCallback),
    Wake,
    Shutdown,
}

pub(super) enum Startup {
    Render(Option<usize>),
    Shutdown,
}

pub(super) struct LoopChannels {
    pub start: mpsc::SyncSender<Startup>,
    pub inbox: mpsc::Sender<LoopEvent>,
    receivers: Mutex<Option<LoopReceivers>>,
    lifecycle: Mutex<LoopLifecycle>,
    lifecycle_changed: Condvar,
}

struct LoopLifecycle {
    stopped: bool,
    reading: bool,
}

struct LoopReceivers {
    start: mpsc::Receiver<Startup>,
    inbox: mpsc::Receiver<LoopEvent>,
}

impl LoopChannels {
    pub fn new() -> Self {
        let (start, started) = mpsc::sync_channel(1);
        let (inbox, events) = mpsc::channel();
        Self {
            start,
            inbox,
            receivers: Mutex::new(Some(LoopReceivers {
                start: started,
                inbox: events,
            })),
            lifecycle: Mutex::new(LoopLifecycle {
                stopped: false,
                reading: true,
            }),
            lifecycle_changed: Condvar::new(),
        }
    }

    pub fn send(&self, event: LoopEvent) {
        // Input, timers and background work may finish after loop shutdown.
        let _ = self.inbox.send(event);
    }

    fn stop(&self) {
        self.lifecycle.lock().unwrap().stopped = true;
        self.lifecycle_changed.notify_all();
    }

    fn wait_until(&self, deadline: Instant) -> bool {
        let (lifecycle, _) = self
            .lifecycle_changed
            .wait_timeout_while(
                self.lifecycle.lock().unwrap(),
                deadline.saturating_duration_since(Instant::now()),
                |state| !state.stopped,
            )
            .unwrap();
        !lifecycle.stopped
    }

    pub(super) fn set_reading(&self, reading: bool) {
        let mut state = self.lifecycle.lock().unwrap();
        if std::mem::replace(&mut state.reading, reading) != reading {
            self.lifecycle_changed.notify_all();
        }
    }

    fn run_spinner(&self, shared: &Shared) {
        let mut state = self.lifecycle.lock().unwrap();
        loop {
            state = self
                .lifecycle_changed
                .wait_while(state, |state| !state.stopped && !state.reading)
                .unwrap();
            if state.stopped {
                break;
            }
            let (next, timeout) = self
                .lifecycle_changed
                .wait_timeout_while(state, SPINNER_DURATION, |state| {
                    !state.stopped && state.reading
                })
                .unwrap();
            state = next;
            if timeout.timed_out() && !state.stopped && state.reading {
                drop(state);
                shared.request(Req::Info);
                state = self.lifecycle.lock().unwrap();
            }
        }
    }
}

struct SignalWorker(SignalHandle, Option<JoinHandle<()>>);

impl Drop for SignalWorker {
    fn drop(&mut self) {
        self.0.close();
        if let Some(worker) = self.1.take() {
            let _ = worker.join();
        }
    }
}

pub(super) fn suspend_process_group() {
    let _ = rustix::process::kill_current_process_group(rustix::process::Signal::TSTP);
}

#[derive(Clone, Default)]
pub(super) struct QuerySnapshot {
    pub input: String,
    pub override_query: Option<Arc<[char]>>,
}

impl QuerySnapshot {
    pub fn same_override(&self, other: Option<&Arc<[char]>>) -> bool {
        match (&self.override_query, other) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl PartialEq for QuerySnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.input == other.input && self.same_override(other.override_query.as_ref())
    }
}

/// Binding identity survives unbind/rebind, `trigger` and `wait` without
/// aliasing mutable actions across queues. Equal arguments on two keys rotate
/// independently (as do duplicate actions within a binding).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) struct ActionSlot {
    pub event: BindingEvent,
    pub index: usize,
}

#[derive(Clone)]
pub(super) struct Invocation {
    pub action: Action,
    pub slot: Option<ActionSlot>,
}

impl From<Action> for Invocation {
    fn from(action: Action) -> Self {
        Self { action, slot: None }
    }
}

/// The single binding interpreter. Per-iteration data lives here too so an
/// async callback can use exactly the same action path as a key or binding.
pub(super) struct EventLoop<'a> {
    pub locked: LockedState<'a>,
    inbox: mpsc::Receiver<LoopEvent>,
    deferred: VecDeque<LoopEvent>,
    barrier: mpsc::SyncSender<()>,
    pub requests: Vec<Req>,
    pub looping: bool,
    pub becoming: bool,
    pub loop_index: u64,
    pub changed: bool,
    pub resume_search: bool,
    pub previous_query: QuerySnapshot,
    pub paste_start: Option<QuerySnapshot>,
    pub accepted_input: String,
    pub previous_cx: usize,
    pub previous_version: i64,
    pub query_changed: bool,
    pub with_nth: Option<Arc<WithNthSpec>>,
    pub new_command: Option<ReloadCommand>,
    pub denylist: Vec<i32>,
    pub in_bg_callback: bool,
    pub callbacks: Vec<VersionedCallback>,
    pub event: Event,
    timer_interval: Option<u32>,
    pub actions: Vec<Invocation>,
    pub current_action_slot: Option<ActionSlot>,
    pub triggering: HashSet<BindingEvent>,
    pub beof: bool,
    pub drag: Option<PreviewDrag>,
    pub bar_dragging: bool,
    pub was_down: bool,
    pub previous_mouse: Option<(i32, i32)>,
    pub need_barrier: bool,
    pub primary_inherits_alternative: bool,
    pub mouse_binding_ran: bool,
    pub native_zoom_queued: bool,
}

impl Terminal {
    pub(super) fn start_server(&self) -> io::Result<()> {
        let Some(address) = self.0.config.listen_addr.as_ref() else {
            return Ok(());
        };
        let (send, recv) = mpsc::sync_channel(99);
        let weak = Arc::downgrade(&self.0);
        let (listener, port) = start_http_server(
            ListenAddress {
                host: address.host.clone(),
                port: address.port,
                sock: address.sock.clone(),
            },
            send,
            move |params| {
                weak.upgrade()
                    .map_or_else(String::new, |shared| Terminal(shared).dump_status(params))
            },
        )?;
        let weak = Arc::downgrade(&self.0);
        std::thread::spawn(move || {
            while let Ok(actions) = recv.recv() {
                let Some(shared) = weak.upgrade() else {
                    break;
                };
                let (accepted, ack) = mpsc::channel();
                if shared
                    .channels
                    .inbox
                    .send(LoopEvent::Server { actions, accepted })
                    .is_err()
                {
                    break;
                }
                drop(shared);
                if ack.recv().is_err() {
                    break;
                }
            }
        });
        let mut state = self.0.state.lock().unwrap();
        state.listener = Some(listener);
        state.listen_port = (port != 0).then_some(port);
        Ok(())
    }

    /// Called once from the coordinator's terminal thread.
    pub fn run_loop(&self) -> io::Result<()> {
        let shared = &self.0;
        let LoopReceivers { start, inbox } = shared
            .channels
            .receivers
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "terminal loop already started",
                )
            })?;
        let Ok(Startup::Render(items)) = start.recv() else {
            drop(inbox);
            shared.state.lock().unwrap().listener.take();
            shared.notify_exit(EXIT_INTERRUPT, None);
            return Ok(());
        };
        drop(start);
        if shared.req_box.peek(Req::Quit) {
            drop(inbox);
            shared.state.lock().unwrap().listener.take();
            shared.notify_exit(EXIT_INTERRUPT, None);
            return Ok(());
        }
        let mut input = shared
            .input
            .lock()
            .unwrap()
            .take()
            .expect("terminal input not started");
        let init = sif_util::trace_measure!(
            "startup_initialize_terminal",
            shared.start_signals().and_then(|signals| {
                shared.init_terminal(items, &mut input)?;
                Ok(signals)
            })
        );
        let _signals = match init {
            Ok(signals) => signals,
            Err(err) => {
                drop(inbox);
                shared.state.lock().unwrap().listener.take();
                shared.notify_exit(
                    EXIT_ERROR,
                    Some(io::Error::new(err.kind(), err.to_string())),
                );
                return Err(err);
            }
        };
        for req in [Req::Prompt, Req::Info, Req::Header, Req::Footer] {
            shared.request(req);
        }
        if !shared.config.init_delay.is_zero() {
            let shared = Arc::clone(shared);
            let deadline = Instant::now() + shared.config.init_delay;
            thread::spawn(move || {
                if shared.channels.wait_until(deadline) {
                    shared.request(Req::Activate);
                }
            });
        }
        {
            let shared = Arc::clone(shared);
            thread::spawn(move || shared.channels.run_spinner(&shared));
        }
        let render = {
            let shared = Arc::clone(shared);
            thread::spawn(move || shared.render_loop())
        };
        let (permit, barrier) = mpsc::sync_channel(1);
        let keys = {
            let shared = Arc::clone(shared);
            thread::spawn(move || shared.read_keys(input, barrier))
        };
        shared.start_timers();
        let result = EventLoop::new(shared, inbox, permit).run();
        if result.is_err() {
            shared.request(Req::Fatal);
        }
        let render_result = render.join();
        shared.cancel_input.stop();
        keys.join().expect("input worker panicked");
        render_result.map_err(|_| io::Error::other("render worker panicked"))?;
        result
    }
}

impl Shared {
    fn init_terminal(
        &self,
        adaptive_items: Option<usize>,
        input: &mut LightInput,
    ) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if let Some(items) = adaptive_items {
            let fit = state.adaptive_height_fn(&self.config.tty_in, items as i32)?;
            state.renderer.resize(fit);
        }
        state.renderer.init(input)?;
        state.term_size = state.renderer.size();
        state.resize_windows(&self.config, None, false);
        let super::State {
            windows, renderer, ..
        } = &mut *state;
        windows.get_mut(WindowId::List).erase(renderer);
        Ok(())
    }

    fn start_timers(self: &Arc<Self>) {
        let intervals: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .binding
            .keymap
            .keys()
            .filter_map(|key| match *key {
                BindingEvent::Every(interval) => Some(interval),
                _ => None,
            })
            .collect();
        for interval in intervals {
            let shared = Arc::clone(self);
            thread::spawn(move || {
                let period = Duration::from_millis(u64::from(interval));
                let mut next = Instant::now() + period;
                while shared.channels.wait_until(next) {
                    // Advance before awaiting the acknowledgement: a slow
                    // consumer gets one pending tick, then resumes the cadence.
                    let elapsed = Instant::now().saturating_duration_since(next);
                    let remaining = period.as_nanos() - elapsed.as_nanos() % period.as_nanos();
                    next += elapsed + Duration::from_nanos(remaining as u64);
                    let (accepted, ack) = mpsc::channel();
                    if shared
                        .channels
                        .inbox
                        .send(LoopEvent::Timer { interval, accepted })
                        .is_err()
                        || ack.recv().is_err()
                    {
                        break;
                    }
                }
            });
        }
    }

    fn read_keys(self: Arc<Self>, mut input: LightInput, barrier: mpsc::Receiver<()>) {
        while barrier.recv().is_ok() && self.running.load(Ordering::Acquire) {
            // Shutdown must be able to release this read even without a server.
            let event = input.get_char(true);
            #[cfg(feature = "profiling")]
            sif_util::trace::instant("key_decoded");
            if !self.running.load(Ordering::Acquire)
                || self.channels.inbox.send(LoopEvent::Key(event)).is_err()
            {
                break;
            }
        }
    }

    fn render_loop(self: Arc<Self>) {
        struct NotifyPanic<'a>(&'a Shared);
        impl Drop for NotifyPanic<'_> {
            fn drop(&mut self) {
                if thread::panicking() {
                    self.0
                        .notify_exit(EXIT_ERROR, Some(io::Error::other("render worker panicked")));
                }
            }
        }
        let _notify_panic = NotifyPanic(&self);
        loop {
            let batch = self.req_box.wait(std::mem::take);
            if batch.is_empty() {
                continue;
            }
            let result = LockedState::lock(&self, true).render_batch(batch);
            if let Some(code) = result {
                self.notify_exit(code, None);
                return;
            }
        }
    }

    fn notify_exit(&self, code: i32, err: Option<io::Error>) {
        self.running.store(false, Ordering::Release);
        self.channels.stop();
        self.cancel_input.stop();
        self.channels.send(LoopEvent::Shutdown);
        self.event_box
            .set(CoreEvent::Quit(QuitSignal { code, err }));
    }

    fn start_signals(self: &Arc<Self>) -> io::Result<SignalWorker> {
        let interrupt = super::interrupt::InterruptLatch::register(Arc::clone(self))?;
        let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP])?;
        if !self
            .state
            .lock()
            .unwrap()
            .renderer
            .should_emit_resize_event()
        {
            signals.add_signal(SIGWINCH)?;
            signals.add_signal(SIGCONT)?;
        }
        let handle = signals.handle();
        let shared = Arc::clone(self);
        let worker = thread::spawn(move || {
            for signal in signals.forever() {
                let req = match signal {
                    // The child might already have exited by the time this
                    // worker is scheduled. Use the state at signal delivery.
                    SIGINT if !interrupt.take() => continue,
                    SIGWINCH => Req::Resize,
                    SIGCONT => Req::Reinit,
                    _ => Req::Quit,
                };
                shared.request(req);
            }
        });
        Ok(SignalWorker(handle, Some(worker)))
    }
}

impl LockedState<'_> {
    fn render_batch(&mut self, requests: Events<ReqEvent>) -> Option<i32> {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_batch");
        let shared = self.shared;
        let config = &shared.config;
        let (mut info, mut header, mut footer) = (false, false, false);
        for (request, payload) in requests {
            match request {
                Req::Prompt => {
                    self.print_prompt();
                    info |= matches!(self.info.style, InfoStyle::Inline | InfoStyle::InlineRight);
                }
                Req::Info => info = true,
                Req::List => {
                    if self.list_held() {
                        if self.last_list_height != self.max_items() {
                            self.print_list(&config.delimiter);
                        }
                        continue;
                    }
                    if self.layout.list_row_reserved != self.needs_list_row() {
                        self.print_all(false);
                    } else {
                        self.print_list(&config.delimiter);
                    }
                    let index = self.list.current_index();
                    if self.tracking.track.current() && self.tracking.track.index != index {
                        self.tracking.track = TRACK_DISABLED;
                        info = true;
                    }
                    if (config.has_focus_actions || !self.info.command.is_empty())
                        && self.update_focus(config)
                    {
                        shared
                            .channels
                            .send(LoopEvent::Internal(EventType::Focus.as_event()));
                        info |= !self.info.command.is_empty();
                    }
                    for id in self.previews.ids() {
                        let pane = &self.previews[id];
                        if pane.index != index
                            || pane.list_version != self.selection.version
                            || pane
                                .merger
                                .as_ref()
                                .is_some_and(|merger| !merger.same_items(&self.list.merger))
                        {
                            self.refresh_preview(shared, id);
                        } else if pane.merger.is_some() {
                            self.previews[id].merger = Some(Arc::clone(&self.list.merger));
                        }
                    }
                }
                Req::Jump => {
                    if self.list.merger.is_empty() {
                        self.binding.jumping = JumpMode::Disabled;
                    }
                    self.print_list(&config.delimiter);
                }
                Req::Header => header = true,
                Req::Footer => footer = true,
                Req::Activate => {
                    if self.suppress {
                        self.suppress = false;
                        for pane in self.previews.iter() {
                            if let Some(worker) = pane.worker.clone() {
                                let config = PreviewWorkerConfig {
                                    req_box: Arc::clone(&shared.req_box),
                                    cmd_wait: Arc::clone(&shared.cmd_wait),
                                    metrics: self.metrics,
                                    unicode: self.layout.unicode,
                                };
                                thread::spawn(move || worker.run(config));
                            }
                        }
                    }
                }
                Req::RedrawInputLabel
                | Req::RedrawHeaderLabel
                | Req::RedrawFooterLabel
                | Req::RedrawListLabel
                | Req::RedrawBorderLabel => self.redraw_label(request),
                Req::RedrawPreviewLabel => self.print_preview_labels(true),
                Req::Resize | Req::Reinit | Req::FullRedraw => {
                    if request == Req::Reinit {
                        self.renderer.resume(config.fullscreen, true);
                    }
                    if request == Req::Resize {
                        self.term_size = self.renderer.size();
                    }
                    self.full_redraw();
                    if request == Req::Resize && config.has_resize_actions {
                        shared
                            .channels
                            .send(LoopEvent::Internal(EventType::Resize.as_event()));
                    }
                }
                Req::PreviewRefresh => {
                    let context = self.preview_context(config.tmux);
                    self.print_previews(context);
                }
                Req::PreviewDisplay(_) | Req::PreviewDelayed(_) => {
                    let context = self.preview_context(config.tmux);
                    let state = &mut **self;
                    match payload {
                        ReqEvent::PreviewDisplay(event) => {
                            if let Some(pane) = state.previews.get_mut(event.pane)
                                && event.generation == pane.generation
                            {
                                pane.display(
                                    &mut state.renderer,
                                    context,
                                    super::preview_render::ScrollPlaceholders {
                                        config,
                                        last_action: &state.binding.last_action,
                                        prompt: &state.input.prompt_string,
                                    },
                                    event.result,
                                );
                            }
                        }
                        ReqEvent::PreviewDelayed(event) => {
                            if let Some(pane) = state.previews.get_mut(event.pane)
                                && event.generation == pane.generation
                                && pane.output.result.version < event.result.version
                            {
                                pane.print_preview_delayed(&mut state.renderer, context);
                            }
                        }
                        _ => unreachable!("preview request has no payload"),
                    }
                }
                _ if is_terminal_event(request) => return Some(self.render_exit(request)),
                _ => unreachable!("unhandled render request"),
            }
        }
        if info {
            self.print_info();
        }
        if header {
            self.print_header(&config.delimiter);
        }
        if footer {
            self.print_footer(&config.delimiter);
        }
        if !self.input.inputless && !self.tracking.blocked && self.wait_feedback() {
            self.renderer.hide_cursor();
        }
        self.flush();
        None
    }

    fn redraw_label(&mut self, request: Req) {
        let State {
            renderer,
            windows,
            labels,
            borders,
            decorations,
            metrics,
            ..
        } = &mut **self;
        let (window, label, shape) = match request {
            Req::RedrawHeaderLabel if borders.header == BorderShape::Inline => {
                return self.print_all(false);
            }
            Req::RedrawFooterLabel if borders.footer == BorderShape::Inline => {
                return self.print_all(false);
            }
            Req::RedrawListLabel
                if [borders.header, borders.header_lines, borders.footer]
                    .contains(&BorderShape::Inline) =>
            {
                return self.print_all(false);
            }
            Req::RedrawInputLabel => (&mut windows.input_border, &labels.input, borders.input),
            Req::RedrawHeaderLabel => (&mut windows.header_border, &labels.header, borders.header),
            Req::RedrawFooterLabel => (&mut windows.footer_border, &labels.footer, borders.footer),
            Req::RedrawListLabel => (&mut windows.list_border, &labels.list, borders.list),
            Req::RedrawBorderLabel => (&mut windows.outer_border, &labels.outer, borders.outer),
            _ => unreachable!("non-label render request"),
        };
        print_label(
            renderer,
            window.as_mut(),
            label,
            *metrics,
            &decorations.ellipsis,
            shape,
            true,
        );
    }

    fn render_exit(&mut self, request: Req) -> i32 {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("terminal_exit");
        self.listener.take();
        self.close_tui();
        let config = &self.shared.config;
        let code = match request {
            Req::Close => {
                if sif_util::trace_measure!("accept_output", self.output(config)) {
                    EXIT_OK
                } else {
                    EXIT_NO_MATCH
                }
            }
            Req::PrintQuery => {
                let query = self.input.text.iter().collect::<String>();
                self.output.printer.print(query.as_bytes());
                self.output.printer.flush();
                EXIT_OK
            }
            Req::Become => EXIT_BECOME,
            Req::Quit => EXIT_INTERRUPT,
            Req::Fatal => EXIT_ERROR,
            _ => unreachable!("non-terminal request"),
        };
        self.shared.running.store(false, Ordering::Release);
        if (code <= EXIT_NO_MATCH || code == EXIT_BECOME) && self.input.history.is_some() {
            let query = self.input.text.iter().collect::<String>();
            if let Some(history) = &mut self.input.history {
                let _ = history.append(query);
            }
        }
        code
    }
}

impl<'a> EventLoop<'a> {
    fn new(
        shared: &'a Shared,
        inbox: mpsc::Receiver<LoopEvent>,
        barrier: mpsc::SyncSender<()>,
    ) -> Self {
        Self {
            locked: LockedState {
                shared,
                state: None,
                ui: None,
            },
            inbox,
            deferred: VecDeque::new(),
            barrier,
            requests: Vec::new(),
            looping: true,
            becoming: false,
            loop_index: 0,
            changed: false,
            resume_search: false,
            previous_query: QuerySnapshot::default(),
            paste_start: None,
            accepted_input: String::new(),
            previous_cx: 0,
            previous_version: 0,
            query_changed: false,
            with_nth: None,
            new_command: None,
            denylist: Vec::new(),
            in_bg_callback: false,
            callbacks: Vec::new(),
            event: EventType::Invalid.as_event(),
            timer_interval: None,
            actions: Vec::new(),
            current_action_slot: None,
            triggering: HashSet::new(),
            beof: false,
            drag: None,
            bar_dragging: false,
            was_down: false,
            previous_mouse: None,
            need_barrier: true,
            primary_inherits_alternative: true,
            mouse_binding_ran: false,
            native_zoom_queued: false,
        }
    }

    fn run(&mut self) -> io::Result<()> {
        if !self.locked.shared.config.has_start_actions {
            if self.barrier.send(()).is_err() {
                return Ok(());
            }
            self.need_barrier = false;
        }
        while self.looping && self.locked.shared.running.load(Ordering::Acquire) {
            self.requests.clear();
            self.changed = false;
            self.resume_search = false;
            if let Some(mut command) = self.new_command.take() {
                command.cleanup();
            }
            self.denylist.clear();
            self.beof = false;
            self.query_changed = false;
            self.triggering.clear();
            self.actions.clear();
            self.callbacks.clear();
            if self.loop_index == 1 && self.locked.shared.config.defer_activation() {
                self.locked.shared.request(Req::Activate);
            }
            if self.loop_index > 0 && self.need_barrier {
                if self.barrier.send(()).is_err() {
                    break;
                }
                self.need_barrier = false;
            }
            self.loop_index += 1;
            let Some(event) = self.receive_batch() else {
                break;
            };
            if matches!(event, LoopEvent::Shutdown)
                || !self.locked.shared.running.load(Ordering::Acquire)
            {
                break;
            }
            self.locked.relock();
            if !self.locked.shared.running.load(Ordering::Acquire) {
                self.locked.unlock();
                break;
            }
            for pane in self.locked.previews.iter_mut() {
                pane.refresh = PreviewRefresh::None;
            }
            if self.prepare_batch(event) && self.process_iteration() || self.becoming {
                self.finish_iteration();
            } else {
                self.locked.unlock();
                if !self.looping {
                    // A later binding can skip normal dispatch, but it cannot
                    // retract a terminal request that already ended the loop.
                    self.locked.shared.req_box.set_many(
                        self.requests
                            .drain(..)
                            .filter(|request| is_terminal_event(*request))
                            .map(ReqEvent::Request),
                    );
                }
            }
        }
        if let Some(mut command) = self.new_command.take() {
            command.cleanup();
        }
        Ok(())
    }

    // A false result skips normal dispatch, as for a canceled input read,
    // an expected key, or a resize that still needs a render pass.
    fn process_iteration(&mut self) -> bool {
        if !self.locked.wait.blocked
            && !self.locked.tracking.blocked
            && let Some((_, value)) =
                self.locked
                    .shared
                    .config
                    .expect
                    .iter()
                    .find(|(key, _)| match key {
                        BindingEvent::Key(key) => key_match(*key, self.event),
                        BindingEvent::Every(interval) => self.timer_interval == Some(*interval),
                    })
        {
            self.locked.binding.pressed.clone_from(value);
            self.locked.shared.request(Req::Close);
            self.looping = false;
            return false;
        }
        self.previous_query = self.snapshot_query(&self.locked.input.text);
        self.accepted_input.clone_from(&self.previous_query.input);
        self.previous_cx = self.locked.input.cx;
        self.previous_version = self.locked.selection.version;
        if self.event.event_type < EventType::Invalid {
            self.locked.binding.last_key = self.event.key_name();
            self.locked.binding.last_activity = Instant::now();
        }
        if self.locked.search.pending_req_list
            && !self.locked.list_held()
            && self.locked.layout.list_row_reserved != self.locked.needs_list_row()
        {
            self.update_layout();
        }
        let jumping = self.locked.binding.jumping;
        if !self.locked.wait.blocked && !self.run_pending() {
            return false;
        }
        let mut actions = std::mem::take(&mut self.actions);
        if jumping == JumpMode::Disabled || !actions.is_empty() {
            if jumping != JumpMode::Disabled {
                self.locked.binding.jumping = JumpMode::Disabled;
                let canceled = self.actions_for(EventType::JumpCancel.into());
                if !canceled.is_empty() && !self.do_actions(&canceled) {
                    return false;
                }
                self.req(&[Req::List]);
            }
            if actions.is_empty() {
                actions = self.actions_for(self.event.comparable().into());
            }
            if actions.is_empty() && self.event.event_type == EventType::Rune && !self.becoming {
                self.do_action(&Action::new(ActionType::Char).into());
            } else if !self.do_actions(&actions) {
                return false;
            }
            if self.locked.wait.blocked && self.paste_start.is_none() && !self.search_pending() {
                self.locked.unblock_wait();
                self.req(&[Req::Prompt, Req::Info]);
                self.resume_list();
                if !self.run_pending() {
                    return false;
                }
            }
            if !self.check_query()
                || self.beof && !self.do_event(EventType::BackwardEOF.into())
                || self.locked.selection.version != self.previous_version
                    && !self.do_event(EventType::Multi.into())
            {
                return false;
            }
        } else {
            let mut event = EventType::JumpCancel;
            if self.event.event_type == EventType::Rune
                && let Some(index) = self.locked.binding.jump_labels.find(self.event.char)
                && let Some(target) = crate::kernels::list_jump(
                    index,
                    self.locked.list.offset,
                    self.locked.list.merger.len() as i32,
                    self.locked.max_items(),
                )
            {
                event = EventType::Jump;
                self.locked.list.cy = target;
                if self.locked.binding.jumping == JumpMode::AcceptEnabled {
                    self.req(&[Req::Close]);
                }
            }
            self.locked.binding.jumping = JumpMode::Disabled;
            if !self.do_event(event.into()) {
                return false;
            }
            self.req(&[Req::List]);
        }
        true
    }

    fn receive_batch(&mut self) -> Option<LoopEvent> {
        self.deferred.pop_front().or_else(|| self.inbox.recv().ok())
    }

    fn prepare_batch(&mut self, event: LoopEvent) -> bool {
        self.event = EventType::Invalid.as_event();
        self.timer_interval = None;
        match event {
            LoopEvent::Shutdown => return false,
            // A wake-up is an explicit no-op action, not an invalid key.
            // The latter would discard requests from actions resumed by wait.
            LoopEvent::Wake => self.actions.push(Action::new(ActionType::Ignore).into()),
            LoopEvent::Key(event) => {
                self.need_barrier = true;
                match event.event_type {
                    EventType::Fatal => {
                        self.locked.shared.request(Req::Fatal);
                        self.looping = false;
                        return false;
                    }
                    EventType::Resize => {
                        self.locked.shared.request(Req::Resize);
                        return false;
                    }
                    _ => self.event = event,
                }
            }
            LoopEvent::Timer { interval, accepted } => {
                let _ = accepted.send(());
                self.event = EventType::Every.as_event();
                self.timer_interval = Some(interval);
                self.actions = self.actions_for(BindingEvent::Every(interval));
            }
            LoopEvent::Server {
                mut actions,
                accepted,
            } => {
                let _ = accepted.send(());
                let config = &self.locked.shared.config;
                if !config.listen_unsafe
                    && config
                        .listen_addr
                        .as_ref()
                        .is_some_and(|address| !address.is_local())
                {
                    actions.retain(|action| !process_execution(action.t));
                }
                if actions.iter().any(|action| action.t == ActionType::Execute) {
                    self.locked.shared.cancel_input.cancel();
                }
                self.actions = actions.into_iter().map(Invocation::from).collect();
            }
            LoopEvent::Internal(event) => {
                self.event = event;
                let actions = self.actions_for(event.into());
                self.actions.extend(actions);
                self.drain_more(true);
            }
            LoopEvent::Callback(callback) => {
                self.actions.push(Action::new(ActionType::Async).into());
                self.callbacks.push(callback);
                self.drain_more(false);
            }
        }
        true
    }

    fn drain_more(&mut self, internal: bool) {
        let mut deferred = self.deferred.len();
        loop {
            let next = if deferred > 0 {
                deferred -= 1;
                self.deferred.pop_front()
            } else {
                self.inbox.try_recv().ok()
            };
            match next {
                Some(LoopEvent::Internal(event)) if internal => {
                    self.event = event;
                    let actions = self.actions_for(event.into());
                    self.actions.extend(actions);
                }
                Some(LoopEvent::Callback(callback)) if !internal => self.callbacks.push(callback),
                Some(other) => self.deferred.push_back(other),
                None => break,
            }
        }
    }

    fn finish_iteration(&mut self) {
        let shared = self.locked.shared;
        let config = &shared.config;
        if self.becoming {
            self.locked.unlock();
            if let Some(mut command) = self.new_command.take() {
                command.cleanup();
            }
            shared.request(Req::Become);
            self.looping = false;
            return;
        }
        if self.paste_start.is_none()
            && !self
                .previous_query
                .same_override(self.locked.input.override_query.as_ref())
        {
            self.changed = true;
        }
        let query = &self.accepted_input;
        for id in self.locked.previews.ids() {
            let state = &mut *self.locked;
            let ready = state.preview_results_ready();
            let pane = &mut state.previews[id];
            if pane.refresh == PreviewRefresh::Started
                && (pane.query != *query
                    || pane.result_query != state.search.result_query
                    || !ready)
            {
                pane.refresh = PreviewRefresh::Pending;
            }
            if pane.refresh == PreviewRefresh::Pending {
                if !state.refresh_preview(shared, id)
                    && state.wait.blocked
                    && !state.wait.pending.is_empty()
                {
                    state.previews[id].refresh_on_wait = true;
                }
            } else if self.query_changed
                && pane.active
                && !pane.opts.command.is_empty()
                && pane.query != *query
                && has_preview_flags(&pane.opts.command).force_update
            {
                pane.list_version = -1;
            }
        }
        if self.query_changed || self.locked.input.cx != self.previous_cx {
            self.req(&[Req::Prompt]);
        }
        self.changed |= self.resume_search;
        let search = if self.changed || self.new_command.is_some() {
            self.locked.wait.searching = true;
            self.locked.info.progress = 0;
            if !self.denylist.is_empty() {
                self.locked.search.excluded.add(self.denylist.drain(..));
            }
            let command = self.new_command.take().map(|mut command| {
                command.environ = Some(self.locked.environ_impl(config, None));
                command
            });
            Some(SearchRequest {
                sort: self.locked.search.sort,
                changed: self.changed,
                nth: self.locked.search.nth_current.clone(),
                with_nth: self.with_nth.clone(),
                header_lines: self.locked.sections.header_lines,
                command,
                excluded: self.locked.search.excluded.clone(),
                revision: self.locked.list.result_merger.revision,
            })
        } else {
            None
        };
        shared.dispatch_async();
        if self.locked.search.pending_req_list {
            self.locked.search.pending_req_list = false;
            self.req(&[Req::List]);
        }
        self.locked.unlock();
        if let Some(search) = search {
            search.submit(&shared.event_box);
        }
        // Publish the whole batch before waking the render worker.
        shared
            .req_box
            .set_many(self.requests.drain(..).map(ReqEvent::Request));
    }

    pub fn req(&mut self, events: &[Req]) {
        self.requests.extend_from_slice(events);
        if events.iter().copied().any(is_terminal_event) {
            self.looping = false;
        }
    }

    pub fn snapshot_query(&self, input: &[char]) -> QuerySnapshot {
        QuerySnapshot {
            input: input.iter().collect(),
            override_query: self.locked.input.override_query.clone(),
        }
    }

    pub fn limited_input(&self) -> &[char] {
        let input = &self.locked.input;
        if input.inputless && self.accepted_input == self.previous_query.input {
            &input.text
        } else {
            &input.text[..input.text.len().min(crate::constants::MAX_PATTERN_LENGTH)]
        }
    }

    pub fn search_pending(&self) -> bool {
        if self.changed
            || self.resume_search
            || self.new_command.is_some()
            || self.locked.wait.searching
        {
            return true;
        }
        let current = self.snapshot_query(self.limited_input());
        current != self.previous_query && self.paste_start.as_ref() != Some(&current)
    }

    pub fn resume_list(&mut self) {
        if !self.locked.list_held() {
            let cy = self.locked.list.cy;
            self.locked.vset(cy);
            self.req(&[Req::List]);
        }
    }

    pub fn actions_for(&self, event: BindingEvent) -> Vec<Invocation> {
        self.locked
            .binding
            .keymap
            .get(&event)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, action)| Invocation {
                action: action.clone(),
                slot: Some(ActionSlot { event, index }),
            })
            .collect()
    }

    pub fn apply_input(&mut self) {
        let input = &mut self.locked.input;
        if input.inputless {
            if !input.text.iter().copied().eq(self.accepted_input.chars()) {
                input.text = self.accepted_input.chars().collect();
            }
            input.cx = input.text.len();
            self.beof = false;
        } else if !input.text.iter().copied().eq(self.accepted_input.chars()) {
            self.accepted_input = input.text.iter().collect();
            input.override_query = None;
        }
    }

    pub fn do_actions(&mut self, actions: &[Invocation]) -> bool {
        let mut focus = Vec::new();
        let mut batch = actions;
        for iteration in 0..=MAX_FOCUS_EVENTS {
            if self.becoming {
                break;
            }
            let index = self.locked.list.current_index();
            for (i, invocation) in batch.iter().enumerate() {
                let action = &invocation.action;
                let rest = &batch[i + 1..];
                if action.t == ActionType::Wait {
                    if self.locked.wait.blocked {
                        if self.in_bg_callback {
                            self.locked.wait.pending.extend_from_slice(rest);
                        }
                        return true;
                    }
                    if self.search_pending() {
                        block_wait(self.locked.shared, &mut self.locked, rest);
                        return true;
                    }
                    continue;
                }
                let was_blocked = self.locked.wait.blocked;
                if !self.do_action(invocation) {
                    return false;
                }
                if action.t == ActionType::Preview {
                    if !action.preview2
                        && rest.first().is_some_and(|next| {
                            next.action.t == ActionType::Preview && next.action.preview2
                        })
                    {
                        continue;
                    }
                    for id in self.locked.previews.ids() {
                        if let Some(command) = self.locked.previews[id].one_off.take() {
                            let shared = self.locked.shared;
                            self.locked.enqueue(shared, id, &command, true);
                        }
                    }
                }
                if !was_blocked && self.locked.wait.blocked {
                    self.locked.wait.pending.extend_from_slice(rest);
                    return true;
                }
                if !self.looping || self.becoming {
                    break;
                }
            }
            let focus_event = EventType::Focus.into();
            if iteration < MAX_FOCUS_EVENTS
                && !self.locked.tracking.blocked
                && self.locked.list.current_index() != index
                && self.locked.binding.keymap.contains_key(&focus_event)
            {
                self.locked.tracking.last_focus = self.locked.current_focus();
                if !self.locked.info.command.is_empty() {
                    self.req(&[Req::Info]);
                }
                focus.clear();
                focus.extend(self.actions_for(focus_event));
                batch = &focus;
            } else {
                break;
            }
        }
        true
    }

    pub fn do_action(&mut self, invocation: &Invocation) -> bool {
        let previous = std::mem::replace(&mut self.current_action_slot, invocation.slot);
        let rotated = invocation
            .slot
            .and_then(|slot| self.locked.binding.argument_overrides.get(&slot))
            .map(|arg| Action {
                t: invocation.action.t,
                a: arg.clone(),
                preview2: invocation.action.preview2,
            });
        let result = self.apply_action(rotated.as_ref().unwrap_or(&invocation.action));
        self.current_action_slot = previous;
        result
    }

    fn apply_action(&mut self, action: &Action) -> bool {
        if !self.allow_action(action) {
            return true;
        }
        let pane = PaneId::from_secondary(action.preview2);
        let kind = if action.preview2 && self.locked.previews.get(pane).is_none() {
            ActionType::Ignore
        } else {
            action.t
        };
        if matches!(kind, ActionType::ToggleIn | ActionType::ToggleOut) {
            return self.dispatch_action(kind, action, pane);
        }
        let result = self.dispatch_action(kind, action, pane);
        // The Go mouse branch returns directly when it delegates to a
        // binding. Keep that binding as the last action, not Mouse.
        if kind == ActionType::Mouse && std::mem::take(&mut self.mouse_binding_ran) || !result {
            return result;
        }
        if !process_execution(action.t) {
            self.locked.binding.last_action = action.clone();
        }
        self.apply_input();
        true
    }

    fn allow_action(&mut self, action: &Action) -> bool {
        use ActionType::*;
        let passthrough = self.in_bg_callback
            || matches!(action.t, Async | BracketedPasteBegin | BracketedPasteEnd);
        let untrack = matches!(action.t, ToggleTrack | ToggleTrackCurrent | UntrackCurrent);
        if !passthrough && (self.locked.wait.blocked || self.locked.tracking.blocked && !untrack) {
            if matches!(action.t, Abort | Cancel) {
                if self.locked.wait.blocked {
                    self.locked.cancel_wait();
                } else {
                    self.locked.unblock_track();
                }
                self.req(&[Req::Prompt, Req::Info]);
                self.resume_list();
            }
            return false;
        }
        if untrack && self.locked.tracking.blocked {
            self.locked.unblock_track();
            self.resume_list();
        }
        true
    }

    fn dispatch_action(&mut self, kind: ActionType, action: &Action, pane: PaneId) -> bool {
        use ActionType::*;
        match kind {
            Ignore | Start | Click | Wait => true,
            BracketedPasteBegin
            | BracketedPasteEnd
            | Char
            | BeginningOfLine
            | BackwardChar
            | BackwardDeleteChar
            | BackwardDeleteCharEof
            | BackwardWord
            | BackwardSubWord
            | ClearQuery
            | DeleteChar
            | DeleteCharEof
            | EndOfLine
            | ForwardChar
            | ForwardWord
            | ForwardSubWord
            | KillLine
            | KillWord
            | KillSubWord
            | UnixLineDiscard
            | UnixWordRubout
            | Yank
            | BackwardKillWord
            | BackwardKillSubWord
            | ReplaceQuery
            | PrevHistory
            | NextHistory
            | Put => self.do_input_action(action),
            ClearSelection | SelectAll | DeselectAll | Toggle | ToggleAll | ToggleDown
            | ToggleUp | ToggleIn | ToggleOut | ToggleTrack | ToggleTrackCurrent | TrackCurrent
            | UntrackCurrent | Down | DownMatch | Up | UpMatch | PageUp | PageDown | Position
            | HalfPageUp | HalfPageDown | OffsetUp | OffsetDown | OffsetMiddle | ToggleSort
            | PrevSelected | NextSelected | Best | First | Last | Select | Deselect | Exclude
            | ExcludeMulti | RestoreExcluded | ToggleRaw | EnableRaw | DisableRaw => {
                self.do_list_action(action)
            }
            ChangePreview
            | ChangePreviewWindow
            | RefreshPreview
            | ShowPreview
            | HidePreview
            | TogglePreview
            | TogglePreviewWrap
            | TogglePreviewWrapWord
            | Preview
            | PreviewTop
            | PreviewBottom
            | PreviewUp
            | PreviewDown
            | PreviewPageUp
            | PreviewPageDown
            | PreviewHalfPageUp
            | PreviewHalfPageDown => self.do_preview_action(action, pane),
            ChangeBorderLabel
            | ChangeGhost
            | ChangeHeader
            | ChangeHeaderLines
            | ChangeFooter
            | ChangeHeaderLabel
            | ChangeFooterLabel
            | ChangeInfoCommand
            | ChangeInputLabel
            | ChangeListLabel
            | ChangeMulti
            | ChangeNth
            | ChangeWithNth
            | ChangePointer
            | ChangePreviewLabel
            | ChangePrompt
            | ChangeQuery
            | Transform
            | TransformBorderLabel
            | TransformGhost
            | TransformHeader
            | TransformHeaderLines
            | TransformFooter
            | TransformHeaderLabel
            | TransformFooterLabel
            | TransformInfoCommand
            | TransformInputLabel
            | TransformListLabel
            | TransformNth
            | TransformWithNth
            | TransformPointer
            | TransformPreviewLabel
            | TransformPrompt
            | TransformQuery
            | TransformSearch
            | BgTransform
            | BgTransformBorderLabel
            | BgTransformGhost
            | BgTransformHeader
            | BgTransformHeaderLines
            | BgTransformFooter
            | BgTransformHeaderLabel
            | BgTransformFooterLabel
            | BgTransformInfoCommand
            | BgTransformInputLabel
            | BgTransformListLabel
            | BgTransformNth
            | BgTransformWithNth
            | BgTransformPointer
            | BgTransformPreviewLabel
            | BgTransformPrompt
            | BgTransformQuery
            | BgTransformSearch => self.do_change_action(action, pane),
            Async | BgCancel | Become | Execute | ExecuteSilent | ExecuteMulti | Reload
            | ReloadSync => self.do_exec_action(action),
            Invalid | Mouse | Abort | Accept | AcceptNonEmpty | AcceptOrPrintQuery | Cancel
            | ClearScreen | Close | ToggleSearch | ToggleHeader | ToggleWrap | ToggleWrapWord
            | ToggleZoom | ToggleMultiLine | ToggleHscroll | ToggleInput | HideInput
            | ShowInput | Jump | JumpAccept | PrintQuery | Trigger | Search | Print | SigStop
            | DisableSearch | EnableSearch | Unbind | Rebind | ToggleBind | ShowHeader
            | HideHeader | Bell => self.do_misc_action(action),
        }
    }

    pub fn run_pending(&mut self) -> bool {
        let pending = std::mem::take(&mut self.locked.wait.pending);
        for pane in self.locked.previews.iter_mut() {
            if pane.refresh_on_wait {
                pane.refresh = PreviewRefresh::Pending;
                pane.refresh_on_wait = false;
            }
        }
        pending.is_empty() || self.do_actions(&pending)
    }

    pub fn finalize_input(&mut self) {
        let length = self.limited_input().len();
        self.locked.input.text.truncate(length);
        self.locked.input.cx = self.locked.input.cx.min(length);
        self.accepted_input = self.locked.input.text.iter().collect();
    }

    pub fn check_query(&mut self) -> bool {
        self.finalize_input();
        if self.paste_start.is_none()
            && !self.query_changed
            && self.previous_query.input != self.accepted_input
        {
            #[cfg(feature = "profiling")]
            sif_util::trace::instant("query_change");
            self.query_changed = true;
            self.changed = true;
            let actions = self.actions_for(EventType::Change.into());
            if !actions.is_empty() {
                if !self.do_actions(&actions) {
                    return false;
                }
                self.finalize_input();
            }
        }
        true
    }

    pub fn do_event(&mut self, event: BindingEvent) -> bool {
        let actions = self.actions_for(event);
        actions.is_empty() || self.do_actions(&actions) && self.check_query()
    }
}

pub(super) fn key_match(key: Event, event: Event) -> bool {
    (event.event_type == key.event_type && event.char == key.char)
        || key.event_type == EventType::DoubleClick
            && event.event_type == EventType::Mouse
            && event.mouse_event.is_some_and(|mouse| mouse.double)
}
