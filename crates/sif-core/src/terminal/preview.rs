#[cfg(test)]
#[path = "tests/preview_worker.rs"]
mod tests;

use std::io::{self, BufRead, BufReader};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use memchr::memmem;
use sif_tui::{
    BorderShape, ColorPair, LightRenderer, LightWindow, Palette, Renderer, Window, WindowType,
    make_border_style,
};
use sif_util::eventbox::{Event as KeyedEvent, EventBox};

use crate::Merger;
use crate::options::{LabelOpts, LayoutType, Options, PreviewOpts, SizeSpec, WindowPosition};

use super::exec::{CommandWait, Environment, RunningCmd};
use super::layout::{
    BorderLabel, Borders, LayoutState, border_columns, border_lines, calculate_size, print_label,
};
use super::list::OwnedItemRef;
use super::placeholder::{ExpandedCommand, PlaceholderItem, PlaceholderJob, replace_placeholder};
use super::preview_render::{
    PreviewContext, PreviewScroll, PreviewScrollKey, ScrollPlaceholders, split_on_ind,
};
use super::render::{Decorations, TextMetrics};
use super::{ReqEvent, ResumableState, Shared, State};

pub(super) const CLEAR_CODE: &[u8] = b"\x1b[2J";
const READ_SIZE: usize = 64 * 1024;
const CHUNK_DELAY: Duration = Duration::from_millis(100);
const LOADING_DELAY: Duration = Duration::from_millis(500);
const CANCEL_WAIT: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct PreviewCancel {
    canceled: AtomicBool,
    worker: Mutex<Option<thread::Thread>>,
}

impl PreviewCancel {
    fn cancel(&self) {
        let worker = self.worker.lock().unwrap();
        self.canceled.store(true, Ordering::Release);
        if let Some(worker) = worker.as_ref() {
            worker.unpark();
        }
    }

    fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum PaneId {
    Primary,
    Secondary,
}

impl PaneId {
    pub fn from_secondary(secondary: bool) -> Self {
        if secondary {
            Self::Secondary
        } else {
            Self::Primary
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum PreviewVariant {
    #[default]
    Main,
    Alternative,
}

impl PreviewVariant {
    pub fn select(self, opts: &PreviewOpts) -> &PreviewOpts {
        match self {
            Self::Main => opts,
            Self::Alternative => opts.alternative.as_deref().expect("active alternative"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum PreviewRefresh {
    #[default]
    None,
    Pending,
    Started,
}

pub(super) struct Previews([Option<PreviewPane>; 2]);

impl Previews {
    pub fn new(
        opts: &Options,
        palette: &Palette,
        metrics: TextMetrics,
        decorations: &Decorations,
        primary: bool,
        secondary: bool,
    ) -> Self {
        let scrollbars: Vec<_> = opts
            .scrollbar
            .as_ref()
            .unwrap_or(&decorations.scrollbar)
            .chars()
            .collect();
        let scrollbar = |i: usize| {
            scrollbars
                .get(i.min(scrollbars.len().saturating_sub(1)))
                .map_or_else(String::new, char::to_string)
        };
        let pane = |id, opts, label, worker, sign, i| {
            PreviewPane::init(
                id,
                opts,
                label,
                palette,
                worker,
                sign,
                scrollbar(i),
                metrics,
                decorations,
            )
        };
        Self([
            Some(pane(
                PaneId::Primary,
                &opts.preview,
                &opts.preview_label,
                primary,
                opts.preview_wrap_sign.as_deref(),
                1,
            )),
            secondary.then(|| {
                pane(
                    PaneId::Secondary,
                    &opts.preview2,
                    &opts.preview2_label,
                    true,
                    opts.preview2_wrap_sign.as_deref(),
                    2,
                )
            }),
        ])
    }

    pub fn get(&self, id: PaneId) -> Option<&PreviewPane> {
        self.0[id as usize].as_ref()
    }
    pub fn get_mut(&mut self, id: PaneId) -> Option<&mut PreviewPane> {
        self.0[id as usize].as_mut()
    }
    pub fn primary(&self) -> &PreviewPane {
        &self[PaneId::Primary]
    }

    pub fn split_mut(&mut self) -> (&mut PreviewPane, Option<&mut PreviewPane>) {
        let [first, second] = &mut self.0;
        (
            first.as_mut().expect("primary always exists"),
            second.as_mut(),
        )
    }
    #[cfg(test)]
    pub fn take_primary(mut self) -> PreviewPane {
        self.0[0].take().unwrap()
    }

    pub fn secondary_preview(&self) -> Option<&PreviewPane> {
        self.get(PaneId::Secondary)
    }
    pub fn iter(&self) -> impl Iterator<Item = &PreviewPane> {
        self.0.iter().flatten()
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut PreviewPane> {
        self.0.iter_mut().flatten()
    }
    pub fn ids(&self) -> impl Iterator<Item = PaneId> + use<> {
        [
            Some(PaneId::Primary),
            self.secondary_preview().map(|_| PaneId::Secondary),
        ]
        .into_iter()
        .flatten()
    }
}

impl std::ops::Index<PaneId> for Previews {
    type Output = PreviewPane;
    fn index(&self, id: PaneId) -> &PreviewPane {
        self.get(id).expect("pane exists")
    }
}

impl std::ops::IndexMut<PaneId> for Previews {
    fn index_mut(&mut self, id: PaneId) -> &mut PreviewPane {
        self.get_mut(id).expect("pane exists")
    }
}

pub(super) struct PreviewPane {
    pub id: PaneId,
    pub worker: Option<Arc<PaneShared>>,
    pub generation: u64,
    pub index: Option<i32>,
    pub list_version: i64,
    pub query: String,
    pub result_query: String,
    pub merger: Option<Arc<Merger>>,
    pub refresh: PreviewRefresh,
    pub refresh_on_wait: bool,
    pub one_off: Option<String>,
    pub active: bool,
    pub window_type: WindowType,
    pub color: ColorPair,
    pub label_color: ColorPair,
    pub scrollbar: String,
    pub scrollbar_color: ColorPair,
    pub spinner_color: ColorPair,
    pub initial_opts: PreviewOpts,
    pub opts: PreviewOpts,
    pub active_variant: PreviewVariant,
    pub forced: bool,
    pub wrap_sign: String,
    pub wrap_sign_width: i32,
    pub label: BorderLabel,
    pub output: Previewer,
    pub rendered: Previewed,
    pub window: Option<LightWindow>,
    pub border: Option<LightWindow>,
    pub cancel: Option<Arc<PreviewCancel>>,
}

pub(super) struct PaneShared {
    pub id: PaneId,
    pub requests: EventBox<PaneEvent>,
    pub command: Mutex<Option<RunningCmd>>,
    pub stopping: AtomicBool,
}

#[derive(Default)]
pub(super) struct Previewer {
    pub result: PreviewResult,
    pub offset: i32,
    pub offset_pending: bool,
    pub following: ResumableState,
    pub content_end: usize,
    pub scroll_key: Option<PreviewScrollKey>,
    pub scroll: PreviewScroll,
}

#[derive(Default)]
pub(super) struct Previewed {
    pub version: i64,
    pub num_lines: usize,
    pub offset: i32,
    pub filled: bool,
    pub image: bool,
    pub wipe: bool,
    pub wireframe: bool,
    pub scrollable: bool,
    pub bar: Vec<bool>,
}

struct LineBatch {
    /// Lines with their newline. The last one has none if the output ended in the middle of it.
    lines: Vec<Vec<u8>>,
    done: bool,
}

pub(super) struct PreviewRequest {
    pub canceled: Arc<PreviewCancel>,
    pub generation: u64,
    pub command: PlaceholderJob,
    pub env: Environment,
}

pub(super) enum PaneEvent {
    Enqueue(Box<PreviewRequest>),
    Quit,
}

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
pub(super) enum PaneKey {
    Enqueue,
    Quit,
}

impl KeyedEvent for PaneEvent {
    type Key = PaneKey;
    fn key(&self) -> PaneKey {
        match self {
            Self::Enqueue(_) => PaneKey::Enqueue,
            Self::Quit => PaneKey::Quit,
        }
    }
}

pub(super) struct PreviewWorkerConfig {
    pub req_box: Arc<EventBox<ReqEvent>>,
    pub cmd_wait: Arc<CommandWait>,
    pub metrics: TextMetrics,
    pub unicode: bool,
}

pub(super) struct PreviewEvent {
    pub pane: PaneId,
    pub generation: u64,
    pub result: PreviewResult,
}

#[derive(Default)]
pub(super) struct PreviewResult {
    pub version: i64,
    pub lines: Arc<[Arc<[u8]>]>,
    pub item: Option<OwnedItemRef>,
    // A query-only command can run without a focused item (Go's minItem).
    pub empty_item: bool,
    pub cleared: bool,
    pub spinner: String,
}

impl PreviewPane {
    fn init(
        id: PaneId,
        opts: &PreviewOpts,
        label: &LabelOpts,
        palette: &Palette,
        worker: bool,
        sign: Option<&str>,
        scrollbar: String,
        metrics: TextMetrics,
        decorations: &Decorations,
    ) -> Self {
        let (window_type, color, label_color, scrollbar_color, spinner_color) = match id {
            PaneId::Primary => (
                WindowType::Preview,
                palette.col_preview,
                palette.col_preview_label,
                palette.col_preview_scrollbar,
                palette.col_preview_spinner,
            ),
            PaneId::Secondary => (
                WindowType::Preview2,
                palette.col_preview2,
                palette.col_preview2_label,
                palette.col_preview2_scrollbar,
                palette.col_preview2_spinner,
            ),
        };
        let (wrap_sign, wrap_sign_width) = sign.map_or_else(
            || (decorations.wrap_sign.clone(), decorations.wrap_sign_width),
            |sign| {
                let (text, width) = metrics.process_tabs_str(sign.as_bytes(), 0);
                (
                    String::from_utf8(text).expect("tab expansion preserves UTF-8"),
                    width,
                )
            },
        );
        Self {
            id,
            worker: worker.then(|| {
                Arc::new(PaneShared {
                    id,
                    requests: EventBox::new(),
                    command: Mutex::new(None),
                    stopping: AtomicBool::new(false),
                })
            }),
            generation: 0,
            index: None,
            list_version: -1,
            query: String::new(),
            result_query: String::new(),
            merger: None,
            refresh: PreviewRefresh::None,
            refresh_on_wait: false,
            one_off: None,
            active: false,
            window_type,
            color,
            label_color,
            scrollbar,
            scrollbar_color,
            spinner_color,
            initial_opts: opts.clone(),
            opts: opts.clone(),
            active_variant: PreviewVariant::Main,
            forced: false,
            wrap_sign,
            wrap_sign_width,
            label: BorderLabel::new(label.clone(), label_color, metrics),
            output: Previewer::default(),
            rendered: Previewed::default(),
            window: None,
            border: None,
            cancel: None,
        }
    }

    pub fn opts_for(&self, variant: PreviewVariant) -> &PreviewOpts {
        variant.select(&self.opts)
    }

    pub fn active_opts(&self) -> &PreviewOpts {
        self.opts_for(self.active_variant)
    }

    pub fn active_opts_mut(&mut self) -> &mut PreviewOpts {
        match self.active_variant {
            PreviewVariant::Main => &mut self.opts,
            PreviewVariant::Alternative => self
                .opts
                .alternative
                .as_deref_mut()
                .expect("active alternative"),
        }
    }

    pub fn cancel_preview(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
    }

    pub fn discard(&mut self) {
        self.generation += 1;
        self.cancel_preview();
        self.output = Previewer::default();
        self.merger = None;
    }

    pub fn has_previewer(&self) -> bool {
        self.worker.is_some()
    }

    pub fn should_run(&self) -> bool {
        if !self.has_previewer() || self.opts.command.is_empty() && !self.forced {
            return false;
        }
        let opts = self.active_opts();
        self.has_preview_window() || opts.size.size == 0.0 && !opts.hidden
    }

    pub fn has_preview_window(&self) -> bool {
        self.window.is_some()
    }

    pub fn display(
        &mut self,
        renderer: &mut LightRenderer,
        context: PreviewContext,
        placeholders: ScrollPlaceholders<'_>,
        result: PreviewResult,
    ) {
        if self.output.result.version != result.version {
            let follow = self.active_opts().follow;
            let (offset, pending) =
                if (result.item.is_some() || result.empty_item) && !result.cleared && !follow {
                    let (offset, pending) = self
                        .measure(context)
                        .evaluate_scroll_offset(placeholders, &result);
                    if pending && self.has_preview_window() && result.lines.len() <= offset as usize
                    {
                        return;
                    }
                    (offset, pending)
                } else {
                    (0, false)
                };
            self.output.offset_pending = pending;
            self.output.following.force(follow);
            self.output.offset = offset;
        } else if self.output.offset_pending && self.has_preview_window() {
            let (offset, pending) = self
                .measure(context)
                .evaluate_scroll_offset(placeholders, &result);
            if !pending {
                self.output.offset = offset;
                self.output.offset_pending = false;
            }
        }
        self.output.result = result;
        if self.has_preview_window() && self.output.following.enabled() {
            let mut offset = self.preview_scroll(context).bottom;
            if !self.active_opts().wrap {
                offset = offset.max(self.output.offset);
            }
            self.output.offset = offset;
        } else {
            self.output.offset = sif_util::util::constrain(
                self.output.offset,
                0,
                self.output.result.lines.len() as i32 - 1,
            );
        }
        self.print_preview(renderer, context);
    }

    pub fn border_shape(&self, layout: LayoutType, primary: &PreviewOpts) -> BorderShape {
        if self.id == PaneId::Secondary
            && self.active_opts().border == BorderShape::Line
            && primary.border == BorderShape::Line
        {
            match primary.border(layout) {
                BorderShape::Left => return BorderShape::JoinLeft,
                BorderShape::Right => return BorderShape::JoinRight,
                BorderShape::Top => return BorderShape::JoinTop,
                BorderShape::Bottom => return BorderShape::JoinBottom,
                _ => (),
            }
        }
        self.active_opts().border(layout)
    }

    pub fn minimum_size(shape: BorderShape, border_width: i32, scrollbar: bool) -> (i32, i32) {
        (
            1 + border_columns(shape, border_width) + i32::from(scrollbar && !shape.has_right()),
            1 + border_lines(shape),
        )
    }

    pub fn create_window(
        &mut self,
        renderer: &mut LightRenderer,
        layout: LayoutState,
        borders: Borders,
        shape: BorderShape,
        scrollbar: bool,
        y: i32,
        x: i32,
        width: i32,
        height: i32,
    ) {
        self.rendered.bar.clear();
        self.border = Some(renderer.new_window(
            y,
            x,
            width,
            height,
            self.window_type,
            make_border_style(shape, layout.unicode),
            false,
        ));
        let (y, height) = crate::kernels::section_axis(
            y,
            height,
            i32::from(shape.has_top()),
            i32::from(shape.has_bottom()),
            i32::MAX,
        );
        let (x, width) = crate::kernels::section_axis(
            x,
            width,
            (1 + borders.width) * i32::from(shape.has_left()),
            (1 + borders.width) * i32::from(shape.has_right())
                + i32::from(scrollbar && !shape.has_right()),
            i32::MAX,
        );
        let mut window = renderer.new_window(
            y,
            x,
            width,
            height,
            self.window_type,
            make_border_style(BorderShape::None, layout.unicode),
            true,
        );
        window.set_wrap_sign(self.wrap_sign.clone(), self.wrap_sign_width);
        if !self.active || self.output.result.version == 0 {
            window.erase(renderer);
        }
        self.window = Some(window);
    }

    pub fn drag_position(&self, layout: LayoutType) -> WindowPosition {
        match self.active_opts().position {
            WindowPosition::Next if layout == LayoutType::Reverse => WindowPosition::Up,
            WindowPosition::Next => WindowPosition::Down,
            position => position,
        }
    }

    pub fn drag_size(&self) -> i32 {
        let w = self.window.as_ref().expect("drag requires preview window");
        if self.active_opts().above_or_below() {
            w.height()
        } else {
            w.width()
        }
    }
}

impl PaneShared {
    pub fn run(self: Arc<Self>, config: PreviewWorkerConfig) {
        self.run_with(config, |job| replace_placeholder(job.params()));
    }

    fn run_with(
        &self,
        config: PreviewWorkerConfig,
        expand: impl Fn(&PlaceholderJob) -> io::Result<ExpandedCommand>,
    ) {
        let mut version = 0;
        loop {
            let request = self.requests.wait(|events| {
                if events.remove(&PaneKey::Quit).is_some() {
                    events.clear();
                    return None;
                }
                match events.remove(&PaneKey::Enqueue) {
                    Some(PaneEvent::Enqueue(request)) => Some(request),
                    _ => unreachable!("sole preview inbox consumer"),
                }
            });
            let Some(request) = request else { return };
            *request.canceled.worker.lock().unwrap() = Some(thread::current());
            if request.canceled.canceled() {
                continue;
            }
            let send = |delayed, result| {
                let event = PreviewEvent {
                    pane: self.id,
                    generation: request.generation,
                    result,
                };
                config.req_box.set(if delayed {
                    ReqEvent::PreviewDelayed(event)
                } else {
                    ReqEvent::PreviewDisplay(event)
                });
            };
            version += 1;
            let command_version = version;
            let Some(item) = &request.command.all_items.current else {
                send(
                    false,
                    PreviewResult {
                        version,
                        ..PreviewResult::default()
                    },
                );
                continue;
            };

            // Serialize startup and temp-file ownership with terminal shutdown.
            let mut running = self.command.lock().unwrap();
            if self.stopping.load(Ordering::Acquire) {
                return;
            }
            let started = expand(&request.command).and_then(|expanded| {
                let start = (|| {
                    let mut cmd = request
                        .command
                        .executor
                        .exec_command(&expanded.command, true)?;
                    sif_util::command_env(&mut cmd, &request.env);
                    let (reader, writer) = UnixStream::pair()?;
                    let interrupt = reader.try_clone()?;
                    cmd.stdout(OwnedFd::from(writer.try_clone()?))
                        .stderr(OwnedFd::from(writer));
                    let child = cmd.spawn().map_err(|err| {
                        let reason = if err.kind() == io::ErrorKind::InvalidInput {
                            "invalid argument".into()
                        } else {
                            sif_util::syscall_message(&err)
                        };
                        io::Error::new(
                            err.kind(),
                            format!("fork/exec {}: {reason}", cmd.get_program().display()),
                        )
                    })?;
                    Ok((child, reader, interrupt))
                })();
                match start {
                    Ok((child, reader, interrupt)) => {
                        *running = Some(RunningCmd {
                            process_group: Some(child.id()),
                            out: Some(interrupt),
                            temp_files: expanded.temp_files,
                        });
                        Ok((child, reader, config.cmd_wait.register()))
                    }
                    Err(err) => {
                        crate::functions::remove_files(&expanded.temp_files);
                        Err(err)
                    }
                }
            });
            drop(running);
            let (mut child, reader, _ticket) = match started {
                Ok(started) => started,
                Err(err) => {
                    let message = sif_util::syscall_message(&err);
                    send(
                        false,
                        PreviewResult {
                            version,
                            lines: Arc::from([Arc::from(message.into_bytes())]),
                            ..PreviewResult::default()
                        },
                    );
                    continue;
                }
            };

            let started = Instant::now();
            let mut delayed_at = Some(started + LOADING_DELAY);
            let mut tick_at = started + CHUNK_DELAY;
            let mut canceled = false;
            let mut kill_at = None;
            let mut rendered = false;
            let mut spinner_index = None;
            let spinner: &[&str] = if config.unicode {
                &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"]
            } else {
                &["-", "\\", "|", "/", "-", "\\", "|", "/"]
            };
            let display = |version, lines, spin: &str| {
                send(
                    false,
                    PreviewResult {
                        version,
                        lines,
                        spinner: spin.to_owned(),
                        cleared: version != command_version,
                        item: match item {
                            PlaceholderItem::Item(item) => Some(item.clone()),
                            PlaceholderItem::Empty => None,
                        },
                        empty_item: matches!(item, PlaceholderItem::Empty),
                    },
                );
            };
            thread::scope(|scope| {
                // Keep draining stdout and stderr together while the worker
                // handles deadlines and publishes snapshots. Do not reap before EOF.
                let (tx, rx) = mpsc::sync_channel(1);
                let (notify_exit, exited) = mpsc::channel();
                let worker = thread::current();
                let pid = child.id();
                scope.spawn(move || {
                    let mut reader = BufReader::with_capacity(READ_SIZE, reader);
                    loop {
                        // Hand over what has arrived at once: a thread switch for every line
                        // delays the first frame of a long preview on a busy machine.
                        let mut lines = Vec::new();
                        let done = loop {
                            let mut line = Vec::new();
                            let more = reader.read_until(b'\n', &mut line);
                            let complete = more.is_ok() && line.last() == Some(&b'\n');
                            if !line.is_empty() {
                                lines.push(line);
                            }
                            if !complete {
                                break true;
                            }
                            if !reader.buffer().contains(&b'\n') {
                                break false;
                            }
                        };
                        if tx.send(LineBatch { lines, done }).is_err() {
                            break;
                        }
                        worker.unpark();
                        if done {
                            // EOF can precede process exit. Wait without reaping so the
                            // PID remains reserved while cancellation can still signal it.
                            let _ = notify_exit.send(sif_util::observe_exit(pid));
                            worker.unpark();
                            break;
                        }
                    }
                });
                let mut lines = Vec::<Arc<[u8]>>::new();
                let mut eof = false;
                loop {
                    let now = Instant::now();
                    if !canceled && request.canceled.canceled() {
                        canceled = true;
                        delayed_at = None;
                        kill_at = Some(if rendered { now } else { now + CANCEL_WAIT });
                    }
                    if kill_at.is_some_and(|at| at <= now) {
                        self.kill_command(false);
                        kill_at = None;
                    }
                    if delayed_at.is_some_and(|at| at <= now) {
                        send(
                            true,
                            PreviewResult {
                                version: command_version,
                                ..PreviewResult::default()
                            },
                        );
                        delayed_at = None;
                    }
                    if tick_at <= now {
                        tick_at += CHUNK_DELAY;
                        if tick_at <= now {
                            tick_at = now + CHUNK_DELAY;
                        }
                        if !lines.is_empty() {
                            if let Some(i) = spinner_index {
                                display(version, Arc::from(lines.as_slice()), spinner[i]);
                                rendered = true;
                                spinner_index = Some((i + 1) % spinner.len());
                            } else {
                                spinner_index = Some(0);
                            }
                        }
                    }
                    if eof {
                        match exited.try_recv() {
                            Ok(Ok(())) => break,
                            Err(mpsc::TryRecvError::Empty) => (),
                            // If observation fails, stop the job before joining it.
                            _ => {
                                self.kill_command(false);
                                break;
                            }
                        }
                    } else {
                        match rx.try_recv() {
                            Ok(batch) => {
                                for mut line in batch.lines {
                                    if let Some(index) = memmem::find(&line, CLEAR_CODE) {
                                        lines.clear();
                                        line.drain(..index + CLEAR_CODE.len());
                                        version += 1;
                                    }
                                    if let Some(rows) = split_on_ind(&line, config.metrics) {
                                        lines.extend(rows.into_iter().map(Arc::from));
                                    } else {
                                        lines.push(Arc::from(line));
                                    }
                                }
                                eof = batch.done;
                                if eof {
                                    display(version, Arc::from(std::mem::take(&mut lines)), "");
                                    rendered = true;
                                }
                                continue;
                            }
                            Err(mpsc::TryRecvError::Empty) => (),
                            Err(mpsc::TryRecvError::Disconnected) => {
                                self.kill_command(false);
                                break;
                            }
                        }
                    }
                    let wake_at = [
                        delayed_at,
                        kill_at,
                        (!eof && !lines.is_empty()).then_some(tick_at),
                    ]
                    .into_iter()
                    .flatten()
                    .min();
                    // Output, exit, and cancellation leave a wake token even if
                    // notified just before parking here.
                    if let Some(at) = wake_at {
                        thread::park_timeout(at.saturating_duration_since(Instant::now()));
                    } else {
                        thread::park();
                    }
                }
            });
            // Reaping releases the PID; retire the kill handle under the same lock.
            let mut running = self.command.lock().unwrap();
            let _ = child.wait();
            if let Some(cmd) = running.take() {
                crate::functions::remove_files(&cmd.temp_files);
            }
        }
    }

    pub fn kill_command(&self, exiting: bool) {
        if let Some(cmd) = self.command.lock().unwrap().as_mut() {
            cmd.kill(exiting);
        }
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.requests.set(PaneEvent::Quit);
        self.kill_command(true);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PreviewDrag {
    pub pane: PaneId,
    pub kind: PreviewDragKind,
    pub y: i32,
    pub size: i32,
    pub position: WindowPosition,
    pub area: [i32; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PreviewDragKind {
    Text,
    Scrollbar,
    Border,
}

impl State {
    pub fn preview_context(&self, tmux: bool) -> PreviewContext {
        PreviewContext {
            metrics: self.metrics,
            term_size: self.term_size,
            unicode: self.layout.unicode,
            colored: self.theme.colored,
            tmux,
            scrollbar: !self.decorations.scrollbar.is_empty(),
            info_color: self.palette.col_info,
        }
    }

    pub fn print_previews(&mut self, context: PreviewContext) {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_preview");
        for pane in self.previews.iter_mut() {
            pane.print_preview(&mut self.renderer, context);
        }
    }

    pub fn print_preview_labels(&mut self, redraw: bool) {
        let first = self.previews.primary();
        let primary = first.border_shape(self.layout.kind, first.active_opts());
        let secondary = self
            .previews
            .secondary_preview()
            .map(|second| second.border_shape(self.layout.kind, first.active_opts()));
        for pane in self.previews.iter_mut() {
            let shape = if pane.id == PaneId::Primary {
                primary
            } else {
                secondary.expect("secondary exists")
            };
            print_label(
                &mut self.renderer,
                pane.border.as_mut(),
                &pane.label,
                self.metrics,
                &self.decorations.ellipsis,
                shape,
                redraw,
            );
        }
    }

    pub fn preview_results_ready(&self) -> bool {
        let (paused, query) = self.search_input();
        paused || query.iter().copied().eq(self.search.result_query.chars())
    }

    pub fn need_preview_window(&self) -> bool {
        let pane = self.previews.primary();
        pane.has_previewer() && !pane.opts.command.is_empty() && pane.opts.visible()
    }

    pub fn has_preview_window_on_right(&self) -> bool {
        let pane = self.previews.primary();
        pane.has_preview_window() && pane.active_opts().position == WindowPosition::Right
    }

    pub fn enqueue(&mut self, shared: &Shared, id: PaneId, command: &str, one_off: bool) {
        let pane = &mut self.previews[id];
        pane.refresh_on_wait = false;
        pane.merger = None;
        if command.is_empty() || !pane.active {
            return;
        }
        pane.index = self.list.current_index();
        pane.list_version = self.selection.version;
        pane.query = self.input.text.iter().collect();
        pane.result_query.clone_from(&self.search.result_query);
        let (_, list) = self.build_plus_list(command, false);
        let pane = &mut self.previews[id];
        if !one_off {
            pane.forced = false;
            if list.matched.is_some() {
                pane.merger = Some(Arc::clone(&self.list.merger));
            }
        }
        pane.cancel_preview();
        let canceled = Arc::new(PreviewCancel::default());
        pane.cancel = Some(Arc::clone(&canceled));
        let generation = pane.generation;
        let request = PreviewRequest {
            canceled,
            generation,
            command: self.placeholder_job(&shared.config, command.to_owned(), false, list),
            env: self.environ_impl(&shared.config, Some(id)),
        };
        self.previews[id]
            .worker
            .as_ref()
            .expect("active preview worker")
            .requests
            .set(PaneEvent::Enqueue(Box::new(request)));
    }

    pub fn refresh_preview(&mut self, shared: &Shared, id: PaneId) -> bool {
        if self.previews[id].active && !self.preview_results_ready() {
            self.previews[id].list_version = -1;
            return false;
        }
        let command = self.previews[id].opts.command.clone();
        self.enqueue(shared, id, &command, false);
        true
    }

    pub fn create_preview_windows(&mut self, y: i32, x: i32, mut width: i32, mut height: i32) {
        let (first, second) = self.previews.split_mut();
        let layout = self.layout;
        let borders = self.borders;
        let scrollbar = !self.decorations.scrollbar.is_empty();
        let first_opts = first.active_opts();
        let first_shape = first.border_shape(layout.kind, first_opts);
        if let Some(second) = second {
            let position = if first_opts.above_or_below() {
                WindowPosition::Right
            } else {
                WindowPosition::Down
            };
            let forced = second.forced;
            let opts = second.active_opts_mut();
            if opts.position != position {
                opts.position = position;
                opts.drag_size = 0;
            }
            if !opts.hidden && opts.size.size > 0.0 && (!opts.command.is_empty() || forced) {
                let size = if opts.drag_size > 0 {
                    SizeSpec {
                        size: f64::from(opts.drag_size),
                        percent: false,
                    }
                } else {
                    opts.size
                };
                let second_shape = second.border_shape(layout.kind, first_opts);
                let (w1, h1) = PreviewPane::minimum_size(first_shape, borders.width, scrollbar);
                let (w2, h2) = PreviewPane::minimum_size(second_shape, borders.width, scrollbar);
                if position == WindowPosition::Right && width >= w1 + w2 && height >= h1.max(h2) {
                    let n = calculate_size(width, size, w1, w2);
                    let (_, second_x, primary_width) =
                        crate::kernels::preview_axis(x, width, n, false, false);
                    width = primary_width;
                    second.create_window(
                        &mut self.renderer,
                        layout,
                        borders,
                        second_shape,
                        scrollbar,
                        y,
                        second_x,
                        n,
                        height,
                    );
                } else if position == WindowPosition::Down
                    && height >= h1 + h2
                    && width >= w1.max(w2)
                {
                    let n = calculate_size(height, size, h1, h2);
                    let (_, second_y, primary_height) =
                        crate::kernels::preview_axis(y, height, n, false, false);
                    height = primary_height;
                    second.create_window(
                        &mut self.renderer,
                        layout,
                        borders,
                        second_shape,
                        scrollbar,
                        second_y,
                        x,
                        width,
                        n,
                    );
                }
            }
        }
        first.create_window(
            &mut self.renderer,
            layout,
            borders,
            first_shape,
            scrollbar,
            y,
            x,
            width,
            height,
        );
    }

    pub fn begin_preview_drag(
        &mut self,
        context: PreviewContext,
        y: i32,
        x: i32,
    ) -> Option<PreviewDrag> {
        if !self.previews.primary().has_preview_window() {
            return None;
        }
        for pane in self.previews.iter_mut() {
            let Some(w) = &pane.window else { continue };
            let kind = if w.enclose(y, x) {
                PreviewDragKind::Text
            } else if context.scrollbar
                && x == w.left() + w.width()
                && w.enclose_y(y)
                && y - w.top() >= pane.preview_scroll(context).header_rows
            {
                PreviewDragKind::Scrollbar
            } else {
                continue;
            };
            return Some(PreviewDrag {
                pane: pane.id,
                kind,
                y: if kind == PreviewDragKind::Text { y } else { 0 },
                size: 0,
                position: WindowPosition::Up,
                area: [0; 2],
            });
        }
        let first = self.previews.primary();
        let position = first.drag_position(self.layout.kind);
        let border = |pane: &PreviewPane| PreviewDrag {
            pane: pane.id,
            kind: PreviewDragKind::Border,
            position,
            area: [self.layout.area_columns, self.layout.area_lines],
            size: pane.drag_size(),
            y: 0,
        };
        let b = first.border.as_ref().expect("primary preview border");
        let (mut in_x, mut in_y) = (b.enclose_x(x), b.enclose_y(y));
        if let Some(second) = self
            .previews
            .secondary_preview()
            .filter(|p| p.has_preview_window())
        {
            let divider = second.border.as_ref().expect("secondary preview border");
            if if second.drag_position(self.layout.kind) == WindowPosition::Down {
                in_x && (y == divider.top() || y == divider.top() - 1)
            } else {
                in_y && (x == divider.left() || x == divider.left() - 1)
            } {
                return Some(border(second));
            }
            in_x |= divider.enclose_x(x);
            in_y |= divider.enclose_y(y);
        }
        // The facing list border can be separated by the input, header or footer.
        let list = self.windows.list_border.as_ref();
        let shape = self.borders.list;
        let hit = match position {
            WindowPosition::Up => {
                in_x && (y == b.top() + b.height() - 1
                    || shape.has_top() && list.is_some_and(|w| y == w.top()))
            }
            WindowPosition::Down => {
                in_x && (y == b.top()
                    || shape.has_bottom() && list.is_some_and(|w| y == w.top() + w.height() - 1))
            }
            WindowPosition::Left => {
                in_y && (x == b.left() + b.width() - 1
                    || shape.has_left() && list.is_some_and(|w| x == w.left()))
            }
            WindowPosition::Right => {
                in_y && (x == b.left()
                    || shape.has_right() && list.is_some_and(|w| x == w.left() + w.width() - 1))
            }
            WindowPosition::Next | WindowPosition::Center => false,
        };
        hit.then(|| border(first))
    }
}
