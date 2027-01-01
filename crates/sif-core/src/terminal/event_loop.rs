use std::collections::{HashSet, VecDeque};
use std::io;
use std::sync::{Arc, Mutex, mpsc};

use sif_tui::{Event, EventType, LightInput, Renderer, Window};
use sif_util::eventbox::Events;

use crate::actions::{Action, ActionType, BindingEvent, process_execution};
use crate::events::ReloadCommand;
use crate::server::{ListenAddress, start_http_server};

use super::exec::VersionedCallback;
use super::layout::WindowId;
use super::preview::{PaneId, PreviewDrag, PreviewRefresh};
use super::{LockedState, Req, ReqEvent, Shared, Terminal, WithNthSpec, is_terminal_event};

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
        }
    }

    pub fn send(&self, event: LoopEvent) {
        // Input, timers and background work may finish after loop shutdown.
        let _ = self.inbox.send(event);
    }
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
    pub actions: Vec<Invocation>,
    pub current_action_slot: Option<ActionSlot>,
    pub triggering: HashSet<BindingEvent>,
    pub beof: bool,
    pub drag: Option<PreviewDrag>,
    pub bar_dragging: bool,
    pub was_down: bool,
    pub previous_mouse: Option<(i32, i32)>,
    pub need_barrier: bool,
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
        todo!("Loop")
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
        todo!("startTimers")
    }

    fn read_keys(self: Arc<Self>, input: LightInput, barrier: mpsc::Receiver<()>) {
        todo!("Loop.input goroutine")
    }

    fn render_loop(self: Arc<Self>) {
        todo!("Loop.render goroutine")
    }

    fn start_signals(self: &Arc<Self>) -> io::Result<()> {
        todo!("Loop.signal goroutines")
    }
}

impl LockedState<'_> {
    fn render_batch(&mut self, requests: Events<ReqEvent>) -> Option<i32> {
        todo!("Loop.render event batch")
    }

    fn render_exit(&mut self, request: Req) -> i32 {
        todo!("Loop.exit")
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
            actions: Vec::new(),
            current_action_slot: None,
            triggering: HashSet::new(),
            beof: false,
            drag: None,
            bar_dragging: false,
            was_down: false,
            previous_mouse: None,
            need_barrier: true,
        }
    }

    fn run(&mut self) -> io::Result<()> {
        todo!("Loop.main loop")
    }

    fn receive_batch(&mut self) -> Option<LoopEvent> {
        self.deferred.pop_front().or_else(|| self.inbox.recv().ok())
    }

    fn prepare_batch(&mut self, event: LoopEvent) -> bool {
        todo!("Loop.select/drain")
    }

    fn finish_iteration(&mut self) {
        todo!("Loop.dispatch")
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
        todo!("Loop.doActions")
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
        if !self.dispatch_action(kind, action, pane) {
            return false;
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
