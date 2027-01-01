#[cfg(test)]
#[path = "tests/status.rs"]
mod tests;

use std::sync::{MutexGuard, TryLockError};
use std::time::Duration;

use crate::pattern::Pattern;
use crate::server::GetParams;
use crate::{Item, ItemRef, Range};
use sif_util::slab::Slab;

use super::render::{decode_runes, match_for_display};
use super::{State, Terminal};

#[derive(Debug, Default, Eq, PartialEq)]
pub struct StatusItem {
    pub index: i32,
    pub text: String,
    pub positions: Vec<usize>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Status {
    pub reading: bool,
    pub progress: i32,
    pub query: String,
    pub position: i32,
    pub sort: bool,
    pub total_count: usize,
    pub match_count: usize,
    pub current: Option<StatusItem>,
    pub matches: Vec<StatusItem>,
    pub selected: Vec<StatusItem>,
}

pub(super) fn dump_item(
    item: Option<ItemRef<'_>>,
    ansi: bool,
    pattern: Option<&Pattern>,
    nth: &[Range],
    slab: &mut Slab,
    scratch: &mut Item,
) -> StatusItem {
    let Some(item) = item else {
        return StatusItem::default();
    };
    let mut positions = match_for_display(item, pattern, nth, slab, scratch)
        .positions
        .unwrap_or_default();
    positions.sort_unstable();
    StatusItem {
        index: item.index(),
        text: decode_runes(&item.as_bytes(ansi)).into_iter().collect(),
        positions,
    }
}

impl Terminal {
    pub(super) fn try_lock(&self, mut timeout: Duration) -> Option<MutexGuard<'_, State>> {
        let interval = Duration::from_millis(10);
        loop {
            match self.0.state.try_lock() {
                Ok(state) => return Some(state),
                Err(TryLockError::Poisoned(err)) => panic!("{err}"),
                Err(TryLockError::WouldBlock) => (),
            }
            timeout = timeout.saturating_sub(interval);
            if timeout.is_zero() {
                return None;
            }
            std::thread::sleep(interval);
        }
    }

    pub fn dump_status(&self, params: GetParams) -> String {
        todo!("dumpStatus")
    }
}
