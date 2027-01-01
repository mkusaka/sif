use sif_tui::MouseEvent;

use crate::actions::Action;

use super::event_loop::EventLoop;

impl EventLoop<'_> {
    /// Terminal control, event triggering/bindings, mouse, search and sections.
    pub fn do_misc_action(&mut self, action: &Action) -> bool {
        todo!("Loop.doAction/misc")
    }

    pub fn mouse_action(&mut self, mouse: MouseEvent) -> bool {
        todo!("Loop.doAction/mouse")
    }
}
