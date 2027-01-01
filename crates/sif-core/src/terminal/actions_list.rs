use crate::actions::Action;

use super::Req;
use super::event_loop::EventLoop;

impl EventLoop<'_> {
    /// List motion, selection, sorting, tracking and exclusions.
    pub fn do_list_action(&mut self, action: &Action) -> bool {
        todo!("Loop.doAction/list")
    }

    pub fn toggle(&mut self) -> bool {
        if let Some(current) = self.locked.list.current_owned_item()
            && self.locked.toggle_item(current)
        {
            self.req(&[Req::Info]);
            return true;
        }
        false
    }
}
