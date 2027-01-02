use std::collections::HashMap;

mod helpers;
#[cfg(test)]
mod tests;
pub use helpers::{
    calculate_size, evaluate_height, key_match, make_spinner, may_trigger_preview, next_value,
    parse_spinner, trim_query,
};
use sif_tui::tui::{Event, EventType, alt_key};
use std::borrow::Cow;

/// A terminal input event or a timer interval in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BindingEvent {
    Key(Event),
    Every(u32),
}

impl From<Event> for BindingEvent {
    fn from(event: Event) -> Self {
        Self::Key(event)
    }
}

impl From<EventType> for BindingEvent {
    fn from(event: EventType) -> Self {
        event.as_event().into()
    }
}

impl BindingEvent {
    pub fn printable(self) -> bool {
        matches!(self, Self::Key(event) if event.printable())
    }
}

pub type Keymap = HashMap<BindingEvent, Vec<Action>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Action {
    pub t: ActionType,
    pub a: String,
    pub preview2: bool,
}

impl Action {
    pub const fn new(t: ActionType) -> Self {
        Self {
            t,
            a: String::new(),
            preview2: false,
        }
    }

    pub fn name(&self) -> Cow<'static, str> {
        let name = self.t.name();
        if self.preview2 {
            Cow::Owned(name.replacen("preview", "preview2", 1))
        } else {
            Cow::Borrowed(name)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionType {
    Ignore,
    Start,
    Click,
    Invalid,
    BracketedPasteBegin,
    BracketedPasteEnd,
    Char,
    Mouse,
    BeginningOfLine,
    Abort,
    Accept,
    AcceptNonEmpty,
    AcceptOrPrintQuery,
    BackwardChar,
    BackwardDeleteChar,
    BackwardDeleteCharEof,
    BackwardWord,
    BackwardSubWord,
    Cancel,
    ChangeBorderLabel,
    ChangeGhost,
    ChangeHeader,
    ChangeHeaderLines,
    ChangeFooter,
    ChangeHeaderLabel,
    ChangeFooterLabel,
    ChangeInfoCommand,
    ChangeInputLabel,
    ChangeListLabel,
    ChangeMulti,
    ChangeNth,
    ChangeWithNth,
    ChangePointer,
    ChangePreview,
    ChangePreviewLabel,
    ChangePreviewWindow,
    ChangePrompt,
    ChangeQuery,
    ClearScreen,
    ClearQuery,
    ClearSelection,
    Close,
    DeleteChar,
    DeleteCharEof,
    EndOfLine,
    ForwardChar,
    ForwardWord,
    ForwardSubWord,
    KillLine,
    KillWord,
    KillSubWord,
    UnixLineDiscard,
    UnixWordRubout,
    Yank,
    BackwardKillWord,
    BackwardKillSubWord,
    SelectAll,
    DeselectAll,
    Toggle,
    ToggleSearch,
    ToggleAll,
    ToggleDown,
    ToggleUp,
    ToggleIn,
    ToggleOut,
    ToggleTrack,
    ToggleTrackCurrent,
    ToggleHeader,
    ToggleWrap,
    ToggleWrapWord,
    ToggleZoom,
    ToggleMultiLine,
    ToggleHscroll,
    ToggleRaw,
    EnableRaw,
    DisableRaw,
    TrackCurrent,
    ToggleInput,
    HideInput,
    ShowInput,
    UntrackCurrent,
    Down,
    DownMatch,
    Up,
    UpMatch,
    PageUp,
    PageDown,
    Position,
    HalfPageUp,
    HalfPageDown,
    OffsetUp,
    OffsetDown,
    OffsetMiddle,
    Jump,
    JumpAccept,
    PrintQuery,
    RefreshPreview,
    ReplaceQuery,
    ToggleSort,
    ShowPreview,
    HidePreview,
    TogglePreview,
    TogglePreviewWrap,
    TogglePreviewWrapWord,
    Transform,
    TransformBorderLabel,
    TransformGhost,
    TransformHeader,
    TransformHeaderLines,
    TransformFooter,
    TransformHeaderLabel,
    TransformFooterLabel,
    TransformInfoCommand,
    TransformInputLabel,
    TransformListLabel,
    TransformNth,
    TransformWithNth,
    TransformPointer,
    TransformPreviewLabel,
    TransformPrompt,
    TransformQuery,
    TransformSearch,
    Trigger,
    BgTransform,
    BgTransformBorderLabel,
    BgTransformGhost,
    BgTransformHeader,
    BgTransformHeaderLines,
    BgTransformFooter,
    BgTransformHeaderLabel,
    BgTransformFooterLabel,
    BgTransformInfoCommand,
    BgTransformInputLabel,
    BgTransformListLabel,
    BgTransformNth,
    BgTransformWithNth,
    BgTransformPointer,
    BgTransformPreviewLabel,
    BgTransformPrompt,
    BgTransformQuery,
    BgTransformSearch,
    BgCancel,
    Search,
    Preview,
    PreviewTop,
    PreviewBottom,
    PreviewUp,
    PreviewDown,
    PreviewPageUp,
    PreviewPageDown,
    PreviewHalfPageUp,
    PreviewHalfPageDown,
    PrevHistory,
    PrevSelected,
    Print,
    Put,
    NextHistory,
    NextSelected,
    Execute,
    ExecuteSilent,
    ExecuteMulti,
    SigStop,
    Best,
    First,
    Last,
    Reload,
    ReloadSync,
    DisableSearch,
    EnableSearch,
    Select,
    Deselect,
    Unbind,
    Rebind,
    ToggleBind,
    Become,
    ShowHeader,
    HideHeader,
    Bell,
    Exclude,
    ExcludeMulti,
    RestoreExcluded,
    Async,
    Wait,
}

impl ActionType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::Start => "start",
            Self::Click => "click",
            Self::Invalid => "invalid",
            Self::BracketedPasteBegin => "bracketed-paste-begin",
            Self::BracketedPasteEnd => "bracketed-paste-end",
            Self::Char => "char",
            Self::Mouse => "mouse",
            Self::BeginningOfLine => "beginning-of-line",
            Self::Abort => "abort",
            Self::Accept => "accept",
            Self::AcceptNonEmpty => "accept-non-empty",
            Self::AcceptOrPrintQuery => "accept-or-print-query",
            Self::BackwardChar => "backward-char",
            Self::BackwardDeleteChar => "backward-delete-char",
            Self::BackwardDeleteCharEof => "backward-delete-char-eof",
            Self::BackwardWord => "backward-word",
            Self::BackwardSubWord => "backward-sub-word",
            Self::Cancel => "cancel",
            Self::ChangeBorderLabel => "change-border-label",
            Self::ChangeGhost => "change-ghost",
            Self::ChangeHeader => "change-header",
            Self::ChangeHeaderLines => "change-header-lines",
            Self::ChangeFooter => "change-footer",
            Self::ChangeHeaderLabel => "change-header-label",
            Self::ChangeFooterLabel => "change-footer-label",
            Self::ChangeInfoCommand => "change-info-command",
            Self::ChangeInputLabel => "change-input-label",
            Self::ChangeListLabel => "change-list-label",
            Self::ChangeMulti => "change-multi",
            Self::ChangeNth => "change-nth",
            Self::ChangeWithNth => "change-with-nth",
            Self::ChangePointer => "change-pointer",
            Self::ChangePreview => "change-preview",
            Self::ChangePreviewLabel => "change-preview-label",
            Self::ChangePreviewWindow => "change-preview-window",
            Self::ChangePrompt => "change-prompt",
            Self::ChangeQuery => "change-query",
            Self::ClearScreen => "clear-screen",
            Self::ClearQuery => "clear-query",
            Self::ClearSelection => "clear-selection",
            Self::Close => "close",
            Self::DeleteChar => "delete-char",
            Self::DeleteCharEof => "delete-char-eof",
            Self::EndOfLine => "end-of-line",
            Self::ForwardChar => "forward-char",
            Self::ForwardWord => "forward-word",
            Self::ForwardSubWord => "forward-sub-word",
            Self::KillLine => "kill-line",
            Self::KillWord => "kill-word",
            Self::KillSubWord => "kill-sub-word",
            Self::UnixLineDiscard => "unix-line-discard",
            Self::UnixWordRubout => "unix-word-rubout",
            Self::Yank => "yank",
            Self::BackwardKillWord => "backward-kill-word",
            Self::BackwardKillSubWord => "backward-kill-sub-word",
            Self::SelectAll => "select-all",
            Self::DeselectAll => "deselect-all",
            Self::Toggle => "toggle",
            Self::ToggleSearch => "toggle-search",
            Self::ToggleAll => "toggle-all",
            Self::ToggleDown => "toggle-down",
            Self::ToggleUp => "toggle-up",
            Self::ToggleIn => "toggle-in",
            Self::ToggleOut => "toggle-out",
            Self::ToggleTrack => "toggle-track",
            Self::ToggleTrackCurrent => "toggle-track-current",
            Self::ToggleHeader => "toggle-header",
            Self::ToggleWrap => "toggle-wrap",
            Self::ToggleWrapWord => "toggle-wrap-word",
            Self::ToggleZoom => "toggle-zoom",
            Self::ToggleMultiLine => "toggle-multi-line",
            Self::ToggleHscroll => "toggle-hscroll",
            Self::ToggleRaw => "toggle-raw",
            Self::EnableRaw => "enable-raw",
            Self::DisableRaw => "disable-raw",
            Self::TrackCurrent => "track-current",
            Self::ToggleInput => "toggle-input",
            Self::HideInput => "hide-input",
            Self::ShowInput => "show-input",
            Self::UntrackCurrent => "untrack-current",
            Self::Down => "down",
            Self::DownMatch => "down-match",
            Self::Up => "up",
            Self::UpMatch => "up-match",
            Self::PageUp => "page-up",
            Self::PageDown => "page-down",
            Self::Position => "position",
            Self::HalfPageUp => "half-page-up",
            Self::HalfPageDown => "half-page-down",
            Self::OffsetUp => "offset-up",
            Self::OffsetDown => "offset-down",
            Self::OffsetMiddle => "offset-middle",
            Self::Jump => "jump",
            Self::JumpAccept => "jump-accept",
            Self::PrintQuery => "print-query",
            Self::RefreshPreview => "refresh-preview",
            Self::ReplaceQuery => "replace-query",
            Self::ToggleSort => "toggle-sort",
            Self::ShowPreview => "show-preview",
            Self::HidePreview => "hide-preview",
            Self::TogglePreview => "toggle-preview",
            Self::TogglePreviewWrap => "toggle-preview-wrap",
            Self::TogglePreviewWrapWord => "toggle-preview-wrap-word",
            Self::Transform => "transform",
            Self::TransformBorderLabel => "transform-border-label",
            Self::TransformGhost => "transform-ghost",
            Self::TransformHeader => "transform-header",
            Self::TransformHeaderLines => "transform-header-lines",
            Self::TransformFooter => "transform-footer",
            Self::TransformHeaderLabel => "transform-header-label",
            Self::TransformFooterLabel => "transform-footer-label",
            Self::TransformInfoCommand => "transform-info-command",
            Self::TransformInputLabel => "transform-input-label",
            Self::TransformListLabel => "transform-list-label",
            Self::TransformNth => "transform-nth",
            Self::TransformWithNth => "transform-with-nth",
            Self::TransformPointer => "transform-pointer",
            Self::TransformPreviewLabel => "transform-preview-label",
            Self::TransformPrompt => "transform-prompt",
            Self::TransformQuery => "transform-query",
            Self::TransformSearch => "transform-search",
            Self::Trigger => "trigger",
            Self::BgTransform => "bg-transform",
            Self::BgTransformBorderLabel => "bg-transform-border-label",
            Self::BgTransformGhost => "bg-transform-ghost",
            Self::BgTransformHeader => "bg-transform-header",
            Self::BgTransformHeaderLines => "bg-transform-header-lines",
            Self::BgTransformFooter => "bg-transform-footer",
            Self::BgTransformHeaderLabel => "bg-transform-header-label",
            Self::BgTransformFooterLabel => "bg-transform-footer-label",
            Self::BgTransformInfoCommand => "bg-transform-info-command",
            Self::BgTransformInputLabel => "bg-transform-input-label",
            Self::BgTransformListLabel => "bg-transform-list-label",
            Self::BgTransformNth => "bg-transform-nth",
            Self::BgTransformWithNth => "bg-transform-with-nth",
            Self::BgTransformPointer => "bg-transform-pointer",
            Self::BgTransformPreviewLabel => "bg-transform-preview-label",
            Self::BgTransformPrompt => "bg-transform-prompt",
            Self::BgTransformQuery => "bg-transform-query",
            Self::BgTransformSearch => "bg-transform-search",
            Self::BgCancel => "bg-cancel",
            Self::Search => "search",
            Self::Preview => "preview",
            Self::PreviewTop => "preview-top",
            Self::PreviewBottom => "preview-bottom",
            Self::PreviewUp => "preview-up",
            Self::PreviewDown => "preview-down",
            Self::PreviewPageUp => "preview-page-up",
            Self::PreviewPageDown => "preview-page-down",
            Self::PreviewHalfPageUp => "preview-half-page-up",
            Self::PreviewHalfPageDown => "preview-half-page-down",
            Self::PrevHistory => "prev-history",
            Self::PrevSelected => "prev-selected",
            Self::Print => "print",
            Self::Put => "put",
            Self::NextHistory => "next-history",
            Self::NextSelected => "next-selected",
            Self::Execute => "execute",
            Self::ExecuteSilent => "execute-silent",
            Self::ExecuteMulti => "execute-multi",
            Self::SigStop => "sig-stop",
            Self::Best => "best",
            Self::First => "first",
            Self::Last => "last",
            Self::Reload => "reload",
            Self::ReloadSync => "reload-sync",
            Self::DisableSearch => "disable-search",
            Self::EnableSearch => "enable-search",
            Self::Select => "select",
            Self::Deselect => "deselect",
            Self::Unbind => "unbind",
            Self::Rebind => "rebind",
            Self::ToggleBind => "toggle-bind",
            Self::Become => "become",
            Self::ShowHeader => "show-header",
            Self::HideHeader => "hide-header",
            Self::Bell => "bell",
            Self::Exclude => "exclude",
            Self::ExcludeMulti => "exclude-multi",
            Self::RestoreExcluded => "restore-excluded",
            Self::Async => "async",
            Self::Wait => "wait",
        }
    }
}

