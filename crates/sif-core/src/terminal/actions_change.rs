#[cfg(test)]
#[path = "tests/actions_change.rs"]
mod tests;

use crate::actions::Action;

use super::event_loop::EventLoop;
use super::preview::PaneId;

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
        todo!("Loop.doAction/change-transform")
    }

    /// Updates the stored rotation for a cycling action. Key and nested action
    /// vectors are owned; no `Action` shared through `&Action` is mutated.
    pub fn rotate_action_argument(&mut self, next: String) {
        if let Some(slot) = self.current_action_slot {
            self.locked.binding.argument_overrides.insert(slot, next);
        }
    }
}
