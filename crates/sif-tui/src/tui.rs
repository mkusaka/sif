//! Shared terminal types and rendering interfaces.

use std::fmt;
use std::io;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Attr(pub i32);

impl Attr {
    pub const UNDEFINED: Self = Self(0);
    pub const BOLD: Self = Self(1);
    pub const BLINK: Self = Self(2);
    pub const REVERSE: Self = Self(4);
    pub const UNDERLINE: Self = Self(8);
    pub const DIM: Self = Self(16);
    pub const ITALIC: Self = Self(32);
    pub const STRIKE_THROUGH: Self = Self(64);
    pub const REGULAR: Self = Self(1 << 8);
    pub const CLEAR: Self = Self(1 << 9);
    pub const BOLD_FORCE: Self = Self(1 << 10);
    pub const FULL_BG: Self = Self(1 << 11);
    pub const STRIP: Self = Self(1 << 12);
    pub const UNDERLINE_STYLE_SHIFT: u32 = 13;
    pub const UNDERLINE_STYLE_MASK: Self = Self(7 << Self::UNDERLINE_STYLE_SHIFT);
    pub const UL_STYLE_DOUBLE: Self = Self(1 << Self::UNDERLINE_STYLE_SHIFT);
    pub const UL_STYLE_CURLY: Self = Self(2 << Self::UNDERLINE_STYLE_SHIFT);
    pub const UL_STYLE_DOTTED: Self = Self(3 << Self::UNDERLINE_STYLE_SHIFT);
    pub const UL_STYLE_DASHED: Self = Self(4 << Self::UNDERLINE_STYLE_SHIFT);

    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
    pub fn underline_style(self) -> Self {
        self & Self::UNDERLINE_STYLE_MASK
    }
    pub fn merge(self, other: Self) -> Self {
        if other.intersects(Self::REGULAR) {
            // Only keep bold set by the system.
            return (other & !Self::REGULAR) | (self & Self::BOLD_FORCE);
        }
        let merged = (self & !Self::REGULAR) | other;
        if other.intersects(Self::UNDERLINE) {
            (merged & !Self::UNDERLINE_STYLE_MASK) | other.underline_style()
        } else {
            merged
        }
    }
}