pub fn process_execution(action: ActionType) -> bool {
    use ActionType::*;
    matches!(
        action,
        Transform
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
            | BgTransformSearch
            | Preview
            | ChangePreview
            | ChangeInfoCommand
            | RefreshPreview
            | Execute
            | ExecuteSilent
            | ExecuteMulti
            | Reload
            | ReloadSync
            | Become
    )
}

pub fn to_actions(types: &[ActionType]) -> Vec<Action> {
    types.iter().copied().map(Action::new).collect()
}

pub fn default_keymap() -> Keymap {
    use ActionType::*;
    let mut keymap = Keymap::new();
    for (event, action) in [
        (EventType::Invalid, Invalid),
        (EventType::BracketedPasteBegin, BracketedPasteBegin),
        (EventType::BracketedPasteEnd, BracketedPasteEnd),
        (EventType::CtrlA, BeginningOfLine),
        (EventType::CtrlB, BackwardChar),
        (EventType::CtrlC, Abort),
        (EventType::CtrlG, Abort),
        (EventType::CtrlQ, Abort),
        (EventType::Esc, Abort),
        (EventType::CtrlD, DeleteCharEof),
        (EventType::CtrlE, EndOfLine),
        (EventType::CtrlF, ForwardChar),
        (EventType::Backspace, BackwardDeleteChar),
        (EventType::CtrlBackspace, BackwardDeleteChar),
        (EventType::Tab, ToggleDown),
        (EventType::ShiftTab, ToggleUp),
        (EventType::CtrlJ, Down),
        (EventType::CtrlK, Up),
        (EventType::CtrlL, ClearScreen),
        (EventType::Enter, Accept),
        (EventType::CtrlN, DownMatch),
        (EventType::CtrlP, UpMatch),
        (EventType::AltDown, DownMatch),
        (EventType::AltUp, UpMatch),
        (EventType::CtrlU, UnixLineDiscard),
        (EventType::CtrlW, UnixWordRubout),
        (EventType::CtrlY, Yank),
        (EventType::CtrlSlash, ToggleWrapWord),
        (EventType::ShiftLeft, BackwardWord),
        (EventType::AltLeft, BackwardWord),
        (EventType::ShiftRight, ForwardWord),
        (EventType::AltRight, ForwardWord),
        (EventType::AltBackspace, BackwardKillWord),
        (EventType::Up, Up),
        (EventType::Down, Down),
        (EventType::Left, BackwardChar),
        (EventType::Right, ForwardChar),
        (EventType::Home, BeginningOfLine),
        (EventType::End, EndOfLine),
        (EventType::Delete, DeleteChar),
        (EventType::PageUp, PageUp),
        (EventType::PageDown, PageDown),
        (EventType::ShiftUp, PreviewUp),
        (EventType::ShiftDown, PreviewDown),
        (EventType::Mouse, Mouse),
        (EventType::LeftClick, Click),
        (EventType::RightClick, Toggle),
        (EventType::SLeftClick, Toggle),
        (EventType::SRightClick, Toggle),
        (EventType::ScrollUp, Up),
        (EventType::ScrollDown, Down),
        (EventType::PreviewScrollUp, PreviewUp),
        (EventType::PreviewScrollDown, PreviewDown),
    ] {
        keymap.insert(event.into(), to_actions(&[action]));
    }
    #[cfg(not(windows))]
    keymap.insert(EventType::CtrlZ.into(), to_actions(&[SigStop]));
    for (key, action) in [
        ('/', ToggleWrapWord),
        ('z', ToggleZoom),
        ('b', BackwardWord),
        ('f', ForwardWord),
        ('d', KillWord),
    ] {
        keymap.insert(alt_key(key).into(), to_actions(&[action]));
    }
    keymap.insert(EventType::SScrollUp.into(), to_actions(&[Toggle, Up]));
    keymap.insert(EventType::SScrollDown.into(), to_actions(&[Toggle, Down]));
    for (event, t) in [
        (EventType::Preview2ScrollUp, PreviewUp),
        (EventType::Preview2ScrollDown, PreviewDown),
    ] {
        keymap.insert(
            event.into(),
            vec![Action {
                preview2: true,
                ..Action::new(t)
            }],
        );
    }
    keymap
}

