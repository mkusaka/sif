//! Interactive terminal built on the native light renderer.
//!
//! Go's borrowed item pointers crossing event boundaries become chunk-backed
//! owned references; drawing uses the engine's borrowed `ItemRef`. Window and
//! pane identities are values, not aliases into `State`. The light renderer's
//! input half moves to the input worker after startup.

// The subsystem is being filled in by file group. Remove this when wired up.
#![allow(dead_code, unused_variables)]

mod actions_change;
mod actions_exec;
mod actions_input;
mod actions_list;
mod actions_misc;
mod actions_preview;
#[cfg(feature = "bench-internals")]
#[doc(hidden)]
pub mod bench_support;
mod event_loop;
mod exec;
mod interrupt;
mod layout;
mod list;
mod placeholder;

#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub use placeholder::exercise_placeholder_parser;
mod preview;
mod preview_render;
mod render;
mod selection;
mod status;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use sif_tui::{
    CancelHandle, ColorTheme, EventType, Input, LightInput, LightRenderer, Palette, Renderer,
    TermSize,
};
use sif_util::eventbox::{Event as KeyedEvent, EventBox};
use sif_util::slab::Slab;
use sif_util::util_unix::Executor;
use sif_util::width::AmbiguousWidth;

use crate::actions::{Action, ActionType, BindingEvent, Keymap};
use crate::constants::{INITIAL_DELAY, INITIAL_DELAY_TAC, SLAB16_SIZE, SLAB32_SIZE};
use crate::events::{Event as CoreEvent, EventType as CoreEventType, ReloadCommand};
use crate::history::History;
use crate::options::{InfoStyle, NthTransform, Options, Printer, TrackOption};
use crate::proxy::{
    NativeLabelSetter, NativePaneEnv, PaneZoomer, native_label_setter, new_pane_zoomer,
};
use crate::{Delimiter, Item, Merger, Range, Revision};

use self::event_loop::{ActionSlot, LoopChannels, LoopEvent, Startup};
use self::exec::{Background, Become, CommandWait};
use self::layout::{Borders, Labels, LayoutState, Windows};
use self::list::{FocusedItem, ListCache, ListState, WaitState};
use self::preview::{PaneId, Previews};
use self::render::{Decorations, Prompt, TextMetrics};

pub use self::exec::Environment;
pub use self::placeholder::ExpandedCommand;
pub use self::status::{Status, StatusItem};

pub type CoordinatorEvents = EventBox<CoreEvent<SearchRequest>>;

#[derive(Clone)]
pub struct Terminal(Arc<Shared>);

struct Shared {
    config: Config,
    ui: Mutex<()>,
    state: Mutex<State>,
    req_box: Arc<EventBox<ReqEvent>>,
    event_box: Arc<CoordinatorEvents>,
    channels: LoopChannels,
    input: Mutex<Option<LightInput>>,
    cancel_input: CancelHandle,
    running: AtomicBool,
    executing: AtomicBool,
    become_slot: Mutex<Option<Become>>,
    cmd_wait: Arc<CommandWait>,
    background: Arc<Background>,
}

struct Config {
    init_delay: Duration,
    has_start_actions: bool,
    has_result_actions: bool,
    has_focus_actions: bool,
    has_load_actions: bool,
    has_resize_actions: bool,
    fullscreen: bool,
    listen_addr: Option<crate::options::ListenAddress>,
    listen_unsafe: bool,
    tty_default: String,
    tty_in: File,
    proxy_script: String,
    clean_exit: bool,
    print_query: bool,
    print_sep: String,
    executor: Arc<Executor>,
    delimiter: Delimiter,
    ansi: bool,
    tmux: bool,
    metrics: TextMetrics,
    expect: HashMap<BindingEvent, String>,
    set_native_label: Option<NativeLabelSetter>,
}