impl std::ops::BitOr for Attr {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
impl std::ops::BitOrAssign for Attr {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = *self | rhs;
    }
}
impl std::ops::BitAnd for Attr {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}
impl std::ops::BitAndAssign for Attr {
    fn bitand_assign(&mut self, rhs: Self) {
        *self = *self & rhs;
    }
}
impl std::ops::Not for Attr {
    type Output = Self;
    fn not(self) -> Self {
        Self(!self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Event {
    pub event_type: EventType,
    pub char: char,
    pub mouse_event: Option<MouseEvent>,
}

impl Event {
    /// Remove mouse details when looking up bindings.
    pub const fn comparable(self) -> Self {
        Self {
            mouse_event: None,
            ..self
        }
    }
    pub fn printable(self) -> bool {
        self.event_type == EventType::Rune && crate::width::is_graphic(self.char)
    }
    pub fn key_name(self) -> String {
        use EventType::*;
        if let Some(mouse) = self.mouse_event {
            return mouse.name();
        }
        if self.event_type >= Invalid {
            return String::new();
        }
        match self.event_type {
            Rune if self.char == ' ' => "space".into(),
            Rune => self.char.into(),
            Alt => format!("alt-{}", self.char),
            CtrlAlt => format!("ctrl-alt-{}", self.char),
            CtrlBackSlash => "ctrl-\\".into(),
            CtrlRightBracket => "ctrl-]".into(),
            CtrlCaret => "ctrl-^".into(),
            CtrlSlash => "ctrl-/".into(),
            other => {
                let mut name = String::new();
                for (i, c) in other.to_string().chars().enumerate() {
                    if i > 0 && c.is_ascii_uppercase() {
                        name.push('-');
                    }
                    name.push(c.to_ascii_lowercase());
                }
                name
            }
        }
    }
}

pub const fn key(c: char) -> Event {
    Event {
        char: c,
        ..EventType::Rune.as_event()
    }
}
pub const fn alt_key(c: char) -> Event {
    Event {
        char: c,
        ..EventType::Alt.as_event()
    }
}
pub const fn ctrl_alt_key(c: char) -> Event {
    Event {
        char: c,
        ..EventType::CtrlAlt.as_event()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MouseEvent {
    pub y: i32,
    pub x: i32,
    pub s: i32,
    pub left: bool,
    pub down: bool,
    pub double: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}
impl MouseEvent {
    pub fn has_mod(self) -> bool {
        self.ctrl || self.alt || self.shift
    }
    pub fn name(self) -> String {
        let mut name = String::new();
        if self.down {
            return name;
        }
        for (flag, prefix) in [
            (self.ctrl, "ctrl-"),
            (self.alt, "alt-"),
            (self.shift, "shift-"),
            (self.double, "double-"),
            (!self.left, "right-"),
        ] {
            if flag {
                name.push_str(prefix);
            }
        }
        name.push_str("click");
        name
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub i32);
impl Color {
    pub const UNDEFINED: Self = Self(-2);
    pub const DEFAULT: Self = Self(-1);
    pub const BLACK: Self = Self(0);
    pub const RED: Self = Self(1);
    pub const GREEN: Self = Self(2);
    pub const YELLOW: Self = Self(3);
    pub const BLUE: Self = Self(4);
    pub const MAGENTA: Self = Self(5);
    pub const CYAN: Self = Self(6);
    pub const WHITE: Self = Self(7);
    pub const GREY: Self = Self(8);
    pub const BRIGHT_RED: Self = Self(9);
    pub const BRIGHT_GREEN: Self = Self(10);
    pub const BRIGHT_YELLOW: Self = Self(11);
    pub const BRIGHT_BLUE: Self = Self(12);
    pub const BRIGHT_MAGENTA: Self = Self(13);
    pub const BRIGHT_CYAN: Self = Self(14);
    pub const BRIGHT_WHITE: Self = Self(15);
    pub fn is_default(self) -> bool {
        self == Self::DEFAULT
    }
    pub fn is_24(self) -> bool {
        self.0 > 0 && self.0 & (1 << 24) != 0
    }
}

pub fn hex_to_color(rrggbb: &str) -> Color {
    let component = |i| i32::from_str_radix(&rrggbb[i..i + 2], 16).unwrap_or(0);
    Color((1 << 24) + (component(1) << 16) + (component(3) << 8) + component(5))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColorAttr {
    pub color: Color,
    pub attr: Attr,
}
impl Default for ColorAttr {
    fn default() -> Self {
        Self::new()
    }
}
impl ColorAttr {
    pub const fn new() -> Self {
        Self::plain(Color::UNDEFINED)
    }
    pub const fn plain(color: Color) -> Self {
        Self {
            color,
            attr: Attr::UNDEFINED,
        }
    }
    pub fn is_color_defined(self) -> bool {
        self.color != Color::UNDEFINED
    }
    pub fn is_attr_defined(self) -> bool {
        self.attr & !Attr::BOLD_FORCE != Attr::UNDEFINED
    }
    pub fn is_undefined(self) -> bool {
        !self.is_color_defined() && !self.is_attr_defined()
    }
    pub fn merge(self, other: Self) -> Self {
        Self {
            color: if other.is_color_defined() {
                other.color
            } else {
                self.color
            },
            attr: if other.attr != Attr::UNDEFINED {
                self.attr.merge(other.attr)
            } else {
                self.attr
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColorPair {
    fg: Color,
    bg: Color,
    ul: Color,
    attr: Attr,
}
impl Default for ColorPair {
    fn default() -> Self {
        Self::none()
    }
}
impl ColorPair {
    pub const fn new(fg: Color, bg: Color, attr: Attr) -> Self {
        Self {
            fg,
            bg,
            ul: Color::DEFAULT,
            attr,
        }
    }
    pub const fn none() -> Self {
        Self::new(Color::DEFAULT, Color::DEFAULT, Attr::UNDEFINED)
    }
    pub const fn fg(self) -> Color {
        self.fg
    }
    pub const fn bg(self) -> Color {
        self.bg
    }
    pub const fn ul(self) -> Color {
        self.ul
    }
    pub const fn attr(self) -> Attr {
        self.attr
    }
    pub const fn with_ul(self, ul: Color) -> Self {
        Self { ul, ..self }
    }
    pub fn is_full_bg_marker(self) -> bool {
        self.attr.intersects(Attr::FULL_BG)
    }
    pub fn should_strip_colors(self) -> bool {
        self.attr.intersects(Attr::STRIP)
    }
    pub fn has_bg(self) -> bool {
        !(if self.attr.intersects(Attr::REVERSE) {
            self.fg
        } else {
            self.bg
        })
        .is_default()
    }
    pub fn with_attr(self, attr: Attr) -> Self {
        self.with_new_attr(self.attr.merge(attr))
    }
    pub const fn with_new_attr(self, attr: Attr) -> Self {
        Self { attr, ..self }
    }
    pub fn with_fg(self, fg: ColorAttr) -> Self {
        self.merge(Self {
            fg: fg.color,
            bg: Color::UNDEFINED,
            ul: Color::UNDEFINED,
            attr: fg.attr,
        })
    }
    pub fn with_bg(self, bg: ColorAttr) -> Self {
        self.merge(Self {
            fg: Color::UNDEFINED,
            bg: bg.color,
            ul: Color::UNDEFINED,
            attr: bg.attr,
        })
    }
    pub fn merge_attr(self, other: Self) -> Self {
        self.with_attr(other.attr)
    }
    pub fn merge(self, other: Self) -> Self {
        self.merge_except(other, Color::UNDEFINED)
    }
    pub fn merge_non_default(self, other: Self) -> Self {
        self.merge_except(other, Color::DEFAULT)
    }
    fn merge_except(self, other: Self, except: Color) -> Self {
        let pick = |old, new| if new == except { old } else { new };
        Self {
            fg: pick(self.fg, other.fg),
            bg: pick(self.bg, other.bg),
            ul: pick(self.ul, other.ul),
            attr: self.attr.merge(other.attr),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillReturn {
    Continue,
    NextLine,
    Suspend,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermSize {
    pub lines: i32,
    pub columns: i32,
    pub px_width: i32,
    pub px_height: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowType {
    Base,
    List,
    Preview,
    Input,
    Header,
    Footer,
    Preview2,
}
/// Which outer edge the inline section claims when painting its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionEdge {
    None,
    Top,
    Bottom,
}

pub type HeightFn = Box<dyn Fn(i32) -> i32 + Send>;

/// The input half is exclusively owned by the event reader between terminal queries.
pub trait Input: Send {
    type Cancel: Clone + Send + Sync;
    fn get_char(&mut self, cancellable: bool) -> Event;
    fn cancel_handle(&self) -> Self::Cancel;
}

/// Output and screen state. Operations that query the tty require its input half.
pub trait Renderer: Send + Sized {
    type Input: Input;
    type Window: Window<Renderer = Self>;
    fn default_theme(&self) -> &'static ColorTheme;
    fn init(&mut self, input: &mut Self::Input) -> io::Result<()>;
    fn resize(&mut self, fit: HeightFn);
    fn zoom(&mut self, zoom: bool, input: &mut Self::Input);
    fn pause(&mut self, clear: bool);
    fn resume(&mut self, clear: bool, sigcont: bool, input: &mut Self::Input);
    fn clear(&mut self);
    fn refresh_windows(&mut self, windows: &[Self::Window]);
    fn refresh(&mut self);
    fn close(&mut self);
    fn pass_through(&mut self, text: &[u8]);
    fn need_scrollbar_redraw(&self) -> bool;
    fn should_emit_resize_event(&self) -> bool;
    fn bell(&mut self);
    fn hide_cursor(&mut self);
    fn show_cursor(&mut self);
    fn top(&self) -> i32;
    fn max_x(&self) -> i32;
    fn max_y(&self) -> i32;
    fn size(&self) -> TermSize;
    fn new_window(
        &mut self,
        top: i32,
        left: i32,
        width: i32,
        height: i32,
        window_type: WindowType,
        border_style: BorderStyle,
        erase: bool,
    ) -> Self::Window;
}

/// A window owns its layout and fill cursor, not a reference to the renderer.
pub trait Window {
    type Renderer: Renderer;
    fn top(&self) -> i32;
    fn left(&self) -> i32;
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    fn x(&self) -> i32;
    fn y(&self) -> i32;
    fn enclose_x(&self, x: i32) -> bool;
    fn enclose_y(&self, y: i32) -> bool;
    fn enclose(&self, y: i32, x: i32) -> bool {
        self.enclose_y(y) && self.enclose_x(x)
    }
    fn draw_border(&mut self, renderer: &mut Self::Renderer);
    fn draw_h_border(&mut self, renderer: &mut Self::Renderer);
    fn draw_h_separator(
        &mut self,
        renderer: &mut Self::Renderer,
        row: i32,
        window_type: WindowType,
        use_bottom: bool,
    );
    fn paint_section_frame(
        &mut self,
        renderer: &mut Self::Renderer,
        top_content: i32,
        bottom_content: i32,
        window_type: WindowType,
        edge: SectionEdge,
    );
    fn refresh(&mut self, renderer: &mut Self::Renderer);
    fn finish_fill(&mut self, renderer: &mut Self::Renderer);
    fn move_to(&mut self, renderer: &mut Self::Renderer, y: i32, x: i32);
    fn move_and_clear(&mut self, renderer: &mut Self::Renderer, y: i32, x: i32);
    fn print(&mut self, renderer: &mut Self::Renderer, text: &[u8]);
    fn cprint(&mut self, renderer: &mut Self::Renderer, color: ColorPair, text: &[u8]);
    fn fill(&mut self, renderer: &mut Self::Renderer, text: &[u8]) -> FillReturn;
    fn cfill(
        &mut self,
        renderer: &mut Self::Renderer,
        fg: Color,
        bg: Color,
        ul: Color,
        attr: Attr,
        text: &[u8],
    ) -> FillReturn;
    fn link_begin(&mut self, renderer: &mut Self::Renderer, uri: &str, params: &str);
    fn link_end(&mut self, renderer: &mut Self::Renderer);
    fn erase(&mut self, renderer: &mut Self::Renderer);
    fn erase_maybe(&mut self, renderer: &mut Self::Renderer) -> bool;
    fn set_wrap_sign(&mut self, sign: String, width: i32);
}

/// User input and synthetic terminal events, in Go discriminant order.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventType {
    Rune,

    CtrlA,
    CtrlB,
    CtrlC,
    CtrlD,
    CtrlE,
    CtrlF,
    CtrlG,
    CtrlH,
    Tab,
    CtrlJ,
    CtrlK,
    CtrlL,
    Enter,
    CtrlN,
    CtrlO,
    CtrlP,
    CtrlQ,
    CtrlR,
    CtrlS,
    CtrlT,
    CtrlU,
    CtrlV,
    CtrlW,
    CtrlX,
    CtrlY,
    CtrlZ,
    Esc,
    CtrlSpace,
    // https://apple.stackexchange.com/questions/24261/how-do-i-send-c-that-is-control-slash-to-the-terminal
    CtrlBackSlash,
    CtrlRightBracket,
    CtrlCaret,
    CtrlSlash,
    ShiftTab,
    Backspace,
    Delete,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Insert,
    ShiftUp,
    ShiftDown,
    ShiftLeft,
    ShiftRight,
    ShiftDelete,
    ShiftHome,
    ShiftEnd,
    ShiftPageUp,
    ShiftPageDown,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    AltBackspace,
    AltUp,
    AltDown,
    AltLeft,
    AltRight,
    AltDelete,
    AltHome,
    AltEnd,
    AltPageUp,
    AltPageDown,
    AltShiftUp,
    AltShiftDown,
    AltShiftLeft,
    AltShiftRight,
    AltShiftDelete,
    AltShiftHome,
    AltShiftEnd,
    AltShiftPageUp,
    AltShiftPageDown,
    CtrlUp,
    CtrlDown,
    CtrlLeft,
    CtrlRight,
    CtrlHome,
    CtrlEnd,
    CtrlBackspace,
    CtrlDelete,
    CtrlPageUp,
    CtrlPageDown,
    Alt,
    CtrlAlt,
    CtrlAltUp,
    CtrlAltDown,
    CtrlAltLeft,
    CtrlAltRight,
    CtrlAltHome,
    CtrlAltEnd,
    CtrlAltBackspace,
    CtrlAltDelete,
    CtrlAltPageUp,
    CtrlAltPageDown,
    CtrlShiftUp,
    CtrlShiftDown,
    CtrlShiftLeft,
    CtrlShiftRight,
    CtrlShiftHome,
    CtrlShiftEnd,
    CtrlShiftDelete,
    CtrlShiftPageUp,
    CtrlShiftPageDown,
    CtrlAltShiftUp,
    CtrlAltShiftDown,
    CtrlAltShiftLeft,
    CtrlAltShiftRight,
    CtrlAltShiftHome,
    CtrlAltShiftEnd,
    CtrlAltShiftDelete,
    CtrlAltShiftPageUp,
    CtrlAltShiftPageDown,
    Mouse,
    DoubleClick,
    LeftClick,
    RightClick,
    SLeftClick,
    SRightClick,
    ScrollUp,
    ScrollDown,
    SScrollUp,
    SScrollDown,
    PreviewScrollUp,
    PreviewScrollDown,
    Preview2ScrollUp,
    Preview2ScrollDown,
    // Synthetic / non-user events. Everything from Invalid onward is
    // either internally generated or a state-change notification, not
    // direct user input. Use `>= Invalid` to gate activity tracking.
    // BracketedPasteBegin/End sit here too: they enclose user input
    // (which arrives as Rune events) and should not appear in FZF_KEY.
    Invalid,
    Fatal,
    BracketedPasteBegin,
    BracketedPasteEnd,
    Resize,
    Change,
    BackwardEOF,
    Start,
    Load,
    Focus,
    One,
    Zero,
    Result,
    Jump,
    JumpCancel,
    ClickHeader,
    ClickFooter,
    Multi,
    Every,
    ResultFinal,
}
impl EventType {
    pub const fn as_event(self) -> Event {
        Event {
            event_type: self,
            char: '\0',
            mouse_event: None,
        }
    }
    pub const fn int(self) -> i32 {
        self as i32
    }
    pub const fn byte(self) -> u8 {
        self as u8
    }
}
impl fmt::Display for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorTheme {
    pub colored: bool,
    pub input: ColorAttr,
    pub ghost: ColorAttr,
    pub disabled: ColorAttr,
    pub fg: ColorAttr,
    pub bg: ColorAttr,
    pub list_fg: ColorAttr,
    pub list_bg: ColorAttr,
    pub alt_bg: ColorAttr,
    pub nth: ColorAttr,
    pub nomatch: ColorAttr,
    pub selected_fg: ColorAttr,
    pub selected_bg: ColorAttr,
    pub selected_match: ColorAttr,
    pub selected_match_bg: ColorAttr,
    pub preview_fg: ColorAttr,
    pub preview_bg: ColorAttr,
    pub dark_bg: ColorAttr,
    pub gutter: ColorAttr,
    pub alt_gutter: ColorAttr,
    pub prompt: ColorAttr,
    pub input_bg: ColorAttr,
    pub input_border: ColorAttr,
    pub input_label: ColorAttr,
    pub r#match: ColorAttr,
    pub match_bg: ColorAttr,
    pub current: ColorAttr,
    pub current_match: ColorAttr,
    pub current_match_bg: ColorAttr,
    pub spinner: ColorAttr,
    pub info: ColorAttr,
    pub pointer: ColorAttr,
    pub marker: ColorAttr,
    pub header: ColorAttr,
    pub header_bg: ColorAttr,
    pub header_border: ColorAttr,
    pub header_label: ColorAttr,
    pub footer: ColorAttr,
    pub footer_bg: ColorAttr,
    pub footer_border: ColorAttr,
    pub footer_label: ColorAttr,
    pub separator: ColorAttr,
    pub scrollbar: ColorAttr,
    pub border: ColorAttr,
    pub preview_border: ColorAttr,
    pub preview_label: ColorAttr,
    pub preview_scrollbar: ColorAttr,
    pub border_label: ColorAttr,
    pub list_label: ColorAttr,
    pub list_border: ColorAttr,
    pub gap_line: ColorAttr,
    pub nth_current_attr: Attr,
    pub nth_selected_attr: Attr,
    pub preview2_fg: ColorAttr,
    pub preview2_bg: ColorAttr,
    pub preview2_border: ColorAttr,
    pub preview2_label: ColorAttr,
    pub preview2_scrollbar: ColorAttr,
}
impl Default for ColorTheme {
    fn default() -> Self {
        EMPTY_THEME
    }
}
pub const EMPTY_THEME: ColorTheme = ColorTheme {
    colored: true,
    input: ColorAttr::new(),
    ghost: ColorAttr::new(),
    disabled: ColorAttr::new(),
    fg: ColorAttr::new(),
    bg: ColorAttr::new(),
    list_fg: ColorAttr::new(),
    list_bg: ColorAttr::new(),
    alt_bg: ColorAttr::new(),
    nth: ColorAttr::new(),
    nomatch: ColorAttr::new(),
    selected_fg: ColorAttr::new(),
    selected_bg: ColorAttr::new(),
    selected_match: ColorAttr::new(),
    selected_match_bg: ColorAttr::new(),
    preview_fg: ColorAttr::new(),
    preview_bg: ColorAttr::new(),
    dark_bg: ColorAttr::new(),
    gutter: ColorAttr::new(),
    alt_gutter: ColorAttr::new(),
    prompt: ColorAttr::new(),
    input_bg: ColorAttr::new(),
    input_border: ColorAttr::new(),
    input_label: ColorAttr::new(),
    r#match: ColorAttr::new(),
    match_bg: ColorAttr::new(),
    current: ColorAttr::new(),
    current_match: ColorAttr::new(),
    current_match_bg: ColorAttr::new(),
    spinner: ColorAttr::new(),
    info: ColorAttr::new(),
    pointer: ColorAttr::new(),
    marker: ColorAttr::new(),
    header: ColorAttr::new(),
    header_bg: ColorAttr::new(),
    header_border: ColorAttr::new(),
    header_label: ColorAttr::new(),
    footer: ColorAttr::new(),
    footer_bg: ColorAttr::new(),
    footer_border: ColorAttr::new(),
    footer_label: ColorAttr::new(),
    separator: ColorAttr::new(),
    scrollbar: ColorAttr::new(),
    border: ColorAttr::new(),
    preview_border: ColorAttr::new(),
    preview_label: ColorAttr::new(),
    preview_scrollbar: ColorAttr::new(),
    border_label: ColorAttr::new(),
    list_label: ColorAttr::new(),
    list_border: ColorAttr::new(),
    gap_line: ColorAttr::new(),
    nth_current_attr: Attr::UNDEFINED,
    nth_selected_attr: Attr::UNDEFINED,
    preview2_fg: ColorAttr::new(),
    preview2_bg: ColorAttr::new(),
    preview2_border: ColorAttr::new(),
    preview2_label: ColorAttr::new(),
    preview2_scrollbar: ColorAttr::new(),
};
pub const NO_COLOR_THEME: ColorTheme = ColorTheme {
    colored: false,
    input: ColorAttr::plain(Color::DEFAULT),
    fg: ColorAttr::plain(Color::DEFAULT),
    bg: ColorAttr::plain(Color::DEFAULT),
    dark_bg: ColorAttr::plain(Color::DEFAULT),
    prompt: ColorAttr::plain(Color::DEFAULT),
    r#match: ColorAttr::plain(Color::DEFAULT),
    spinner: ColorAttr::plain(Color::DEFAULT),
    info: ColorAttr::plain(Color::DEFAULT),
    pointer: ColorAttr::plain(Color::DEFAULT),
    marker: ColorAttr::plain(Color::DEFAULT),
    header: ColorAttr::plain(Color::DEFAULT),
    footer: ColorAttr::plain(Color::DEFAULT),
    border_label: ColorAttr::plain(Color::DEFAULT),
    ..EMPTY_THEME
};
pub const DEFAULT16: ColorTheme = ColorTheme {
    colored: true,
    input: ColorAttr::plain(Color::DEFAULT),
    fg: ColorAttr::plain(Color::DEFAULT),
    bg: ColorAttr::plain(Color::DEFAULT),
    dark_bg: ColorAttr::plain(Color::GREY),
    prompt: ColorAttr::plain(Color::BLUE),
    r#match: ColorAttr::plain(Color::GREEN),
    current: ColorAttr::plain(Color::BRIGHT_WHITE),
    current_match: ColorAttr::plain(Color::BRIGHT_GREEN),
    spinner: ColorAttr::plain(Color::GREEN),
    info: ColorAttr::plain(Color::YELLOW),
    pointer: ColorAttr::plain(Color::RED),
    marker: ColorAttr::plain(Color::MAGENTA),
    header: ColorAttr::plain(Color::CYAN),
    footer: ColorAttr::plain(Color::CYAN),
    border_label: ColorAttr::plain(Color::DEFAULT),
    ..EMPTY_THEME
};
pub const DARK256: ColorTheme = ColorTheme {
    colored: true,
    input: ColorAttr::plain(Color::DEFAULT),
    fg: ColorAttr::plain(Color::DEFAULT),
    bg: ColorAttr::plain(Color::DEFAULT),
    dark_bg: ColorAttr::plain(Color(236)),
    prompt: ColorAttr::plain(Color(110)),
    r#match: ColorAttr::plain(Color(108)),
    current: ColorAttr::plain(Color(254)),
    current_match: ColorAttr::plain(Color(151)),
    spinner: ColorAttr::plain(Color(148)),
    info: ColorAttr::plain(Color(144)),
    pointer: ColorAttr::plain(Color(161)),
    marker: ColorAttr::plain(Color(168)),
    header: ColorAttr::plain(Color(109)),
    footer: ColorAttr::plain(Color(109)),
    border: ColorAttr::plain(Color(59)),
    border_label: ColorAttr::plain(Color(145)),
    ..EMPTY_THEME
};
pub const LIGHT256: ColorTheme = ColorTheme {
    colored: true,
    input: ColorAttr::plain(Color::DEFAULT),
    fg: ColorAttr::plain(Color::DEFAULT),
    bg: ColorAttr::plain(Color::DEFAULT),
    dark_bg: ColorAttr::plain(Color(251)),
    prompt: ColorAttr::plain(Color(25)),
    r#match: ColorAttr::plain(Color(66)),
    current: ColorAttr::plain(Color(237)),
    current_match: ColorAttr::plain(Color(23)),
    spinner: ColorAttr::plain(Color(65)),
    info: ColorAttr::plain(Color(101)),
    pointer: ColorAttr::plain(Color(161)),
    marker: ColorAttr::plain(Color(168)),
    header: ColorAttr::plain(Color(31)),
    footer: ColorAttr::plain(Color(31)),
    border: ColorAttr::plain(Color(145)),
    border_label: ColorAttr::plain(Color(59)),
    ..EMPTY_THEME
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BorderShape {
    #[default]
    Undefined,
    Line,
    None,
    Phantom,
    Rounded,
    Sharp,
    Bold,
    Block,
    ThinBlock,
    Double,
    Horizontal,
    Vertical,
    Top,
    Bottom,
    Left,
    Right,
    Inline,
    Dashed,
    JoinLeft,
    JoinRight,
    JoinTop,
    JoinBottom,
}
impl BorderShape {
    pub fn has_left(self) -> bool {
        !matches!(
            self,
            Self::None
                | Self::Phantom
                | Self::Line
                | Self::Inline
                | Self::Right
                | Self::Top
                | Self::Bottom
                | Self::Horizontal
                | Self::JoinRight
        )
    }
    pub fn has_right(self) -> bool {
        !matches!(
            self,
            Self::None
                | Self::Phantom
                | Self::Line
                | Self::Inline
                | Self::Left
                | Self::Top
                | Self::Bottom
                | Self::Horizontal
                | Self::JoinLeft
                | Self::JoinTop
                | Self::JoinBottom
        )
    }
    pub fn has_top(self) -> bool {
        !matches!(
            self,
            Self::None
                | Self::Phantom
                | Self::Line
                | Self::Inline
                | Self::Left
                | Self::Right
                | Self::Bottom
                | Self::Vertical
                | Self::JoinBottom
        )
    }
    pub fn has_bottom(self) -> bool {
        !matches!(
            self,
            Self::None
                | Self::Phantom
                | Self::Line
                | Self::Inline
                | Self::Left
                | Self::Right
                | Self::Top
                | Self::Vertical
                | Self::JoinLeft
                | Self::JoinRight
                | Self::JoinTop
        )
    }
    pub fn visible(self) -> bool {
        self != Self::None
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorderStyle {
    pub shape: BorderShape,
    pub top: char,
    pub bottom: char,
    pub left: char,
    pub right: char,
    pub top_left: char,
    pub top_right: char,
    pub bottom_left: char,
    pub bottom_right: char,
    pub left_mid: char,
    pub right_mid: char,
}
pub fn make_border_style(shape: BorderShape, unicode: bool) -> BorderStyle {
    use BorderShape::*;
    let (shape, glyphs) = match shape {
        None | Phantom => (None, "          "),
        _ if !unicode => (shape, "--||++++++"),
        Sharp => (shape, "──││┌┐└┘├┤"),
        Bold => (shape, "━━┃┃┏┓┗┛┣┫"),
        Block => (shape, "▀▄▌▐▛▜▙▟▌▐"),
        ThinBlock => (shape, "▔▁▏▕🭽🭾🭼🭿▏▕"),
        Double => (shape, "══║║╔╗╚╝╠╣"),
        Dashed => (shape, "╶╶┆┆╭╮╰╯├┤"),
        _ => (shape, "──││╭╮╰╯├┤"),
    };
    let mut glyphs = glyphs.chars();
    let mut style = BorderStyle {
        shape,
        top: glyphs.next().unwrap(),
        bottom: glyphs.next().unwrap(),
        left: glyphs.next().unwrap(),
        right: glyphs.next().unwrap(),
        top_left: glyphs.next().unwrap(),
        top_right: glyphs.next().unwrap(),
        bottom_left: glyphs.next().unwrap(),
        bottom_right: glyphs.next().unwrap(),
        left_mid: glyphs.next().unwrap(),
        right_mid: glyphs.next().unwrap(),
    };
    if unicode {
        match shape {
            JoinLeft => style.top_left = '├',
            JoinRight => style.top_right = '┤',
            JoinTop => style.top_left = '┬',
            JoinBottom => style.bottom_left = '┴',
            _ => {}
        }
    }
    style
}