use crate::options::{PreviewOpts, go_lower, parse_float, parse_preview_window};
use regex::Regex;
use sif_tui::tui::{ctrl_alt_key, key};
use std::sync::LazyLock;

const ESCAPED_COLON: char = '\0';
const ESCAPED_COMMA: char = '\x01';
const ESCAPED_PLUS: char = '\x02';

pub type KeyChords = HashMap<BindingEvent, String>;

pub fn parse_key_chords(
    input: &str,
    message: &str,
) -> Result<(KeyChords, Vec<BindingEvent>), String> {
    use EventType::*;
    if input.is_empty() {
        return Err(message.into());
    }
    static ALT_COMMA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i-u)(alt-),").unwrap());
    let input = ALT_COMMA.replace_all(input, "$1\x01");
    let extra_comma =
        input == "," || input.starts_with(",,") || input.ends_with(",,") || input.contains(",,,");
    let mut chords = KeyChords::new();
    let mut list = Vec::new();
    for token in input
        .split(',')
        .chain(extra_comma.then_some(","))
        .filter(|s| !s.is_empty())
    {
        let name = token.replace(ESCAPED_COMMA, ",");
        let lower = go_lower(&name);
        let event = match lower.as_str() {
            "up" => Up.into(),
            "down" => Down.into(),
            "left" => Left.into(),
            "right" => Right.into(),
            "enter" | "return" => Enter.into(),
            "backspace" | "bspace" | "bs" => Backspace.into(),
            "ctrl-space" => CtrlSpace.into(),
            "ctrl-^" | "ctrl-6" => CtrlCaret.into(),
            "ctrl-/" | "ctrl-_" => CtrlSlash.into(),
            "ctrl-\\" => CtrlBackSlash.into(),
            "ctrl-]" => CtrlRightBracket.into(),
            "change" => Change.into(),
            "backward-eof" => BackwardEOF.into(),
            "start" => Start.into(),
            "load" => Load.into(),
            "focus" => Focus.into(),
            "result" => Result.into(),
            "result-final" => ResultFinal.into(),
            "resize" => Resize.into(),
            "one" => One.into(),
            "zero" => Zero.into(),
            "jump" => Jump.into(),
            "jump-cancel" => JumpCancel.into(),
            "click-header" => ClickHeader.into(),
            "click-footer" => ClickFooter.into(),
            "multi" => Multi.into(),
            "alt-bs" | "alt-bspace" | "alt-backspace" => AltBackspace.into(),
            "ctrl-bs" | "ctrl-bspace" | "ctrl-backspace" => CtrlBackspace.into(),
            "ctrl-alt-bs" | "ctrl-alt-bspace" | "ctrl-alt-backspace" => CtrlAltBackspace.into(),
            "alt-up" => AltUp.into(),
            "alt-down" => AltDown.into(),
            "alt-left" => AltLeft.into(),
            "alt-right" => AltRight.into(),
            "alt-home" => AltHome.into(),
            "alt-end" => AltEnd.into(),
            "alt-delete" => AltDelete.into(),
            "alt-page-up" => AltPageUp.into(),
            "alt-page-down" => AltPageDown.into(),
            "tab" => Tab.into(),
            "btab" | "shift-tab" => ShiftTab.into(),
            "esc" => Esc.into(),
            "delete" | "del" => Delete.into(),
            "home" => Home.into(),
            "end" => End.into(),
            "insert" => Insert.into(),
            "pgup" | "page-up" => PageUp.into(),
            "pgdn" | "page-down" => PageDown.into(),
            "alt-shift-up" | "shift-alt-up" => AltShiftUp.into(),
            "alt-shift-down" | "shift-alt-down" => AltShiftDown.into(),
            "alt-shift-left" | "shift-alt-left" => AltShiftLeft.into(),
            "alt-shift-right" | "shift-alt-right" => AltShiftRight.into(),
            "alt-shift-home" | "shift-alt-home" => AltShiftHome.into(),
            "alt-shift-end" | "shift-alt-end" => AltShiftEnd.into(),
            "alt-shift-delete" | "shift-alt-delete" => AltShiftDelete.into(),
            "alt-shift-page-up" | "shift-alt-page-up" => AltShiftPageUp.into(),
            "alt-shift-page-down" | "shift-alt-page-down" => AltShiftPageDown.into(),
            "ctrl-up" => CtrlUp.into(),
            "ctrl-down" => CtrlDown.into(),
            "ctrl-right" => CtrlRight.into(),
            "ctrl-left" => CtrlLeft.into(),
            "ctrl-home" => CtrlHome.into(),
            "ctrl-end" => CtrlEnd.into(),
            "ctrl-delete" => CtrlDelete.into(),
            "ctrl-page-up" => CtrlPageUp.into(),
            "ctrl-page-down" => CtrlPageDown.into(),
            "ctrl-alt-up" | "alt-ctrl-up" => CtrlAltUp.into(),
            "ctrl-alt-down" | "alt-ctrl-down" => CtrlAltDown.into(),
            "ctrl-alt-right" | "alt-ctrl-right" => CtrlAltRight.into(),
            "ctrl-alt-left" | "alt-ctrl-left" => CtrlAltLeft.into(),
            "ctrl-alt-home" | "alt-ctrl-home" => CtrlAltHome.into(),
            "ctrl-alt-end" | "alt-ctrl-end" => CtrlAltEnd.into(),
            "ctrl-alt-delete" | "alt-ctrl-delete" => CtrlAltDelete.into(),
            "ctrl-alt-page-up" | "alt-ctrl-page-up" => CtrlAltPageUp.into(),
            "ctrl-alt-page-down" | "alt-ctrl-page-down" => CtrlAltPageDown.into(),
            "ctrl-shift-up" | "shift-ctrl-up" => CtrlShiftUp.into(),
            "ctrl-shift-down" | "shift-ctrl-down" => CtrlShiftDown.into(),
            "ctrl-shift-right" | "shift-ctrl-right" => CtrlShiftRight.into(),
            "ctrl-shift-left" | "shift-ctrl-left" => CtrlShiftLeft.into(),
            "ctrl-shift-home" | "shift-ctrl-home" => CtrlShiftHome.into(),
            "ctrl-shift-end" | "shift-ctrl-end" => CtrlShiftEnd.into(),
            "ctrl-shift-delete" | "shift-ctrl-delete" => CtrlShiftDelete.into(),
            "ctrl-shift-page-up" | "shift-ctrl-page-up" => CtrlShiftPageUp.into(),
            "ctrl-shift-page-down" | "shift-ctrl-page-down" => CtrlShiftPageDown.into(),
            "ctrl-alt-shift-up" => CtrlAltShiftUp.into(),
            "ctrl-alt-shift-down" => CtrlAltShiftDown.into(),
            "ctrl-alt-shift-right" => CtrlAltShiftRight.into(),
            "ctrl-alt-shift-left" => CtrlAltShiftLeft.into(),
            "ctrl-alt-shift-home" => CtrlAltShiftHome.into(),
            "ctrl-alt-shift-end" => CtrlAltShiftEnd.into(),
            "ctrl-alt-shift-delete" => CtrlAltShiftDelete.into(),
            "ctrl-alt-shift-page-up" => CtrlAltShiftPageUp.into(),
            "ctrl-alt-shift-page-down" => CtrlAltShiftPageDown.into(),
            "shift-up" => ShiftUp.into(),
            "shift-down" => ShiftDown.into(),
            "shift-left" => ShiftLeft.into(),
            "shift-right" => ShiftRight.into(),
            "shift-home" => ShiftHome.into(),
            "shift-end" => ShiftEnd.into(),
            "shift-delete" => ShiftDelete.into(),
            "shift-page-up" => ShiftPageUp.into(),
            "shift-page-down" => ShiftPageDown.into(),
            "left-click" => LeftClick.into(),
            "right-click" => RightClick.into(),
            "shift-left-click" => SLeftClick.into(),
            "shift-right-click" => SRightClick.into(),
            "double-click" => DoubleClick.into(),
            "scroll-up" => ScrollUp.into(),
            "scroll-down" => ScrollDown.into(),
            "shift-scroll-up" => SScrollUp.into(),
            "shift-scroll-down" => SScrollDown.into(),
            "preview2-scroll-up" => Preview2ScrollUp.into(),
            "preview2-scroll-down" => Preview2ScrollDown.into(),
            "preview-scroll-up" => PreviewScrollUp.into(),
            "preview-scroll-down" => PreviewScrollDown.into(),
            "f10" => F10.into(),
            "f11" => F11.into(),
            "f12" => F12.into(),
            "space" => key(' ').into(),
            "alt-enter" | "alt-return" => ctrl_alt_key('m').into(),
            "alt-space" => alt_key(' ').into(),
            _ => {
                const CTRL: [EventType; 26] = [
                    CtrlA, CtrlB, CtrlC, CtrlD, CtrlE, CtrlF, CtrlG, CtrlH, Tab, CtrlJ, CtrlK,
                    CtrlL, Enter, CtrlN, CtrlO, CtrlP, CtrlQ, CtrlR, CtrlS, CtrlT, CtrlU, CtrlV,
                    CtrlW, CtrlX, CtrlY, CtrlZ,
                ];
                const FUNCTION: [EventType; 9] = [F1, F2, F3, F4, F5, F6, F7, F8, F9];
                match lower.as_bytes() {
                    [
                        b'c',
                        b't',
                        b'r',
                        b'l',
                        b'-',
                        b'a',
                        b'l',
                        b't',
                        b'-',
                        c @ b'a'..=b'z',
                    ] if name.len() == 10 => {
                        if *c == b'h' && !cfg!(windows) {
                            CtrlAltBackspace.into()
                        } else {
                            ctrl_alt_key(char::from(*c)).into()
                        }
                    }
                    [b'c', b't', b'r', b'l', b'-', c @ b'a'..=b'z'] if name.len() == 6 => {
                        if *c == b'h' && !cfg!(windows) {
                            CtrlBackspace.into()
                        } else {
                            CTRL[usize::from(*c - b'a')].into()
                        }
                    }
                    [b'f', d @ b'1'..=b'9'] if name.len() == 2 => {
                        FUNCTION[usize::from(*d - b'1')].into()
                    }
                    _ if lower.starts_with("every(") && lower.ends_with(')') => {
                        parse_every_event(&name[6..name.len() - 1])?
                    }
                    _ if lower.starts_with("alt-") && name.chars().count() == 5 => {
                        let c = name.chars().last().unwrap();
                        alt_key(match c {
                            ESCAPED_COLON => ':',
                            ESCAPED_COMMA => ',',
                            ESCAPED_PLUS => '+',
                            c => c,
                        })
                        .into()
                    }
                    _ if name.chars().count() == 1 => key(name.chars().next().unwrap()).into(),
                    _ => return Err(format!("unsupported key: {name}")),
                }
            }
        };
        chords.insert(event, name);
        list.push(event);
    }
    Ok((chords, list))
}

