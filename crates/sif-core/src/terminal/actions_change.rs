#[cfg(test)]
#[path = "tests/actions_change.rs"]
mod tests;

use std::sync::Arc;

use crate::Range;
use crate::actions::{Action, ActionType, parse_single_action_list};
use crate::constants::MAX_MULTI;
use crate::options::{nth_transformer, split_nth};

use super::event_loop::{EventLoop, Invocation};
use super::layout::ansi_label_printer;
use super::preview::PaneId;
use super::render::{decode_runes, parse_prompt};
use super::{Req, WithNthSpec};

/// Return the next valid non-current value and the expression rotated so the
/// picked value ends the list. A value rejected by validation is never current.
pub(super) fn next_value<'a>(
    expr: &'a str,
    is_current: impl Fn(&str) -> bool,
    is_valid: Option<&dyn Fn(&str) -> bool>,
) -> (&'a str, std::borrow::Cow<'a, str>) {
    crate::actions::next_value(expr, is_current, is_valid)
}

impl EventLoop<'_> {
    /// change-*, transform-* and bg-transform-* use the same apply path.
    pub fn do_change_action(&mut self, action: &Action, pane: PaneId) -> bool {
        use ActionType::*;
        let kind = action.t;
        if kind == ChangeMulti {
            let old = self.locked.selection.multi;
            let multi = if action.a.is_empty() {
                MAX_MULTI as usize
            } else {
                action
                    .a
                    .parse::<isize>()
                    .ok()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(old)
            };
            if old > 0 && multi != old {
                self.locked.list.selected.clear();
                self.locked.selection.version += 1;
            }
            self.locked.selection.multi = multi;
            self.req(&[Req::List, Req::Info]);
            return true;
        }
        if matches!(kind, ChangeWithNth | TransformWithNth | BgTransformWithNth)
            && !self.locked.search.with_nth_enabled
        {
            return true;
        }
        let first_line = !matches!(
            kind,
            ChangeHeader
                | TransformHeader
                | BgTransformHeader
                | ChangeFooter
                | TransformFooter
                | BgTransformFooter
                | Transform
                | BgTransform
        );
        let printable = self.event.printable();
        self.capture(
            action,
            first_line,
            Box::new(move |loop_, bytes| {
                let value = decode_runes(&bytes).into_iter().collect::<String>();
                loop_.apply_change(kind, pane, value, printable);
            }),
        );
        true
    }

    fn apply_change(&mut self, kind: ActionType, pane: PaneId, value: String, printable: bool) {
        use ActionType::*;
        match kind {
            ChangePrompt | TransformPrompt | BgTransformPrompt => {
                let prompt =
                    parse_prompt(&value, self.locked.palette.col_prompt, self.locked.metrics);
                self.locked.input.prompt_string = value;
                self.locked.input.prompt = prompt;
                self.req(&[Req::Prompt]);
            }
            ChangeQuery | TransformQuery | BgTransformQuery => {
                self.locked.input.text = value.chars().collect();
                self.locked.input.cx = self.locked.input.text.len();
            }
            TransformSearch | BgTransformSearch => {
                self.locked.input.override_query = Some(value.chars().collect());
                self.changed = true;
            }
            ChangeGhost | TransformGhost | BgTransformGhost => {
                self.locked.input.ghost = value;
                if self.locked.input.text.is_empty() {
                    self.req(&[Req::Prompt]);
                }
            }
            ChangeHeader | TransformHeader | BgTransformHeader => {
                if self.locked.change_header(&value) {
                    self.update_layout();
                } else {
                    self.req(&[Req::Header]);
                }
            }
            ChangeFooter | TransformFooter | BgTransformFooter => {
                if self.locked.change_footer(&value) {
                    self.update_layout();
                } else {
                    self.req(&[Req::Footer]);
                }
            }
            ChangeHeaderLines | TransformHeaderLines | BgTransformHeaderLines => {
                if let Ok(n) = value.parse::<isize>()
                    && let Ok(n) = usize::try_from(n)
                    && n != self.locked.sections.header_lines
                {
                    self.locked.sections.header_lines = n;
                    self.changed = true;
                    self.locked
                        .list
                        .selected
                        .retain(|&index, _| (index as i64) >= n as i64);
                    self.locked.selection.target_index = self.locked.list.current_index();
                    self.update_layout();
                }
            }
            ChangeInfoCommand | TransformInfoCommand | BgTransformInfoCommand => {
                if self.locked.info.command != value {
                    self.locked.info.command = value;
                    self.req(&[Req::Info]);
                }
            }
            ChangePointer | TransformPointer | BgTransformPointer => {
                let width =
                    sif_util::width::string_width(&value, sif_util::width::AmbiguousWidth::Narrow);
                if width <= 2 {
                    if width != self.locked.decorations.pointer_len {
                        self.locked.force_rerender_list();
                    }
                    self.locked.decorations.pointer = value;
                    self.locked.decorations.pointer_len = width;
                    self.locked.decorations.pointer_empty = " ".repeat(width as usize);
                    self.req(&[Req::List]);
                }
            }
            ChangeNth | TransformNth | BgTransformNth => self.change_nth(kind, &value),
            ChangeWithNth | TransformWithNth | BgTransformWithNth => {
                self.change_with_nth(kind, &value)
            }
            Transform | BgTransform => {
                if let Ok(actions) =
                    parse_single_action_list(value.trim_matches(['\r', '\n']), printable)
                {
                    let actions: Vec<_> = actions.into_iter().map(Invocation::from).collect();
                    self.do_actions(&actions);
                }
            }
            _ => self.change_label(kind, pane, value),
        }
    }

    fn change_label(&mut self, kind: ActionType, pane: PaneId, value: String) {
        use ActionType::*;
        let state = &mut *self.locked;
        let (label, color, req, visible) = match kind {
            ChangeHeaderLabel | TransformHeaderLabel | BgTransformHeaderLabel => (
                &mut state.labels.header,
                state.palette.col_header_label,
                Req::RedrawHeaderLabel,
                true,
            ),
            ChangeFooterLabel | TransformFooterLabel | BgTransformFooterLabel => (
                &mut state.labels.footer,
                state.palette.col_footer_label,
                Req::RedrawFooterLabel,
                true,
            ),
            ChangeInputLabel | TransformInputLabel | BgTransformInputLabel => (
                &mut state.labels.input,
                state.palette.col_input_label,
                Req::RedrawInputLabel,
                state.windows.input_border.is_some(),
            ),
            ChangeListLabel | TransformListLabel | BgTransformListLabel => (
                &mut state.labels.list,
                state.palette.col_list_label,
                Req::RedrawListLabel,
                state.windows.list_border.is_some(),
            ),
            ChangeBorderLabel | TransformBorderLabel | BgTransformBorderLabel => (
                &mut state.labels.outer,
                state.palette.col_border_label,
                Req::RedrawBorderLabel,
                state.windows.outer_border.is_some(),
            ),
            ChangePreviewLabel | TransformPreviewLabel | BgTransformPreviewLabel => {
                let p = &mut state.previews[pane];
                (&mut p.label, p.label_color, Req::RedrawPreviewLabel, true)
            }
            _ => unreachable!("non-label action"),
        };
        label.opts.label = value;
        if visible {
            label.printer =
                ansi_label_printer(label.opts.label.as_bytes(), color, false, state.metrics);
            self.req(&[req]);
        } else if req == Req::RedrawBorderLabel
            && let Some(set_label) = &self.locked.shared.config.set_native_label
        {
            set_label(self.locked.labels.outer.opts.label.clone());
        }
    }

    fn change_nth(&mut self, kind: ActionType, value: &str) {
        let search = &self.locked.search;
        let resolve = |value: &str| {
            if value.is_empty() {
                Ok(search.nth.clone())
            } else {
                split_nth(value)
            }
        };
        let all_fields =
            |ranges: &[Range]| ranges.is_empty() || ranges.len() == 1 && ranges[0].is_full();
        let is_current = |ranges: &[Range]| {
            search.nth_current == ranges || all_fields(&search.nth_current) && all_fields(ranges)
        };
        let (value, rotated) = if kind == ActionType::ChangeNth {
            next_value(
                value,
                |s| resolve(s).is_ok_and(|nth| is_current(&nth)),
                Some(&|s| resolve(s).is_ok()),
            )
        } else {
            (value, value.into())
        };
        let nth = resolve(value).ok().filter(|nth| !is_current(nth));
        if kind == ActionType::ChangeNth {
            self.rotate_action_argument(rotated.into_owned());
        }
        if let Some(nth) = nth {
            self.changed = true;
            self.locked.search.nth_current = nth;
            self.locked.force_rerender_list();
        }
    }

    fn change_with_nth(&mut self, kind: ActionType, value: &str) {
        let search = &self.locked.search;
        let default = &search.with_nth_default;
        let (value, rotated) = if kind == ActionType::ChangeWithNth {
            next_value(
                value,
                |s| (if s.is_empty() { default } else { s }) == search.with_nth_expr,
                Some(&|s| nth_transformer(if s.is_empty() { default } else { s }).is_ok()),
            )
        } else {
            (value, value.into())
        };
        let value = if value.is_empty() { default } else { value };
        let next = if value != search.with_nth_expr {
            nth_transformer(value).ok().map(|make| {
                let transform =
                    (!value.is_empty()).then(|| make(&self.locked.shared.config.delimiter));
                (value.to_owned(), WithNthSpec { transform })
            })
        } else {
            None
        };
        if kind == ActionType::ChangeWithNth {
            self.rotate_action_argument(rotated.into_owned());
        }
        if let Some((value, spec)) = next {
            self.locked.search.with_nth_expr = value;
            self.with_nth = Some(Arc::new(spec));
            self.changed = true;
        }
    }

    /// Updates the stored rotation for a cycling action. Key and nested action
    /// vectors are owned; no `Action` shared through `&Action` is mutated.
    pub fn rotate_action_argument(&mut self, next: String) {
        if let Some(slot) = self.current_action_slot {
            self.locked.binding.argument_overrides.insert(slot, next);
        }
    }
}
