use std::collections::HashMap;
use std::fmt;
use std::sync::mpsc::{Receiver, Sender};

use sif_tui::tui::{BorderShape, ColorTheme, EMPTY_THEME, NO_COLOR_THEME};

use crate::actions::{BindingEvent, Keymap};
use crate::constants::DEFAULT_JUMP_LABELS;
use crate::tokenizer::{Delimiter, Range, Token};

mod arguments;
mod parsers;
#[cfg(test)]
mod tests;
mod validation;

pub use arguments::{
    apply_preset, parse_args, parse_options, parse_options_with_env, parse_shell_words,
};
pub use parsers::{
    delimiter_regexp, first_line, nth_transformer, parse_algo, parse_border, parse_height,
    parse_info_style, parse_label_position, parse_layout, parse_margin, parse_marker_multi_line,
    parse_preview_window, parse_scheme, parse_size, parse_theme, parse_tiebreak,
    parse_tmux_options, parse_walker_opts, split_nth, str_lines,
};
pub(crate) use parsers::{go_lower, parse_float, parse_preview_window_tracking_alternative};
pub use validation::{
    border_columns, border_lines, input_border_faces_list, no_separator_line, post_process_options,
    resolve_input_border_shape, validate_options, validate_sign, validate_spinner,
};

pub const USAGE: &str = include_str!("options_usage.txt");
pub const DEFAULT_BORDER_SHAPE: BorderShape = BorderShape::Rounded;
pub const DEFAULT_INFO_PREFIX: &str = " < ";
pub const DEFAULT_TTY_DEVICE: &str = "/dev/tty";