pub fn parse_every_event(arg: &str) -> Result<BindingEvent, String> {
    let secs = parse_float(arg.trim())
        .ok()
        .filter(|&n| n.is_finite() && n > 0.0)
        .ok_or("every() requires a positive number of seconds")?;
    let ms = (secs.max(0.01) * 1000.0).round();
    if ms > f64::from(i32::MAX) {
        return Err("every() interval is too large".into());
    }
    Ok(BindingEvent::Every(ms as u32))
}

static ARG_ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?si)[:+](become|execute(?:-multi|-silent)?|reload(?:-sync)?|preview2?|(?:change|bg-transform|transform)-(?:query|prompt|(?:border|list|preview2?|input|header|footer)-label|header-lines|header|footer|search|with-nth|nth|pointer|ghost|info-command)|bg-transform|transform|change-(?:preview2?-window|preview2?|multi)|(?:re|un|toggle-)bind|pos|put|print|search|trigger)").unwrap()
});
static ACTION_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i-u)^[a-z2-]+").unwrap());

/// Decode like a Go conversion from string to runes: every invalid byte becomes U+FFFD.
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|_| char::REPLACEMENT_CHARACTER));
    }
    text.into()
}

pub fn mask_action_contents(mut input: &str) -> String {
    let mut masked = String::with_capacity(input.len());
    while let Some(name) = ARG_ACTION.find(input) {
        masked.push_str(&input[..name.end()]);
        input = &input[name.end()..];
        let Some(&open) = input.as_bytes().first() else {
            break;
        };
        let close = match open {
            b':' => {
                masked.extend(std::iter::repeat_n(' ', input.len()));
                input = "";
                break;
            }
            b'(' => b')',
            b'{' => b'}',
            b'[' => b']',
            b'<' => b'>',
            b'~' | b'!' | b'@' | b'#' | b'$' | b'%' | b'^' | b'&' | b'*' | b';' | b'/' | b'|' => {
                open
            }
            _ => continue,
        };
        let bytes = input.as_bytes();
        let Some(end) = (1..bytes.len())
            .find(|&i| bytes[i] == close && matches!(bytes.get(i + 1), None | Some(b'+' | b',')))
        else {
            break;
        };
        masked.extend(std::iter::repeat_n(' ', end + 1));
        input = &input[end + 1..];
    }
    masked.push_str(input);
    masked
        .replace(",,,", ",\x01,")
        .replace(",:,", ",\0,")
        .replace("::", "\0:")
        .replace(",:", "\x01:")
        .replace("+:", "\x02:")
}

