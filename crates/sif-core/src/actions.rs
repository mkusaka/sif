use sif_tui::tui::{Event, EventType, alt_key};
use std::borrow::Cow;
use std::collections::HashMap;

pub type Keymap = HashMap<Event, Vec<Action>>;

#[derive(Clone, Debug, PartialEq, Eq)]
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
        keymap.insert(event.as_event(), to_actions(&[action]));
    }
    if !cfg!(windows) {
        keymap.insert(EventType::CtrlZ.as_event(), to_actions(&[SigStop]));
    }
    for (key, action) in [
        ('/', ToggleWrapWord),
        ('z', ToggleZoom),
        ('b', BackwardWord),
        ('f', ForwardWord),
        ('d', KillWord),
    ] {
        keymap.insert(alt_key(key), to_actions(&[action]));
    }
    keymap.insert(EventType::SScrollUp.as_event(), to_actions(&[Toggle, Up]));
    keymap.insert(
        EventType::SScrollDown.as_event(),
        to_actions(&[Toggle, Down]),
    );
    for (event, t) in [
        (EventType::Preview2ScrollUp, PreviewUp),
        (EventType::Preview2ScrollDown, PreviewDown),
    ] {
        keymap.insert(
            event.as_event(),
            vec![Action {
                preview2: true,
                ..Action::new(t)
            }],
        );
    }
    keymap
}
