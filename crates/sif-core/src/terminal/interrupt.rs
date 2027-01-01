//! Classify terminal SIGINT at delivery, before waking the signal worker.
#![allow(unsafe_code)]

use super::Shared;
use signal_hook::{SigId, consts::SIGINT, low_level};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct InterruptLatch {
    id: SigId,
    pending: Arc<AtomicBool>,
}

impl InterruptLatch {
    /// Register before the signal iterator; signal-hook invokes callbacks in
    /// registration order, so the classification precedes the worker wakeup.
    pub(super) fn register(shared: Arc<Shared>) -> io::Result<Self> {
        let pending = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&pending);
        // SAFETY: The handler only reads and writes lock-free atomics. It does
        // not allocate, take locks, or change ownership of either Arc.
        let id =
            unsafe { low_level::register(SIGINT, move || classify(&flag, &shared.executing))? };
        Ok(Self { id, pending })
    }

    pub(super) fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}

impl Drop for InterruptLatch {
    fn drop(&mut self) {
        low_level::unregister(self.id);
    }
}

#[inline]
fn classify(pending: &AtomicBool, executing: &AtomicBool) {
    if !executing.load(Ordering::Acquire) {
        pending.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_signal_worker_uses_the_execution_state_at_delivery() {
        let executing = AtomicBool::new(true);
        let pending = AtomicBool::new(false);
        classify(&pending, &executing);
        executing.store(false, Ordering::Release);
        assert!(!pending.swap(false, Ordering::AcqRel));

        classify(&pending, &executing);
        executing.store(true, Ordering::Release);
        classify(&pending, &executing);
        assert!(pending.swap(false, Ordering::AcqRel));
        assert!(!pending.load(Ordering::Acquire));
    }
}