fn simple_action(name: &str) -> Option<ActionType> {
    use ActionType::*;
    Some(match name {
        "ignore" => Ignore,
        "beginning-of-line" => BeginningOfLine,
        "abort" => Abort,
        "accept" => Accept,
        "accept-non-empty" => AcceptNonEmpty,
        "accept-or-print-query" => AcceptOrPrintQuery,
        "print-query" => PrintQuery,
        "refresh-preview" => RefreshPreview,
        "replace-query" => ReplaceQuery,
        "backward-char" => BackwardChar,
        "backward-delete-char" => BackwardDeleteChar,
        "backward-delete-char/eof" => BackwardDeleteCharEof,
        "backward-word" => BackwardWord,
        "backward-subword" => BackwardSubWord,
        "clear-screen" => ClearScreen,
        "delete-char" => DeleteChar,
        "delete-char/eof" => DeleteCharEof,
        "deselect" => Deselect,
        "end-of-line" => EndOfLine,
        "cancel" => Cancel,
        "clear-query" => ClearQuery,
        "clear-multi" | "clear-selection" => ClearSelection,
        "forward-char" => ForwardChar,
        "forward-word" => ForwardWord,
        "forward-subword" => ForwardSubWord,
        "jump" => Jump,
        "jump-accept" => JumpAccept,
        "kill-line" => KillLine,
        "kill-word" => KillWord,
        "kill-subword" => KillSubWord,
        "unix-line-discard" | "line-discard" => UnixLineDiscard,
        "unix-word-rubout" | "word-rubout" => UnixWordRubout,
        "yank" => Yank,
        "backward-kill-word" => BackwardKillWord,
        "backward-kill-subword" => BackwardKillSubWord,
        "toggle-in" => ToggleIn,
        "toggle-out" => ToggleOut,
        "toggle-all" => ToggleAll,
        "toggle-search" => ToggleSearch,
        "toggle-track" => ToggleTrack,
        "toggle-track-current" => ToggleTrackCurrent,
        "toggle-input" => ToggleInput,
        "hide-input" => HideInput,
        "show-input" => ShowInput,
        "toggle-header" => ToggleHeader,
        "toggle-wrap" => ToggleWrap,
        "toggle-wrap-word" => ToggleWrapWord,
        "toggle-zoom" => ToggleZoom,
        "toggle-multi-line" => ToggleMultiLine,
        "toggle-hscroll" => ToggleHscroll,
        "toggle-raw" => ToggleRaw,
        "enable-raw" => EnableRaw,
        "disable-raw" => DisableRaw,
        "show-header" => ShowHeader,
        "hide-header" => HideHeader,
        "track" | "track-current" => TrackCurrent,
        "untrack-current" => UntrackCurrent,
        "select" => Select,
        "select-all" => SelectAll,
        "deselect-all" => DeselectAll,
        "close" => Close,
        "toggle" => Toggle,
        "down" => Down,
        "down-match" => DownMatch,
        "up" => Up,
        "up-match" => UpMatch,
        "first" | "top" => First,
        "last" => Last,
        "best" => Best,
        "page-up" => PageUp,
        "page-down" => PageDown,
        "half-page-up" => HalfPageUp,
        "half-page-down" => HalfPageDown,
        "prev-history" | "previous-history" => PrevHistory,
        "next-history" => NextHistory,
        "up-selected" | "prev-selected" => PrevSelected,
        "down-selected" | "next-selected" => NextSelected,
        "show-preview" => ShowPreview,
        "hide-preview" => HidePreview,
        "toggle-preview" => TogglePreview,
        "toggle-preview-wrap" => TogglePreviewWrap,
        "toggle-preview-wrap-word" => TogglePreviewWrapWord,
        "toggle-sort" => ToggleSort,
        "offset-up" => OffsetUp,
        "offset-down" => OffsetDown,
        "offset-middle" => OffsetMiddle,
        "preview-top" => PreviewTop,
        "preview-bottom" => PreviewBottom,
        "preview-up" => PreviewUp,
        "preview-down" => PreviewDown,
        "preview-page-up" => PreviewPageUp,
        "preview-page-down" => PreviewPageDown,
        "preview-half-page-up" => PreviewHalfPageUp,
        "preview-half-page-down" => PreviewHalfPageDown,
        "enable-search" => EnableSearch,
        "disable-search" => DisableSearch,
        "wait" => Wait,
        "bell" => Bell,
        "exclude" => Exclude,
        "exclude-multi" => ExcludeMulti,
        "restore-excluded" => RestoreExcluded,
        "bg-cancel" => BgCancel,
        "change-multi" => ChangeMulti,
        _ => return None,
    })
}