struct State {
    renderer: LightRenderer,
    windows: Windows,
    theme: ColorTheme,
    palette: Palette,
    metrics: TextMetrics,
    layout: LayoutState,
    /// Shared with the renderer if `--height` adapts to the content.
    adaptive_layout: Option<Arc<Mutex<layout::LayoutMeasure<crate::options::PreviewOpts>>>>,
    borders: Borders,
    labels: Labels,
    decorations: Decorations,
    input: InputState,
    info: InfoState,
    sections: Sections,
    list: ListState,
    list_cache: ListCache,
    last_list: Option<ListState>,
    last_list_height: i32,
    selection: SelectionState,
    search: SearchState,
    tracking: TrackingState,
    wait: WaitState,
    previews: Previews,
    binding: BindingState,
    output: OutputState,
    suppress: bool,
    term_size: TermSize,
    listen_port: Option<u16>,
    listener: Option<crate::server::HttpListener>,
    pane_zoom: Option<Box<dyn PaneZoomer>>,
}

struct InputState {
    text: Vec<char>,
    override_query: Option<Arc<[char]>>,
    cx: usize,
    xoffset: usize,
    yanked: Vec<char>,
    paused: bool,
    inputless: bool,
    ghost: String,
    prompt_string: String,
    prompt: Prompt,
    query_len: [i32; 2],
    word_rubout: &'static str,
    word_next: &'static str,
    sub_word_rubout: &'static str,
    sub_word_next: &'static str,
    history: Option<History>,
}

struct InfoState {
    command: String,
    style: InfoStyle,
    prefix: String,
    spinner: Vec<String>,
    spinner_width: i32,
    count: usize,
    progress: i32,
    reading: bool,
    reading_sync: bool,
    failed: Option<std::ffi::OsString>,
}

struct Sections {
    header_visible: bool,
    header_first: bool,
    header_lines: usize,
    header: Vec<Item>,
    header0: Vec<String>,
    footer: Vec<String>,
    click_header: Option<(i32, i32)>,
    click_footer: Option<(i32, i32)>,
}

struct SelectionState {
    multi: usize,
    version: i64,
    pending: HashMap<Vec<u8>, i64>,
    target_index: Option<i32>,
}

struct SearchState {
    sort: bool,
    toggle_sort: bool,
    result_query: String,
    nth: Vec<Range>,
    nth_current: Vec<Range>,
    with_nth_default: String,
    with_nth_expr: String,
    with_nth_enabled: bool,
    excluded: Exclusions,
    revision: Revision,
    before_with_nth: Option<Revision>,
    pass_merger: Arc<Merger>,
    trigger_load: bool,
    pending_req_list: bool,
    slab: Slab,
    match_scratch: Item,
}

struct TrackingState {
    track: TrackOption,
    id_nth: Vec<Range>,
    key: Vec<u8>,
    blocked: bool,
    sync: bool,
    key_cache: HashMap<i32, bool>,
    last_focus: FocusedItem,
}

struct BindingState {
    keymap: Keymap,
    keymap_org: Keymap,
    argument_overrides: HashMap<ActionSlot, String>,
    pressed: String,
    last_action: Action,
    last_key: String,
    last_activity: Instant,
    jumping: JumpMode,
    jump_labels: String,
}

