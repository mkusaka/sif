use regex::Regex;

use crate::actions::Action;

use super::InputState;
use super::event_loop::EventLoop;

impl InputState {
    pub fn del_char(&mut self) -> bool {
        if self.cx < self.text.len() {
            self.text.remove(self.cx);
            true
        } else {
            false
        }
    }

    pub fn rubout(&mut self, pattern: &str) {
        let before = self.text[..self.cx].iter().collect::<String>();
        let start = find_last_match(pattern, &before).map_or(0, |i| i + 1);
        self.yanked.clear();
        self.yanked.extend(self.text.drain(start..self.cx));
        self.cx = start;
    }
}

pub(super) fn find_last_match(pattern: &str, text: &str) -> Option<usize> {
    let rx = Regex::new(pattern).ok()?;
    rx.find_iter(text)
        .last()
        .map(|m| text[..m.start()].chars().count())
}

pub(super) fn find_first_match(pattern: &str, text: &str) -> Option<usize> {
    let rx = Regex::new(pattern).ok()?;
    rx.find(text).map(|m| text[..m.start()].chars().count())
}

pub(super) fn copy_slice<T: Copy>(slice: &[T]) -> Vec<T> {
    slice.to_vec()
}

impl EventLoop<'_> {
    /// Query/cursor edits, kill/yank, history and bracketed paste.
    pub fn do_input_action(&mut self, action: &Action) -> bool {
        todo!("Loop.doAction/input")
    }
}