fn argument_action(spec: &str) -> Option<ActionType> {
    use ActionType::*;
    if &mask_action_contents(&format!(":{spec}"))[1..] == spec {
        return None;
    }
    Some(match ACTION_NAME.find(spec)?.as_str() {
        "become" => Become,
        "reload" => Reload,
        "reload-sync" => ReloadSync,
        "unbind" => Unbind,
        "rebind" => Rebind,
        "toggle-bind" => ToggleBind,
        "preview" => Preview,
        "change-header" => ChangeHeader,
        "change-header-lines" => ChangeHeaderLines,
        "change-footer" => ChangeFooter,
        "change-list-label" => ChangeListLabel,
        "change-border-label" => ChangeBorderLabel,
        "change-preview-label" => ChangePreviewLabel,
        "change-input-label" => ChangeInputLabel,
        "change-header-label" => ChangeHeaderLabel,
        "change-footer-label" => ChangeFooterLabel,
        "change-info-command" => ChangeInfoCommand,
        "change-ghost" => ChangeGhost,
        "change-pointer" => ChangePointer,
        "change-preview-window" => ChangePreviewWindow,
        "change-preview" => ChangePreview,
        "change-prompt" => ChangePrompt,
        "change-query" => ChangeQuery,
        "change-multi" => ChangeMulti,
        "change-nth" => ChangeNth,
        "change-with-nth" => ChangeWithNth,
        "pos" => Position,
        "execute" => Execute,
        "execute-silent" => ExecuteSilent,
        "execute-multi" => ExecuteMulti,
        "print" => Print,
        "put" => Put,
        "transform" => Transform,
        "transform-list-label" => TransformListLabel,
        "transform-border-label" => TransformBorderLabel,
        "transform-preview-label" => TransformPreviewLabel,
        "transform-input-label" => TransformInputLabel,
        "transform-header-label" => TransformHeaderLabel,
        "transform-footer-label" => TransformFooterLabel,
        "transform-info-command" => TransformInfoCommand,
        "transform-footer" => TransformFooter,
        "transform-header" => TransformHeader,
        "transform-header-lines" => TransformHeaderLines,
        "transform-ghost" => TransformGhost,
        "transform-nth" => TransformNth,
        "transform-with-nth" => TransformWithNth,
        "transform-pointer" => TransformPointer,
        "transform-prompt" => TransformPrompt,
        "transform-query" => TransformQuery,
        "transform-search" => TransformSearch,
        "bg-transform" => BgTransform,
        "bg-transform-list-label" => BgTransformListLabel,
        "bg-transform-border-label" => BgTransformBorderLabel,
        "bg-transform-preview-label" => BgTransformPreviewLabel,
        "bg-transform-input-label" => BgTransformInputLabel,
        "bg-transform-header-label" => BgTransformHeaderLabel,
        "bg-transform-footer-label" => BgTransformFooterLabel,
        "bg-transform-info-command" => BgTransformInfoCommand,
        "bg-transform-footer" => BgTransformFooter,
        "bg-transform-header" => BgTransformHeader,
        "bg-transform-header-lines" => BgTransformHeaderLines,
        "bg-transform-ghost" => BgTransformGhost,
        "bg-transform-nth" => BgTransformNth,
        "bg-transform-with-nth" => BgTransformWithNth,
        "bg-transform-pointer" => BgTransformPointer,
        "bg-transform-prompt" => BgTransformPrompt,
        "bg-transform-query" => BgTransformQuery,
        "bg-transform-search" => BgTransformSearch,
        "trigger" => Trigger,
        "search" => Search,
        _ => return None,
    })
}