struct OutputState {
    printer: Printer,
    print_queue: Vec<Vec<u8>>,
    accept_nth: Option<NthTransform>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum JumpMode {
    #[default]
    Disabled,
    Enabled,
    AcceptEnabled,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ResumableState {
    #[default]
    Disabled,
    Paused,
    Enabled,
}

impl ResumableState {
    fn enabled(self) -> bool {
        self == Self::Enabled
    }

    fn force(&mut self, flag: bool) {
        *self = if flag { Self::Enabled } else { Self::Disabled };
    }

    fn set(&mut self, flag: bool) {
        if *self != Self::Disabled {
            *self = if flag { Self::Enabled } else { Self::Paused };
        }
    }
}

/// Immutable transformation identity. `None` inside a spec restores original
/// text; no spec on the request means that the transform is unchanged.
pub struct WithNthSpec {
    pub transform: Option<NthTransform>,
}

#[derive(Clone, Default)]
pub struct Exclusions {
    pub version: u64,
    pub indices: Arc<HashSet<i32>>,
}

impl Exclusions {
    fn add(&mut self, indices: impl IntoIterator<Item = i32>) {
        Arc::make_mut(&mut self.indices).extend(indices);
        self.version += 1;
    }
}

pub struct SearchRequest {
    pub sort: bool,
    pub nth: Vec<Range>,
    pub with_nth: Option<Arc<WithNthSpec>>,
    pub header_lines: usize,
    pub command: Option<ReloadCommand>,
    pub changed: bool,
    pub excluded: Exclusions,
    pub revision: Revision,
}

impl SearchRequest {
    pub fn submit(mut self, events: &CoordinatorEvents) {
        let mut discarded = None;
        events.update(CoreEventType::SearchNew, |previous| {
            if let Some(CoreEvent::SearchNew(previous)) = previous {
                self.changed |= previous.changed;
                if self.command.is_none() {
                    self.command = previous.command;
                } else {
                    discarded = previous.command;
                }
            }
            CoreEvent::SearchNew(self)
        });
        if let Some(mut command) = discarded {
            command.cleanup();
        }
    }
}

// Declaration order is render priority; Primary sorts before Secondary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Req {
    Resize,
    Reinit,
    FullRedraw,
    Jump,
    Prompt,
    Info,
    Header,
    Footer,
    List,
    RedrawInputLabel,
    RedrawHeaderLabel,
    RedrawFooterLabel,
    RedrawListLabel,
    RedrawBorderLabel,
    RedrawPreviewLabel,
    PreviewDisplay(PaneId),
    PreviewRefresh,
    PreviewDelayed(PaneId),
    Activate,
    Close,
    PrintQuery,
    Become,
    Quit,
    Fatal,
}

fn is_terminal_event(req: Req) -> bool {
    matches!(
        req,
        Req::Close | Req::PrintQuery | Req::Become | Req::Quit | Req::Fatal
    )
}

enum ReqEvent {
    Request(Req),
    PreviewDisplay(preview::PreviewEvent),
    PreviewDelayed(preview::PreviewEvent),
}

impl KeyedEvent for ReqEvent {
    type Key = Req;

    fn key(&self) -> Req {
        match self {
            Self::Request(req) => *req,
            Self::PreviewDisplay(event) => Req::PreviewDisplay(event.pane),
            Self::PreviewDelayed(event) => Req::PreviewDelayed(event.pane),
        }
    }
}

impl Shared {
    fn request(&self, req: Req) {
        self.req_box.set(ReqEvent::Request(req));
    }
}

fn trim_query(query: &str) -> Vec<char> {
    query
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect()
}

fn may_trigger_preview(opts: &Options, secondary: bool) -> bool {
    use ActionType::*;
    opts.listen_addr.is_some()
        || opts.keymap.values().flatten().any(|action| match action.t {
            Preview | ChangePreview => action.preview2 == secondary,
            ChangePreviewLabel | TransformPreviewLabel | BgTransformPreviewLabel => {
                secondary && action.preview2
            }
            Transform | BgTransform => true,
            _ => false,
        })
}

fn make_spinner(unicode: bool) -> Vec<String> {
    let frames = if unicode {
        "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"
    } else {
        "-\\|/-\\|/"
    };
    frames.chars().map(|c| c.to_string()).collect()
}

// Each grapheme cluster is a frame. Pad narrower frames to the widest one.
fn parse_spinner(text: &str, ambiguous: AmbiguousWidth) -> (Vec<String>, i32) {
    let frames: Vec<_> = sif_util::width::graphemes(text.as_bytes(), ambiguous).collect();
    let width = frames.iter().map(|&(_, width)| width).max().unwrap_or(0);
    let frames = frames
        .into_iter()
        .map(|(frame, frame_width)| {
            let mut frame = std::str::from_utf8(frame)
                .expect("grapheme in valid UTF-8")
                .to_owned();
            frame.extend(std::iter::repeat_n(' ', (width - frame_width) as usize));
            frame
        })
        .collect();
    (frames, width)
}

impl Terminal {
    /// Construct but do not initialize the renderer or start input. Postprocess
    /// options before this call. The printer is moved in from `Options` by Run.
    pub fn new(
        opts: &Options,
        event_box: Arc<CoordinatorEvents>,
        executor: Arc<Executor>,
        printer: Printer,
        native_pane: &NativePaneEnv,
    ) -> io::Result<Self> {
        let tty = sif_tui::tty_in(&opts.tty_default)?;
        let terminal = Self::with_tty(opts, event_box, executor, printer, native_pane, tty, None)?;
        terminal.start_server()?;
        Ok(terminal)
    }