/// Render an item from its already tokenized fields and item index.
pub type NthTransform = Box<dyn Fn(&[Token], i32) -> Vec<u8> + Send + Sync>;
/// Bind a parsed field expression to a delimiter once, before rendering items.
pub type NthTransformer = Box<dyn Fn(&Delimiter) -> NthTransform + Send + Sync>;
/// Output callback. Receives the record without its trailing separator.
pub type Printer = Box<dyn FnMut(&[u8]) + Send>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Case {
    #[default]
    Smart,
    Ignore,
    Respect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Criterion {
    #[default]
    Score,
    Chunk,
    Length,
    Begin,
    End,
    Pathname,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowPosition {
    #[default]
    Up,
    Down,
    Left,
    Right,
    Center,
    Next,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutType {
    #[default]
    Default,
    Reverse,
    ReverseList,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InfoStyle {
    #[default]
    Default,
    Right,
    Inline,
    InlineRight,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FuzzyAlgo {
    #[default]
    V2,
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackOption {
    pub enabled: bool,
    pub index: Option<i32>,
}

pub const TRACK_DISABLED: TrackOption = TrackOption {
    enabled: false,
    index: None,
};
pub const TRACK_ENABLED: TrackOption = TrackOption {
    enabled: true,
    index: None,
};

impl Default for TrackOption {
    fn default() -> Self {
        TRACK_DISABLED
    }
}

impl TrackOption {
    pub fn disabled(self) -> bool {
        !self.enabled
    }
    pub fn global(self) -> bool {
        self.enabled && self.index.is_none()
    }
    pub fn current(self) -> bool {
        self.enabled && self.index.is_some()
    }
}

pub fn track_current(index: i32) -> TrackOption {
    TrackOption {
        enabled: true,
        index: Some(index),
    }
}

pub use crate::history::History;
pub use crate::server::{ListenAddress, parse_listen_address};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeightSpec {
    pub size: f64,
    pub percent: bool,
    pub auto: bool,
    pub inverse: bool,
    pub index: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SizeSpec {
    pub size: f64,
    pub percent: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TmuxOptions {
    pub width: SizeSpec,
    pub height: SizeSpec,
    pub position: WindowPosition,
    pub index: i32,
    pub border: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelOpts {
    pub label: String,
    pub column: i32,
    pub bottom: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewOpts {
    pub command: String,
    pub position: WindowPosition,
    pub size: SizeSpec,
    pub drag_size: i32, // Inner size in cells after a drag, or zero to use size
    pub restore_hidden: bool, // A one-off preview temporarily revealed a hidden alternative
    pub was_separator: bool, // The preview border replaced the input separator before hiding
    pub scroll: String,
    pub hidden: bool,
    pub wrap: bool,
    pub wrap_word: bool,
    pub cycle: bool,
    pub follow: bool,
    pub info: bool,
    pub border: BorderShape,
    pub header_lines: i32,
    pub threshold: i32,
    pub alternative: Option<Box<PreviewOpts>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkerOpts {
    pub file: bool,
    pub dir: bool,
    pub hidden: bool,
    pub follow: bool,
}

pub struct Options {
    pub input: Option<Receiver<Vec<u8>>>,
    pub output: Option<Sender<Vec<u8>>>,
    pub no_winpty: bool,
    pub tmux: Option<TmuxOptions>,
    pub force_tty_in: bool,
    pub proxy_script: String,
    pub bash: bool,
    pub zsh: bool,
    pub fish: bool,
    pub nushell: bool,
    pub man: bool,
    pub fuzzy: bool,
    pub fuzzy_algo: FuzzyAlgo,
    pub scheme: String,
    pub extended: bool,
    pub phony: bool,
    pub inputless: bool,
    pub case: Case,
    pub normalize: bool,
    pub nth: Vec<Range>,
    pub freeze_left: i32,
    pub freeze_right: i32,
    pub with_nth: Option<NthTransformer>,
    pub with_nth_expr: String,
    pub accept_nth: Option<NthTransformer>,
    pub delimiter: Delimiter,
    pub sort: i32,
    pub raw: bool,
    pub track: TrackOption,
    pub id_nth: Vec<Range>,
    pub tac: bool,
    pub tail: i32,
    pub criteria: Vec<Criterion>,
    pub multi: i32,
    pub ansi: bool,
    pub mouse: bool,
    pub base_theme: Option<ColorTheme>,
    pub theme: Option<ColorTheme>,
    pub black: bool,
    pub bold: bool,
    pub height: HeightSpec,
    pub min_height: i32,
    pub layout: LayoutType,
    pub cycle: bool,
    pub wrap: bool,
    pub wrap_word: bool,
    pub wrap_sign: Option<String>,
    pub preview_wrap_sign: Option<String>,
    pub preview2_wrap_sign: Option<String>,
    pub multi_line: bool,
    pub cursor_line: bool,
    pub keep_right: bool,
    pub hscroll: bool,
    pub hscroll_off: i32,
    pub scroll_off: i32,
    pub file_word: bool,
    pub info_style: InfoStyle,
    pub info_prefix: String,
    pub info_command: String,
    pub ghost: String,
    pub separator: Option<String>,
    pub jump_labels: String,
    pub prompt: String,
    pub gutter: Option<String>,
    pub gutter_raw: Option<String>,
    pub pointer: Option<String>,
    pub marker: Option<String>,
    pub marker_multi: Option<[String; 3]>,
    pub query: String,
    pub select1: bool,
    pub exit0: bool,
    pub filter: Option<String>,
    pub toggle_sort: bool,
    pub expect: HashMap<BindingEvent, String>,
    pub keymap: Keymap,
    pub preview: PreviewOpts,
    pub preview2: PreviewOpts,
    pub print_query: bool,
    pub read_zero: bool,
    pub printer: Printer,
    pub print_sep: String,
    pub sync: bool,
    pub history: Option<History>,
    pub header: Vec<String>,
    pub header_lines: i32,
    pub header_first: bool,
    pub footer: Vec<String>,
    pub gap: i32,
    pub gap_line: Option<String>,
    pub ellipsis: Option<String>,
    pub scrollbar: Option<String>,
    pub spinner: Option<String>,
    pub margin: [SizeSpec; 4],
    pub padding: [SizeSpec; 4],
    pub border_shape: BorderShape,
    pub list_border_shape: BorderShape,
    pub input_border_shape: BorderShape,
    pub header_border_shape: BorderShape,
    pub header_lines_shape: BorderShape,
    pub footer_border_shape: BorderShape,
    pub input_label: LabelOpts,
    pub header_label: LabelOpts,
    pub footer_label: LabelOpts,
    pub border_label: LabelOpts,
    pub list_label: LabelOpts,
    pub preview_label: LabelOpts,
    pub preview2_label: LabelOpts,
    pub unicode: bool,
    pub ambidouble: bool,
    pub tabstop: i32,
    pub with_shell: String,
    pub listen_addr: Option<ListenAddress>,
    pub r#unsafe: bool,
    pub clear_on_exit: bool,
    pub walker_opts: WalkerOpts,
    pub walker_root: Vec<String>,
    pub walker_skip: Vec<String>,
    pub version: bool,
    pub help: bool,
    pub threads: i32,
    /// Benchmark duration in signed nanoseconds.
    pub bench: i64,
    pub default_border_shape: BorderShape,
    pub tty_default: String,
}

impl fmt::Display for SizeSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}",
            self.size as i64,
            if self.percent { "%" } else { "" }
        )
    }
}

impl PreviewOpts {
    pub fn visible(&self) -> bool {
        self.size.size > 0.0
            || self
                .alternative
                .as_ref()
                .is_some_and(|alt| alt.size.size > 0.0)
    }
    pub fn toggle(&mut self) {
        self.restore_hidden = false;
        self.hidden = !self.hidden;
    }
    pub fn border(&self, layout: LayoutType) -> BorderShape {
        if self.border != BorderShape::Line {
            return self.border;
        }
        match self.position {
            WindowPosition::Up => BorderShape::Bottom,
            WindowPosition::Down => BorderShape::Top,
            WindowPosition::Left => BorderShape::Right,
            WindowPosition::Right => BorderShape::Left,
            WindowPosition::Next if layout == LayoutType::Reverse => BorderShape::Bottom,
            WindowPosition::Next => BorderShape::Top,
            WindowPosition::Center => self.border,
        }
    }
    pub fn above_or_below(&self) -> bool {
        self.size.size > 0.0
            && matches!(
                self.position,
                WindowPosition::Up | WindowPosition::Down | WindowPosition::Next
            )
    }
    pub fn same_geometry(&self, other: &Self) -> bool {
        self.position == other.position
            && self.size == other.size
            && self.drag_size == other.drag_size
            && self.border == other.border
            && self.hidden == other.hidden
    }
    pub fn same_content_layout(&self, other: &Self) -> bool {
        self.wrap == other.wrap
            && self.wrap_word == other.wrap_word
            && self.header_lines == other.header_lines
            && self.info == other.info
            && self.scroll == other.scroll
    }
}

pub fn default_preview_opts(command: impl Into<String>) -> PreviewOpts {
    PreviewOpts {
        command: command.into(),
        position: WindowPosition::Right,
        size: SizeSpec {
            size: 50.0,
            percent: true,
        },
        drag_size: 0,
        restore_hidden: false,
        was_separator: false,
        scroll: String::new(),
        hidden: false,
        wrap: false,
        wrap_word: false,
        cycle: false,
        follow: false,
        info: true,
        border: DEFAULT_BORDER_SHAPE,
        header_lines: 0,
        threshold: 0,
        alternative: None,
    }
}

pub fn default_tmux_options(index: i32) -> TmuxOptions {
    let size = SizeSpec {
        size: 50.0,
        percent: true,
    };
    TmuxOptions {
        index,
        width: size,
        height: size,
        position: WindowPosition::Center,
        border: false,
    }
}

impl Default for Options {
    fn default() -> Self {
        default_options(&|name| std::env::var(name).ok())
    }
}

pub type EnvLookup<'a> = dyn Fn(&str) -> Option<String> + 'a;

pub fn default_options(env: &EnvLookup<'_>) -> Options {
    let no_color = env("NO_COLOR").is_some_and(|s| !s.is_empty());
    Options {
        input: Default::default(),
        output: Default::default(),
        no_winpty: Default::default(),
        tmux: Default::default(),
        force_tty_in: Default::default(),
        proxy_script: Default::default(),
        bash: Default::default(),
        zsh: Default::default(),
        fish: Default::default(),
        nushell: Default::default(),
        man: Default::default(),
        fuzzy: true,
        fuzzy_algo: Default::default(),
        scheme: Default::default(),
        extended: true,
        phony: Default::default(),
        inputless: Default::default(),
        case: Default::default(),
        normalize: true,
        nth: Default::default(),
        freeze_left: Default::default(),
        freeze_right: Default::default(),
        with_nth: Default::default(),
        with_nth_expr: Default::default(),
        accept_nth: Default::default(),
        delimiter: Default::default(),
        sort: 1000,
        raw: Default::default(),
        track: Default::default(),
        id_nth: Default::default(),
        tac: Default::default(),
        tail: Default::default(),
        criteria: Default::default(),
        multi: Default::default(),
        ansi: Default::default(),
        mouse: true,
        base_theme: no_color.then_some(NO_COLOR_THEME),
        theme: Some(if no_color {
            NO_COLOR_THEME
        } else {
            EMPTY_THEME
        }),
        black: Default::default(),
        bold: true,
        height: Default::default(),
        min_height: -10,
        layout: Default::default(),
        cycle: Default::default(),
        wrap: Default::default(),
        wrap_word: Default::default(),
        wrap_sign: Default::default(),
        preview_wrap_sign: Default::default(),
        preview2_wrap_sign: Default::default(),
        multi_line: true,
        cursor_line: Default::default(),
        keep_right: Default::default(),
        hscroll: true,
        hscroll_off: 10,
        scroll_off: 3,
        file_word: Default::default(),
        info_style: Default::default(),
        info_prefix: Default::default(),
        info_command: Default::default(),
        ghost: Default::default(),
        separator: Default::default(),
        jump_labels: DEFAULT_JUMP_LABELS.into(),
        prompt: "> ".into(),
        gutter: Default::default(),
        gutter_raw: Default::default(),
        pointer: Default::default(),
        marker: Default::default(),
        marker_multi: Default::default(),
        query: Default::default(),
        select1: Default::default(),
        exit0: Default::default(),
        filter: Default::default(),
        toggle_sort: Default::default(),
        expect: Default::default(),
        keymap: Default::default(),
        preview: default_preview_opts(""),
        preview2: default_preview_opts(""),
        print_query: Default::default(),
        read_zero: Default::default(),
        printer: Box::new(|line| {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(line).and_then(|()| out.write_all(b"\n"));
        }),
        print_sep: "\n".into(),
        sync: Default::default(),
        history: Default::default(),
        header: Default::default(),
        header_lines: Default::default(),
        header_first: Default::default(),
        footer: Default::default(),
        gap: Default::default(),
        gap_line: Default::default(),
        ellipsis: Default::default(),
        scrollbar: Default::default(),
        spinner: Default::default(),
        margin: Default::default(),
        padding: Default::default(),
        border_shape: Default::default(),
        list_border_shape: Default::default(),
        input_border_shape: Default::default(),
        header_border_shape: Default::default(),
        header_lines_shape: Default::default(),
        footer_border_shape: Default::default(),
        input_label: Default::default(),
        header_label: Default::default(),
        footer_label: Default::default(),
        border_label: Default::default(),
        list_label: Default::default(),
        preview_label: Default::default(),
        preview2_label: Default::default(),
        unicode: true,
        ambidouble: env("RUNEWIDTH_EASTASIAN").as_deref() == Some("1"),
        tabstop: 8,
        with_shell: Default::default(),
        listen_addr: Default::default(),
        r#unsafe: Default::default(),
        clear_on_exit: true,
        walker_opts: WalkerOpts {
            file: true,
            dir: false,
            hidden: true,
            follow: true,
        },
        walker_root: vec![".".into()],
        walker_skip: vec![".git".into(), "node_modules".into()],
        version: Default::default(),
        help: Default::default(),
        threads: Default::default(),
        bench: Default::default(),
        default_border_shape: DEFAULT_BORDER_SHAPE,
        tty_default: DEFAULT_TTY_DEVICE.into(),
    }
}
