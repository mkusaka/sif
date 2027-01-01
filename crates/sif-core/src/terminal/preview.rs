use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use sif_tui::{
    BorderShape, ColorPair, LightRenderer, LightWindow, Palette, Renderer, Window, WindowType,
    make_border_style,
};
use sif_util::eventbox::{Event as KeyedEvent, EventBox};

use crate::Merger;
use crate::options::{LabelOpts, LayoutType, Options, PreviewOpts, WindowPosition};

use super::exec::{CommandWait, Environment, RunningCmd};
use super::layout::{BorderLabel, Borders, LayoutState, border_columns, border_lines, print_label};
use super::list::OwnedItemRef;
use super::placeholder::PlaceholderJob;
use super::preview_render::{PreviewContext, PreviewScroll, PreviewScrollKey, ScrollPlaceholders};
use super::render::{Decorations, TextMetrics};
use super::{ReqEvent, ResumableState, Shared, State};

pub(super) const CLEAR_CODE: &[u8] = b"\x1b[2J";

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
    pub cancel: Option<Arc<AtomicBool>>,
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

pub(super) struct EachLine {
    pub line: Vec<u8>,
    pub outcome: std::io::Result<bool>, // true at EOF (the final bytes may be nonempty)
}

pub(super) struct PreviewRequest {
    pub canceled: Arc<AtomicBool>,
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
            cancel.store(true, Ordering::Release);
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
        todo!("display")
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
        let (min_width, min_height) = Self::minimum_size(shape, borders.width, scrollbar);
        let y = y + i32::from(shape.has_top());
        let x = x + (1 + borders.width) * i32::from(shape.has_left());
        let mut window = renderer.new_window(
            y,
            x,
            width - min_width + 1,
            height - min_height + 1,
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
        todo!("run")
    }

    pub fn kill_command(&self, exiting: bool) {
        if let Some(cmd) = self.command.lock().unwrap().as_mut() {
            cmd.kill(exiting);
        }
    }

    pub fn finish_command(&self) {
        if let Some(cmd) = self.command.lock().unwrap().take() {
            crate::functions::remove_files(&cmd.temp_files);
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
        todo!("enqueue")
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

    pub fn create_preview_windows(&mut self, y: i32, x: i32, width: i32, height: i32) {
        todo!("createPreviewWindows")
    }

    pub fn begin_preview_drag(
        &mut self,
        context: PreviewContext,
        y: i32,
        x: i32,
    ) -> Option<PreviewDrag> {
        todo!("beginPreviewDrag")
    }
}