    fn with_tty(
        opts: &Options,
        event_box: Arc<CoordinatorEvents>,
        executor: Arc<Executor>,
        printer: Printer,
        native_pane: &NativePaneEnv,
        tty_in: File,
        output: Option<Box<dyn io::Write + Send>>,
    ) -> io::Result<Self> {
        let primary = !opts.preview.command.is_empty() || may_trigger_preview(opts, false);
        let secondary = !opts.preview2.command.is_empty()
            || !opts.preview2_label.label.is_empty()
            || may_trigger_preview(opts, true);
        let fullscreen = !opts.height.auto
            && (opts.height.size == 0.0 || opts.height.percent && opts.height.size == 100.0);
        let metrics = TextMetrics::new(opts.tabstop, opts.ambidouble);
        let borders = Borders::new(opts, fullscreen, metrics);
        let mut theme = opts.theme.unwrap_or(sif_tui::NO_COLOR_THEME);
        let base_theme = opts
            .base_theme
            .as_ref()
            .unwrap_or_else(|| sif_tui::light_unix::default_theme());
        let palette = sif_tui::init_theme(
            &mut theme,
            base_theme,
            opts.bold,
            opts.black,
            opts.input_border_shape.visible(),
            opts.header_border_shape.visible() || opts.header_lines_shape.visible(),
            borders.header == sif_tui::BorderShape::Inline
                || borders.header_lines == sif_tui::BorderShape::Inline,
            borders.footer == sif_tui::BorderShape::Inline,
        );
        let input_file = tty_in.try_clone()?;
        let height = layout::initial_height_fn(opts, primary, fullscreen);
        let (mut renderer, input) = match output {
            Some(out) => LightRenderer::with_output(
                input_file,
                out,
                theme,
                palette.clone(),
                opts.mouse,
                opts.tabstop,
                opts.clear_on_exit,
                fullscreen,
                height,
            ),
            None => sif_tui::new_light_renderer(
                &opts.tty_default,
                input_file,
                theme,
                palette.clone(),
                opts.mouse,
                opts.tabstop,
                opts.clear_on_exit,
                fullscreen,
                height,
            ),
        };
        renderer.set_ambiguous_width(metrics.ambiguous);
        if opts.inputless {
            renderer.hide_cursor();
        }
        let has = |ty: EventType| opts.keymap.contains_key(&ty.into());
        let channels = LoopChannels::new();
        let config = Config {
            init_delay: if opts.sync {
                Duration::ZERO
            } else if opts.tac {
                INITIAL_DELAY_TAC
            } else {
                INITIAL_DELAY
            },
            has_start_actions: has(EventType::Start),
            has_load_actions: has(EventType::Load),
            has_result_actions: has(EventType::Result) || has(EventType::ResultFinal),
            has_focus_actions: has(EventType::Focus),
            has_resize_actions: opts
                .keymap
                .get(&EventType::Resize.into())
                .is_some_and(|keys| !keys.is_empty())
                || opts
                    .expect
                    .get(&EventType::Resize.into())
                    .is_some_and(|key| !key.is_empty()),
            fullscreen,
            listen_addr: opts.listen_addr.clone(),
            listen_unsafe: opts.r#unsafe,
            tty_default: opts.tty_default.clone(),
            tty_in,
            proxy_script: opts.proxy_script.clone(),
            clean_exit: opts.clear_on_exit,
            print_query: opts.print_query,
            print_sep: opts.print_sep.clone(),
            executor,
            delimiter: opts.delimiter.clone(),
            ansi: opts.ansi,
            tmux: std::env::var_os("TMUX").is_some_and(|value| !value.is_empty()),
            metrics,
            expect: opts.expect.clone(),
            set_native_label: native_label_setter(native_pane),
        };
        let init = config.has_start_actions;
        let cancel_input = input.cancel_handle();
        let terminal = Self(Arc::new(Shared {
            config,
            ui: Mutex::new(()),
            req_box: Arc::new(EventBox::new()),
            event_box,
            channels,
            input: Mutex::new(Some(input)),
            cancel_input,
            running: AtomicBool::new(true),
            executing: AtomicBool::new(false),
            become_slot: Mutex::new(None),
            cmd_wait: Arc::new(CommandWait::default()),
            background: Arc::new(Background::default()),
            state: Mutex::new(State::new(
                opts,
                renderer,
                theme,
                palette,
                borders,
                metrics,
                printer,
                primary,
                secondary,
                new_pane_zoomer(native_pane),
            )?),
        }));
        if init {
            terminal
                .0
                .channels
                .send(LoopEvent::Internal(EventType::Start.as_event()));
        }
        Ok(terminal)
    }

