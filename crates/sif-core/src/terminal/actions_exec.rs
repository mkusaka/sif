use crate::actions::{Action, ActionType};

use super::event_loop::EventLoop;
use super::exec::CaptureCallback;

impl EventLoop<'_> {
    /// Execute/silent/multi, reload and become; dispatch/cancel background work.
    pub fn do_exec_action(&mut self, action: &Action) -> bool {
        todo!("Loop.doAction/execute")
    }

    /// Change actions use their literal argument. Transforms capture before
    /// applying it, synchronously or as an owned, versioned background callback.
    pub fn capture(&mut self, action: &Action, first_line_only: bool, callback: CaptureCallback) {
        if (ActionType::BgTransform as usize..=ActionType::BgTransformSearch as usize)
            .contains(&(action.t as usize))
        {
            self.locked.capture_async(action, first_line_only, callback);
        } else if (ActionType::Transform as usize..=ActionType::TransformSearch as usize)
            .contains(&(action.t as usize))
        {
            self.flush_preview();
            let output = if first_line_only {
                self.locked.capture_line(&action.a)
            } else {
                self.locked.capture_lines(&action.a)
            };
            callback(self, output);
        } else {
            callback(self, action.a.as_bytes().to_vec());
        }
    }
}