fn original_parts<'a, 'b>(
    masked: &'a str,
    original: &'b str,
    sep: char,
) -> impl Iterator<Item = (&'a str, &'b str)> {
    let mut offset = 0;
    masked.split(sep).map(move |part| {
        let start = offset;
        offset += part.len() + 1;
        (part, &original[start..start + part.len()])
    })
}

pub fn parse_single_action_list(input: &str, put_allowed: bool) -> Result<Vec<Action>, String> {
    let masked = mask_action_contents(&format!(":{input}"));
    parse_action_list(&masked[1..], input, None, put_allowed)
}

fn parse_action_list(
    masked: &str,
    original: &str,
    previous: Option<&[Action]>,
    put_allowed: bool,
) -> Result<Vec<Action>, String> {
    use ActionType::*;
    let mut parts = original_parts(masked, original, '+').peekable();
    let mut actions = Vec::new();
    let mut pending = String::new();
    let mut first = true;
    while let Some((_, part)) = parts.next() {
        let joined;
        let spec = if pending.is_empty() {
            part
        } else {
            pending.push_str(part);
            joined = std::mem::take(&mut pending);
            &joined
        };
        let lower = go_lower(spec);
        let secondary = ACTION_NAME
            .find(&lower)
            .is_some_and(|name| name.as_str().contains("preview2"));
        let normalized;
        let lower = if secondary {
            normalized = lower.replacen("preview2", "preview", 1);
            normalized.as_str()
        } else {
            &lower
        };
        let mut action = if let Some(t) = simple_action(lower) {
            Action::new(t)
        } else {
            match lower {
                "toggle-up" | "toggle-down" => {
                    actions.push(Action::new(Toggle));
                    Action::new(if lower == "toggle-up" { Up } else { Down })
                }
                "put" if put_allowed => Action::new(Char),
                "put" => return Err("unable to put non-printable character".into()),
                "" if first => {
                    actions.extend_from_slice(previous.unwrap_or_default());
                    first = false;
                    continue;
                }
                _ => {
                    let t =
                        argument_action(lower).ok_or_else(|| format!("unknown action: {spec}"))?;
                    let offset = ACTION_NAME.find(spec).unwrap().end();
                    // The character after the name can be anything, even a multi-byte one, when the
                    // argument isn't delimited properly. Cut it by bytes, as fzf does.
                    let arg = if spec.as_bytes()[offset] == b':' {
                        if parts.peek().is_some() {
                            pending.push_str(spec);
                            pending.push('+');
                            first = false;
                            continue;
                        }
                        Cow::Borrowed(&spec[offset + 1..])
                    } else {
                        decode(&spec.as_bytes()[offset + 1..spec.len() - 1])
                    };
                    let arg = arg.as_ref();
                    match t {
                        Unbind | Rebind | ToggleBind => {
                            parse_key_chords(arg, &format!("{} target required", &spec[..offset]))?;
                        }
                        ChangePreviewWindow => {
                            let mut opts = PreviewOpts::default();
                            for arg in arg.split('|') {
                                parse_preview_window(&mut opts, arg, secondary)?;
                            }
                        }
                        _ => {}
                    }
                    Action {
                        t,
                        a: arg.into(),
                        preview2: false,
                    }
                }
            }
        };
        action.preview2 = secondary;
        actions.push(action);
        first = false;
    }
    Ok(actions)
}

