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
) -> (&'a str, String) {
    let valid = |value: &str| is_valid.is_none_or(|is_valid| is_valid(value));
    let current = |value: &str| valid(value) && is_current(value);
    let values: Vec<_> = expr.split('|').collect();
    let start = if current(values[values.len() - 1]) {
        0
    } else {
        values
            .iter()
            .position(|value| current(value))
            .map_or(0, |i| i + 1)
    };
    for i in 0..values.len() {
        let pick = (start + i) % values.len();
        let value = values[pick];
        if valid(value) && !current(value) {
            let rotated = [&values[pick + 1..], &values[..=pick]].concat().join("|");
            return (value, rotated);
        }
    }
    (
        values
            .iter()
            .copied()
            .find(|value| valid(value))
            .unwrap_or(values[0]),
        expr.to_owned(),
    )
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