    fn defer_activation(&self) -> bool {
        self.0.config.defer_activation()
    }

    /// Release startup, with an item count only for adaptive height.
    pub fn start(&self, items: Option<usize>) -> Result<(), mpsc::SendError<Option<usize>>> {
        self.0
            .channels
            .start
            .send(Startup::Render(items))
            .map_err(|_| mpsc::SendError(items))
    }

    pub fn request_quit(&self) {
        // A deferred session might quit before the render worker is started.
        let _ = self.0.channels.start.try_send(Startup::Shutdown);
        self.0.request(Req::Quit);
    }

    pub fn wait_for_commands(&self) {
        self.0.cmd_wait.wait();
    }

    pub fn has_exited(&self) -> bool {
        !self.0.running.load(Ordering::Acquire)
    }
}

impl Config {
    fn defer_activation(&self) -> bool {
        self.init_delay.is_zero()
            && (self.has_start_actions
                || self.has_load_actions
                || self.has_result_actions
                || self.has_focus_actions)
    }
}

impl State {
    fn new(
        opts: &Options,
        renderer: LightRenderer,
        theme: ColorTheme,
        palette: Palette,
        borders: Borders,
        metrics: TextMetrics,
        printer: Printer,
        primary: bool,
        secondary: bool,
        pane_zoom: Option<Box<dyn PaneZoomer>>,
    ) -> io::Result<Self> {
        let text = trim_query(&opts.query);
        let history = opts.history.clone();
        let (spinner, spinner_width) = opts.spinner.as_ref().map_or_else(
            || (make_spinner(opts.unicode), 1),
            |spinner| parse_spinner(spinner, metrics.ambiguous),
        );
        let (word_rubout, word_next) = if opts.file_word {
            (r"/[^/]", r"[^/]/|(.$)")
        } else {
            (r"[^\pL\pN][\pL\pN]", r"[\pL\pN][^\pL\pN]|(.$)")
        };
        let merger = Arc::new(Merger::empty(Revision::default()));
        let decorations = Decorations::new(opts, metrics, &palette);
        let previews = Previews::new(opts, &palette, metrics, &decorations, primary, secondary);
        let labels = Labels::new(opts, &palette, metrics);
        let prompt = render::parse_prompt(&opts.prompt, palette.col_prompt, metrics);
        Ok(Self {
            renderer,
            windows: Windows::default(),
            theme,
            palette,
            metrics,
            borders,
            labels,
            layout: LayoutState::new(opts),
            decorations,
            previews,
            input: InputState {
                cx: text.len(),
                text,
                override_query: None,
                xoffset: 0,
                yanked: Vec::new(),
                paused: opts.phony,
                inputless: opts.inputless,
                ghost: opts.ghost.clone(),
                prompt_string: opts.prompt.clone(),
                prompt,
                query_len: [0; 2],
                word_rubout,
                word_next,
                sub_word_rubout: r"[a-z][A-Z]|[^\pL\pN][\pL\pN]",
                sub_word_next: r"[a-z][A-Z]|[\pL\pN][^\pL\pN]|(.$)",
                history,
            },
            info: InfoState {
                command: opts.info_command.clone(),
                style: opts.info_style,
                prefix: opts.info_prefix.clone(),
                spinner,
                spinner_width,
                count: 0,
                progress: 0,
                reading: true,
                reading_sync: false,
                failed: None,
            },
            sections: Sections {
                header_visible: true,
                header_first: opts.header_first,
                header_lines: opts.header_lines.max(0) as usize,
                header: Vec::new(),
                header0: opts.header.clone(),
                footer: opts.footer.clone(),
                click_header: None,
                click_footer: None,
            },
            list: ListState::new(Arc::clone(&merger), opts),
            last_list: None,
            last_list_height: 0,
            list_cache: ListCache::default(),
            selection: SelectionState {
                multi: opts.multi.max(0) as usize,
                target_index: None,
                pending: HashMap::new(),
                version: 0,
            },
            search: SearchState {
                sort: opts.sort > 0,
                toggle_sort: opts.toggle_sort,
                result_query: String::new(),
                nth: opts.nth.clone(),
                nth_current: opts.nth.clone(),
                with_nth_default: opts.with_nth_expr.clone(),
                with_nth_expr: opts.with_nth_expr.clone(),
                with_nth_enabled: opts.with_nth.is_some(),
                excluded: Exclusions::default(),
                revision: Revision::default(),
                before_with_nth: None,
                pass_merger: merger,
                trigger_load: false,
                pending_req_list: false,
                slab: Slab::new(SLAB16_SIZE, SLAB32_SIZE),
                match_scratch: Item::default(),
            },
            tracking: TrackingState {
                track: opts.track,
                id_nth: opts.id_nth.clone(),
                key: Vec::new(),
                blocked: false,
                sync: false,
                key_cache: HashMap::new(),
                last_focus: FocusedItem::default(),
            },
            wait: WaitState {
                searching: true,
                ..WaitState::default()
            },
            suppress: true,
            binding: BindingState {
                keymap: opts.keymap.clone(),
                keymap_org: opts.keymap.clone(),
                argument_overrides: HashMap::new(),
                pressed: String::new(),
                last_action: Action::new(ActionType::Start),
                last_key: String::new(),
                last_activity: Instant::now(),
                jumping: JumpMode::Disabled,
                jump_labels: opts.jump_labels.clone(),
            },
            output: OutputState {
                printer,
                print_queue: Vec::new(),
                accept_nth: opts.accept_nth.as_ref().map(|make| make(&opts.delimiter)),
            },
            adaptive_layout: None,
            term_size: TermSize::default(),
            listen_port: None,
            listener: None,
            pane_zoom,
        })
    }
}

/// The guard can be released across waits and child I/O, then reacquired in
/// UI-before-state order. The render loop installs its existing UI guard here.
struct LockedState<'a> {
    shared: &'a Shared,
    state: Option<MutexGuard<'a, State>>,
    ui: Option<MutexGuard<'a, ()>>,
}