pub fn parse_keymap(keymap: &mut Keymap, input: &str) -> Result<(), String> {
    let masked = mask_action_contents(input);
    let mut keys = Vec::new();
    for (pair, original) in original_parts(&masked, input, ',') {
        let (name, action) = pair
            .split_once(':')
            .map_or((pair, None), |(key, action)| (key, Some(action)));
        if name.is_empty() {
            return Err("key name required".into());
        }
        keys.push(name);
        let Some(action) = action else {
            continue;
        };
        for name in keys.drain(..) {
            // parse_key_chords already decodes the escaped comma.
            let event = match name {
                "\0" => key(':').into(),
                "\x02" => key('+').into(),
                _ => parse_key_chords(name, "key name required")?
                    .1
                    .last()
                    .copied()
                    .unwrap_or(EventType::Rune.into()),
            };
            let actions = parse_action_list(
                action,
                &original[pair.len() - action.len()..],
                keymap.get(&event).map(Vec::as_slice),
                event.printable(),
            )?;
            keymap.insert(event, actions);
        }
    }
    if !keys.is_empty() {
        return Err(format!("bind action not specified: {}", keys.join(", ")));
    }
    Ok(())
}

pub fn parse_toggle_sort(keymap: &mut Keymap, input: &str) -> Result<(), String> {
    let (keys, _) = parse_key_chords(input, "key name required")?;
    if keys.len() != 1 {
        return Err("multiple keys specified".into());
    }
    keymap.insert(
        *keys.keys().next().unwrap(),
        to_actions(&[ActionType::ToggleSort]),
    );
    Ok(())
}
