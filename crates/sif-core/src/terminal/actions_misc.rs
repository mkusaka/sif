use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use sif_tui::{EventType, MouseEvent, Renderer, Window};

use crate::actions::{Action, ActionType, parse_key_chords};
use crate::options::{LayoutType, WindowPosition};
use crate::proxy::PaneZoomer;

use super::event_loop::{EventLoop, suspend_process_group};
use super::layout::WindowId;
use super::preview::{PaneId, PreviewDragKind};
use super::{JumpMode, Req};

/// Serializes native-pane toggles without running terminal-multiplexer I/O
/// under the terminal state lock. Shutdown restores the original pane state
/// after the last toggle has finished.
struct ZoomWorker {
    send: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl ZoomWorker {
    fn new(mut zoomer: Box<dyn PaneZoomer>) -> Self {
        let (send, recv) = mpsc::channel();
        let worker = thread::spawn(move || {
            while recv.recv().is_ok() {
                zoomer.toggle();
            }
            zoomer.restore();
        });
        Self {
            send: Some(send),
            worker: Some(worker),
        }
    }
}

impl PaneZoomer for ZoomWorker {
    fn toggle(&mut self) {
        if let Some(sender) = &self.send {
            let _ = sender.send(());
        }
    }

    fn restore(&mut self) {
        self.send.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl EventLoop<'_> {
    pub fn do_misc_action(&mut self, action: &Action) -> bool {
        use ActionType::*;
        match action.t {
            Invalid => return false,
            Mouse => {
                return self
                    .event
                    .mouse_event
                    .is_none_or(|mouse| self.mouse_action(mouse));
            }
            Abort => self.req(&[Req::Quit]),
            Cancel => {
                let input = &mut self.locked.input;
                if input.text.is_empty() {
                    self.req(&[Req::Quit]);
                } else {
                    input.yanked = std::mem::take(&mut input.text);
                    input.cx = 0;
                }
            }
            Accept | AcceptNonEmpty | AcceptOrPrintQuery => {
                let has_item =
                    !self.locked.list.selected.is_empty() || !self.locked.list.merger.is_empty();
                if action.t == AcceptOrPrintQuery && !has_item {
                    self.req(&[Req::PrintQuery]);
                } else if action.t != AcceptNonEmpty
                    || has_item
                    || !self.locked.info.reading && self.locked.info.count == 0
                {
                    self.req(&[Req::Close]);
                }
            }
            Close => {
                if self.locked.previews.primary().has_preview_window() {
                    self.toggle_preview(PaneId::Primary);
                } else {
                    self.req(&[Req::Quit]);
                }
            }
            ClearScreen => self.req(&[Req::FullRedraw]),
            ToggleZoom => {
                if !self.locked.layout.fullscreen {
                    self.locked.layout.zoomed = !self.locked.layout.zoomed;
                    self.req(&[Req::Resize]);
                } else {
                    if !self.native_zoom_queued
                        && let Some(zoomer) = self.locked.pane_zoom.take()
                    {
                        self.locked.pane_zoom = Some(Box::new(ZoomWorker::new(zoomer)));
                        self.native_zoom_queued = true;
                    }
                    if let Some(zoomer) = self.locked.pane_zoom.as_mut() {
                        zoomer.toggle();
                    }
                }
            }
            ToggleSearch | EnableSearch | DisableSearch => {
                self.locked.input.paused = if action.t == ToggleSearch {
                    !self.locked.input.paused
                } else {
                    action.t == DisableSearch
                };
                self.resume_search = !self.locked.input.paused;
                self.req(&[Req::Prompt]);
            }
            Search => {
                self.locked.input.override_query = Some(action.a.chars().collect());
                self.changed = true;
            }
            ToggleHeader | ShowHeader | HideHeader => {
                let visible = action.t == ShowHeader
                    || action.t == ToggleHeader && !self.locked.sections.header_visible;
                if visible != self.locked.sections.header_visible {
                    self.locked.sections.header_visible = visible;
                    self.update_layout();
                }
            }
            ToggleWrap | ToggleWrapWord => {
                let d = &mut self.locked.decorations;
                if action.t == ToggleWrapWord {
                    d.wrap_word = !d.wrap_word;
                    d.wrap = d.wrap_word;
                } else {
                    d.wrap = !d.wrap;
                    if !d.wrap {
                        d.wrap_word = false;
                    }
                }
                self.locked.clear_num_lines_cache();
                self.req(&[Req::List, Req::Header]);
            }
            ToggleMultiLine => {
                self.locked.decorations.multi_line = !self.locked.decorations.multi_line;
                self.locked.clear_num_lines_cache();
                self.req(&[Req::List]);
            }
            ToggleHscroll => {
                self.locked.force_rerender_list();
                self.locked.decorations.hscroll = !self.locked.decorations.hscroll;
                self.req(&[Req::List]);
            }
            ToggleInput | HideInput | ShowInput => {
                let inputless = action.t == HideInput
                    || action.t == ToggleInput && !self.locked.input.inputless;
                if inputless != self.locked.input.inputless {
                    self.locked.input.inputless = inputless;
                    if inputless {
                        self.locked.renderer.hide_cursor();
                    } else {
                        self.locked.renderer.show_cursor();
                    }
                    self.update_layout();
                }
            }
            Jump | JumpAccept => {
                self.locked.binding.jumping = if action.t == Jump {
                    JumpMode::Enabled
                } else {
                    JumpMode::AcceptEnabled
                };
                self.req(&[Req::Jump]);
            }
            PrintQuery => self.req(&[Req::PrintQuery]),
            Print => self
                .locked
                .output
                .print_queue
                .push(action.a.as_bytes().to_vec()),
            Trigger => {
                if let Ok((_, chords)) = parse_key_chords(&action.a, "") {
                    let blocked = self.locked.wait.blocked;
                    for (i, &chord) in chords.iter().enumerate() {
                        if !self.triggering.insert(chord) {
                            continue;
                        }
                        let actions = self.actions_for(chord);
                        if !actions.is_empty() {
                            self.do_actions(&actions);
                        }
                        self.triggering.remove(&chord);
                        if !blocked && self.locked.wait.blocked {
                            for &rest in &chords[i + 1..] {
                                if !self.triggering.contains(&rest) {
                                    let pending = self.actions_for(rest);
                                    self.locked.wait.pending.extend(pending);
                                }
                            }
                            break;
                        }
                    }
                }
            }
            Unbind | Rebind | ToggleBind => {
                if let Ok((keys, _)) = parse_key_chords(&action.a, "PANIC") {
                    let binding = &mut self.locked.binding;
                    for key in keys.into_keys() {
                        if action.t == Unbind
                            || action.t == ToggleBind && binding.keymap.contains_key(&key)
                        {
                            binding.keymap.remove(&key);
                        } else if let Some(actions) = binding.keymap_org.get(&key) {
                            binding.keymap.insert(key, actions.clone());
                        }
                    }
                }
            }
            SigStop => {
                let fullscreen = self.locked.layout.fullscreen;
                self.locked.renderer.zoom(false);
                self.locked.renderer.clear();
                self.locked.renderer.pause(fullscreen);
                suspend_process_group();
                self.locked.shared.request(Req::Reinit);
                return false;
            }
            Bell => self.locked.renderer.bell(),
            _ => unreachable!("non-miscellaneous action"),
        }
        true
    }

    pub fn mouse_action(&mut self, mouse: MouseEvent) -> bool {
        let MouseEvent {
            mut x, mut y, down, ..
        } = mouse;
        let click = !self.was_down && down;
        let clicked = self.was_down && !down && self.previous_mouse == Some((x, y));
        self.was_down = down;
        if click {
            self.previous_mouse = Some((x, y));
        }
        if !down {
            self.bar_dragging = false;
            self.previous_mouse = None;
        }
        if !down
            || self
                .drag
                .is_some_and(|drag| !self.locked.previews[drag.pane].has_preview_window())
        {
            self.drag = None;
        }
        let list = self.locked.windows.get(WindowId::List);
        if mouse.s != 0 {
            if list.enclose(y, x) && !self.locked.list.merger.is_empty() {
                return self.mouse_binding(match (mouse.s > 0, mouse.has_mod()) {
                    (true, false) => EventType::ScrollUp,
                    (true, true) => EventType::SScrollUp,
                    (false, false) => EventType::ScrollDown,
                    (false, true) => EventType::SScrollDown,
                });
            }
            let pane = self
                .locked
                .previews
                .iter()
                .find(|pane| {
                    pane.has_preview_window()
                        && pane.window.as_ref().is_some_and(|w| w.enclose(y, x))
                })
                .map(|pane| pane.id);
            if let Some(pane) = pane {
                return self.mouse_binding(match (pane, mouse.s > 0) {
                    (PaneId::Primary, true) => EventType::PreviewScrollUp,
                    (PaneId::Primary, false) => EventType::PreviewScrollDown,
                    (PaneId::Secondary, true) => EventType::Preview2ScrollUp,
                    (PaneId::Secondary, false) => EventType::Preview2ScrollDown,
                });
            }
            return true;
        }
        if click {
            let context = self.locked.preview_context(self.locked.shared.config.tmux);
            self.drag = self.locked.begin_preview_drag(context, y, x);
        }
        if let Some(drag) = self.drag {
            self.drag_preview(drag, x, y);
            return true;
        }
        let layout = self.locked.layout.kind;
        let reverse = layout == LayoutType::Reverse;
        if let Some(window) = &self.locked.windows.input
            && window.enclose(y, x)
        {
            if y - window.top() == if reverse { 0 } else { window.height() - 1 } {
                self.move_prompt_cursor(x - window.left());
            }
            return true;
        }
        if clicked {
            let state = &*self.locked;
            if state.sections.header_visible {
                if let Some(window) = &state.windows.header
                    && window.enclose(y, x)
                {
                    let line = y - window.top()
                        + 1
                        + if !reverse && state.windows.header_lines.is_some() {
                            state.sections.header_lines as i32
                        } else {
                            0
                        };
                    let col = x - window.left() - state.header_indent(state.borders.header);
                    if col >= 0 {
                        self.locked.sections.click_header = Some((line, col + 1));
                        return self.mouse_binding(EventType::ClickHeader);
                    }
                    return true;
                }
                if let Some(window) = &state.windows.header_lines
                    && window.enclose(y, x)
                {
                    let (_, shape) = state.measure_layout().determine_header_lines_shape();
                    let col = x - window.left() - state.header_indent(shape);
                    let line = y - window.top()
                        + 1
                        + if reverse {
                            state.sections.header0.len() as i32
                        } else {
                            0
                        };
                    if col >= 0 {
                        self.locked.sections.click_header = Some((line, col + 1));
                        return self.mouse_binding(EventType::ClickHeader);
                    }
                    return true;
                }
            }
            if let Some(window) = &state.windows.footer
                && window.enclose(y, x)
            {
                let col = x - window.left() - state.header_indent(state.borders.footer);
                let line = y - window.top() + 1;
                if col >= 0 {
                    self.locked.sections.click_footer = Some((line, col + 1));
                    return self.mouse_binding(EventType::ClickFooter);
                }
                return true;
            }
        }
        let list = self.locked.windows.get(WindowId::List);
        if !list.enclose(y, x) && !self.bar_dragging {
            return true;
        }
        x -= list.left();
        y -= list.top();
        let min = self.locked.prompt_lines() + self.locked.visible_header_lines_in_list();
        let (height, width) = (list.height(), list.width());
        y = match layout {
            LayoutType::Default => height - y - 1,
            LayoutType::ReverseList if y < height - min => y + min,
            LayoutType::ReverseList => height - y - 1,
            LayoutType::Reverse => y,
        };
        self.bar_dragging = down && (self.bar_dragging || click && y >= min && x == width - 1);
        if self.bar_dragging {
            let (length, start) = self.locked.get_scrollbar();
            if length > 0 {
                let max = self.locked.max_items();
                let new_start = (y - min - length / 2).clamp(0, (max - length).max(0));
                if new_start != start {
                    let per_line = f64::from(self.locked.avg_num_lines());
                    let lines = self.locked.list.merger.len() as f64 * per_line;
                    let prev = self.locked.list.offset;
                    self.locked.list.offset = (f64::from(new_start) * (lines - f64::from(max))
                        / (f64::from(max) * per_line - f64::from(length)))
                    .ceil() as i32;
                    self.locked.list.cy += self.locked.list.offset - prev;
                    self.req(&[Req::List]);
                }
            }
            return true;
        }
        let Some(line) = self.locked.list_cache.prev_lines.get(y as usize) else {
            return true;
        };
        if line.empty {
            return true;
        }
        let cy = line.cy;
        if mouse.double
            && x < width - 1
            && y >= min
            && self.locked.vset(cy)
            && (self.locked.list.cy as usize) < self.locked.list.merger.len()
        {
            return self.mouse_binding(EventType::DoubleClick);
        }
        if down {
            if !self.locked.input.inputless && self.locked.windows.input.is_none() && y == 0 {
                self.move_prompt_cursor(x);
            } else if y >= min {
                self.locked.vset(cy);
                self.req(&[Req::List]);
                return self.mouse_binding(match (mouse.left, mouse.has_mod()) {
                    (true, false) => EventType::LeftClick,
                    (true, true) => EventType::SLeftClick,
                    (false, false) => EventType::RightClick,
                    (false, true) => EventType::SRightClick,
                });
            }
        }
        if clicked && self.locked.sections.header_visible && self.locked.windows.header.is_none() {
            let lines = self.locked.visible_header_lines_in_list();
            if !self.locked.input.inputless
                && self.locked.windows.input.is_none()
                && !self.locked.sections.header_first
            {
                y -= if self.locked.no_separator_line() {
                    1
                } else {
                    2
                };
            }
            x -= self.locked.decorations.pointer_len + self.locked.decorations.marker_len;
            if y >= 0 && y < lines && x >= 0 {
                self.locked.sections.click_header =
                    Some((if reverse { y + 1 } else { lines - y }, x + 1));
                return self.mouse_binding(EventType::ClickHeader);
            }
        }
        true
    }

    fn mouse_binding(&mut self, event: EventType) -> bool {
        let actions = self.actions_for(event.into());
        let result = self.do_actions(&actions);
        self.mouse_binding_ran = true;
        result
    }

    fn move_prompt_cursor(&mut self, x: i32) {
        let input = &mut self.locked.input;
        let cx = (x - input.prompt.width).max(0) as usize;
        input.cx = (cx + input.xoffset).min(input.text.len());
    }

    fn drag_preview(&mut self, drag: super::preview::PreviewDrag, x: i32, y: i32) {
        let context = self.locked.preview_context(self.locked.shared.config.tmux);
        let layout = self.locked.layout;
        let primary_position = self.locked.previews.primary().drag_position(layout.kind);
        let pane = &mut self.locked.previews[drag.pane];
        match drag.kind {
            PreviewDragKind::Text => {
                if drag.y != y {
                    self.scroll_preview_by(drag.pane, drag.y - y);
                    self.drag.as_mut().expect("drag in progress").y = y;
                }
            }
            PreviewDragKind::Scrollbar => {
                let scroll = pane.preview_scroll(context);
                let y =
                    y - pane.window.as_ref().expect("visible preview").top() - scroll.header_rows;
                let (length, _) = scroll.scrollbar(pane.output.offset);
                if length > 0 && length < scroll.body_rows {
                    let travel = scroll.body_rows - length;
                    let start = (y - length / 2).clamp(0, travel);
                    let span = scroll.bottom - scroll.header_lines;
                    let offset = i64::from(start) * i64::from(span) + i64::from(travel) - 1;
                    let offset = (offset / i64::from(travel)) as i32;
                    pane.output.following.set(offset == span);
                    self.set_preview_offset(drag.pane, scroll, scroll.header_lines + offset);
                }
            }
            PreviewDragKind::Border => {
                if primary_position != drag.position
                    || drag.area != [layout.area_columns, layout.area_lines]
                {
                    self.drag = None;
                    return;
                }
                if let Some((px, py)) = self.previous_mouse {
                    let position = pane.drag_position(layout.kind);
                    let delta = match position {
                        WindowPosition::Left => x - px,
                        WindowPosition::Right => px - x,
                        WindowPosition::Down => py - y,
                        _ => y - py,
                    };
                    let size = (drag.size + delta).max(1);
                    if size != pane.drag_size() {
                        pane.active_opts_mut().drag_size = size;
                        self.update_preview_window(None);
                    }
                }
            }
        }
    }
}