impl<'a> LockedState<'a> {
    fn lock(shared: &'a Shared, with_ui: bool) -> Self {
        let ui = with_ui.then(|| sif_util::trace_measure!("wait_ui", shared.ui.lock().unwrap()));
        let state = Some(sif_util::trace_measure!(
            "wait_state",
            shared.state.lock().unwrap()
        ));
        Self { shared, state, ui }
    }

    fn unlock(&mut self) {
        drop(self.state.take());
    }

    fn relock(&mut self) {
        assert!(self.state.is_none());
        self.state = Some(sif_util::trace_measure!(
            "wait_state",
            self.shared.state.lock().unwrap()
        ));
    }
}

impl std::ops::Deref for LockedState<'_> {
    type Target = State;
    fn deref(&self) -> &State {
        self.state.as_deref().expect("state guard required")
    }
}

#[cfg(test)]
fn test_terminal(opts: Options) -> Terminal {
    test_terminal_with_printer(opts, Printer::discard())
}

#[cfg(test)]
pub(crate) fn test_terminal_with_printer(mut opts: Options, printer: Printer) -> Terminal {
    crate::options::post_process_options(&mut opts);
    Terminal::with_tty(
        &opts,
        Arc::new(CoordinatorEvents::new()),
        Arc::new(Executor::new("sh -c")),
        printer,
        &NativePaneEnv::default(),
        File::open("/dev/null").unwrap(),
        Some(Box::new(io::sink())),
    )
    .unwrap()
}

#[cfg(test)]
impl Terminal {
    pub(crate) fn test_display_pattern(&self) -> Option<Arc<crate::pattern::Pattern>> {
        self.0.state.lock().unwrap().list.display_pattern.clone()
    }
}

impl std::ops::DerefMut for LockedState<'_> {
    fn deref_mut(&mut self) -> &mut State {
        self.state.as_deref_mut().expect("state guard required")
    }
}
