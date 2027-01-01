use sif_tui::Renderer;

use crate::actions::{Action, ActionType};
use crate::options::{WindowPosition, parse_preview_window_tracking_alternative};

use super::Req;
use super::event_loop::EventLoop;
use super::preview::{PaneId, PreviewRefresh, PreviewVariant};
use super::preview_render::{PreviewScroll, ScrollPlaceholders};

impl EventLoop<'_> {
    /// Preview command/window actions and scrolling (for either pane).
    pub fn do_preview_action(&mut self, action: &Action, pane: PaneId) -> bool {
        use ActionType::*;
        let context = self.locked.preview_context(self.locked.shared.config.tmux);
        let primary_visible = self.locked.previews.primary().has_preview_window();
        let target = &mut self.locked.previews[pane];
        match action.t {
            TogglePreview | ShowPreview | HidePreview => {
                let has_default = !target.opts.command.is_empty();
                let active = if action.preview2 && has_default {
                    !target.active_opts().hidden
                } else {
                    target.active
                };
                if match action.t {
                    ShowPreview => has_default && !active,
                    HidePreview => active,
                    _ => has_default || active,
                } {
                    self.toggle_preview(pane);
                    if self.locked.previews[pane].active {
                        self.locked.previews[pane].refresh = PreviewRefresh::Pending;
                    }
                }
            }
            TogglePreviewWrap | TogglePreviewWrapWord if target.has_preview_window() => {
                let opts = target.active_opts_mut();
                if action.t == TogglePreviewWrapWord {
                    opts.wrap_word = !opts.wrap_word;
                    opts.wrap = opts.wrap_word;
                } else {
                    opts.wrap = !opts.wrap;
                    if !opts.wrap {
                        opts.wrap_word = false;
                    }
                }
                let previous = opts.clone();
                let config = &self.locked.shared.config;
                let state = &mut *self.locked;
                state.previews[pane].update_preview_scroll(
                    context,
                    ScrollPlaceholders {
                        config,
                        last_action: &state.binding.last_action,
                        prompt: &state.input.prompt_string,
                    },
                    &previous,
                    false,
                );
                state.previews[pane].rendered.version = 0;
                self.req(&[Req::PreviewRefresh]);
            }
            Preview if !action.preview2 || primary_visible => {
                let target = &mut self.locked.previews[pane];
                if !target.active {
                    target.forced = true;
                    if action.preview2 {
                        target.active_opts_mut().hidden = false;
                    }
                    self.update_preview_window(None);
                }
                let target = &mut self.locked.previews[pane];
                target.refresh = PreviewRefresh::None;
                target.one_off = Some(action.a.clone());
            }
            RefreshPreview => target.refresh = PreviewRefresh::Pending,
            ChangePreview if target.opts.command != action.a => {
                target.opts.command.clone_from(&action.a);
                target.forced = false;
                self.update_preview_window(None);
                self.locked.previews[pane].refresh = PreviewRefresh::Pending;
            }
            ChangePreviewWindow => self.change_preview_window(action, pane),
            PreviewTop | PreviewBottom if target.has_preview_window() => {
                let scroll = target.preview_scroll(context);
                let bottom = action.t == PreviewBottom;
                if bottom || scroll.bottom > scroll.header_lines {
                    target.output.following.set(bottom);
                }
                self.set_preview_offset(pane, scroll, if bottom { scroll.bottom } else { 0 });
            }
            PreviewUp | PreviewDown if target.has_preview_window() => {
                self.scroll_preview_by(pane, if action.t == PreviewUp { -1 } else { 1 });
            }
            PreviewPageUp => self.scroll_preview_page(pane, -1, 1),
            PreviewPageDown => self.scroll_preview_page(pane, 1, 1),
            PreviewHalfPageUp => self.scroll_preview_page(pane, -1, 2),
            PreviewHalfPageDown => self.scroll_preview_page(pane, 1, 2),
            _ => {}
        }
        true
    }

    fn change_preview_window(&mut self, action: &Action, id: PaneId) {
        let previous = self.locked.previews[id].active_opts().clone();
        let primary = id == PaneId::Primary;
        let (old_height, old_separator) = if primary {
            (
                self.locked.measure_layout().input_height(Some(&previous)),
                self.locked.separator_length(Some(&previous)),
            )
        } else {
            (0, 0)
        };
        let pane = &mut self.locked.previews[id];
        // Go's initial alternative is shared by shallow copies. Preserve its
        // toggle-driven state, but clear overrides caused by fitting or dragging.
        if primary
            && self.primary_inherits_alternative
            && let (Some(initial), Some(current)) =
                (&mut pane.initial_opts.alternative, &pane.opts.alternative)
        {
            initial.hidden = current.hidden || current.restore_hidden;
            initial.wrap = current.wrap;
            initial.wrap_word = current.wrap_word;
            initial.drag_size = 0;
            initial.restore_hidden = false;
        }
        let current = std::mem::replace(&mut pane.opts, pane.initial_opts.clone());
        pane.opts.command = current.command;
        pane.opts.wrap = current.wrap;
        pane.opts.wrap_word = current.wrap_word;
        let (token, rest) = action
            .a
            .split_once('|')
            .map_or((action.a.as_str(), None), |(token, rest)| {
                (token, Some(rest))
            });
        if !token.is_empty() && pane.initial_opts.hidden {
            pane.opts.hidden = false;
        }
        // Like Go, keep the options parsed before an invalid token.
        let mut inherits_alternative = true;
        let _ = parse_preview_window_tracking_alternative(
            &mut pane.opts,
            token,
            action.preview2,
            &mut inherits_alternative,
        );
        if primary {
            self.primary_inherits_alternative = inherits_alternative;
        } else {
            pane.opts.position = previous.position;
        }
        if let Some(rest) = rest {
            self.rotate_action_argument(format!("{rest}|{token}"));
        }
        let variant = if self.locked.previews[id].opts.alternative.is_some() {
            self.locked
                .measure_layout()
                .window_layout(
                    self.locked.renderer.max_x(),
                    self.locked.renderer.max_y(),
                    self.locked.need_preview_window() || self.locked.previews[id].forced,
                )
                .0
        } else {
            PreviewVariant::Main
        };
        let next = self.locked.previews[id].opts_for(variant);
        if !previous.same_geometry(next)
            || primary && self.locked.measure_layout().input_height(Some(next)) != old_height
        {
            // The old active variant can refer to an alternative that was
            // removed by the new options. Keep the pane valid during layout.
            self.locked.previews[id].active_variant = variant;
            self.update_preview_window(Some(id));
            if self.locked.previews[id].active && previous.hidden {
                self.locked.previews[id].refresh = PreviewRefresh::Pending;
            }
        } else {
            let content_changed = !previous.same_content_layout(next);
            let separator_changed =
                primary && self.locked.separator_length(Some(next)) != old_separator;
            self.locked.previews[id].active_variant = variant;
            if content_changed {
                self.locked.previews[id].rendered.version = 0;
                self.req(&[Req::PreviewRefresh]);
            }
            if separator_changed {
                self.req(&[Req::Info]);
            }
        }
        let config = &self.locked.shared.config;
        let context = self.locked.preview_context(config.tmux);
        let state = &mut *self.locked;
        let before = state.previews[id].output.offset;
        state.previews[id].update_preview_scroll(
            context,
            ScrollPlaceholders {
                config,
                last_action: &state.binding.last_action,
                prompt: &state.input.prompt_string,
            },
            &previous,
            true,
        );
        if before != state.previews[id].output.offset {
            self.req(&[Req::PreviewRefresh]);
        }
    }

    pub fn flush_preview(&mut self) {
        let shared = self.locked.shared;
        for id in self.locked.previews.ids() {
            if self.locked.previews[id].refresh == PreviewRefresh::Pending {
                let command = self.locked.previews[id].opts.command.clone();
                self.locked.enqueue(shared, id, &command, false);
                self.locked.previews[id].refresh = PreviewRefresh::Started;
            }
        }
    }

    pub fn update_preview_window(&mut self, changing: Option<PaneId>) {
        let was_active = self
            .locked
            .previews
            .secondary_preview()
            .is_some_and(|pane| pane.active);
        let config = &self.locked.shared.config;
        self.locked.resize_windows(config, changing, false);
        if let Some(second) = self.locked.previews.get_mut(PaneId::Secondary)
            && second.active
            && !was_active
        {
            second.refresh = PreviewRefresh::Pending;
        }
        self.req(&[
            Req::Prompt,
            Req::List,
            Req::Info,
            Req::Header,
            Req::Footer,
            Req::PreviewRefresh,
        ]);
    }

    pub fn toggle_preview(&mut self, id: PaneId) {
        let was_separator = if id == PaneId::Primary {
            let opts = self.locked.previews[id].active_opts();
            opts.position == WindowPosition::Next
                && !opts.hidden
                && self.locked.measure_layout().separated_by_border(None)
        } else {
            false
        };
        let pane = &mut self.locked.previews[id];
        let opts = pane.active_opts_mut();
        if id == PaneId::Primary {
            opts.was_separator = was_separator;
        }
        opts.toggle();
        pane.forced = false;
        self.update_preview_window(None);
    }

    pub fn update_layout(&mut self) {
        let was_active = self.locked.previews.primary().active;
        self.update_preview_window(None);
        if !was_active && self.locked.previews.primary().active {
            self.locked.previews[PaneId::Primary].list_version = -1;
        }
    }

    pub fn set_preview_offset(&mut self, id: PaneId, scroll: PreviewScroll, offset: i32) {
        let output = &mut self.locked.previews[id].output;
        output.offset_pending = false;
        let offset = if offset == scroll.header_lines {
            0
        } else {
            offset
        };
        if output.offset != offset {
            output.offset = offset;
            self.req(&[Req::PreviewRefresh]);
        }
    }

    pub fn scroll_preview_by(&mut self, id: PaneId, amount: i32) {
        let context = self.locked.preview_context(self.locked.shared.config.tmux);
        let pane = &mut self.locked.previews[id];
        let scroll = pane.preview_scroll(context);
        let previous = scroll.constrain(pane.output.offset);
        if !scroll.scrollable(previous) {
            pane.output.offset_pending = false;
            return;
        }
        let offset = previous + amount;
        let offset = if pane.active_opts().cycle {
            (offset - scroll.header_lines).rem_euclid(scroll.body_lines) + scroll.header_lines
        } else {
            scroll.constrain(offset)
        };
        if offset != previous {
            pane.output
                .following
                .set(offset > previous && offset >= scroll.bottom);
        }
        self.set_preview_offset(id, scroll, offset);
    }

    pub fn scroll_preview_page(&mut self, id: PaneId, direction: i32, divisor: i32) {
        let context = self.locked.preview_context(self.locked.shared.config.tmux);
        let pane = &mut self.locked.previews[id];
        if !pane.has_preview_window() {
            return;
        }
        let scroll = pane.preview_scroll(context);
        let start = scroll.constrain(pane.output.offset) - i32::from(direction < 0);
        let rows = (scroll.body_rows / divisor).max(1);
        let cycle = pane.active_opts().cycle && scroll.bottom > scroll.header_lines;
        let amount = pane.measure(context).preview_page_lines(
            &pane.output.result.lines,
            scroll,
            start,
            direction,
            rows,
            cycle,
        );
        self.scroll_preview_by(id, direction * amount);
    }
}
