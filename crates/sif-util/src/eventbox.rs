use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Condvar, Mutex};
use std::time::Instant;

/// Implemented by an enum carrying event payloads. Keys sort in the order in
/// which events should be processed, and identify events that replace one another.
pub trait Event {
    type Key: Copy + Ord;

    fn key(&self) -> Self::Key;
}

/// Pending events, in key order. `clear` or remove entries inside `wait`.
pub type Events<E> = BTreeMap<<E as Event>::Key, E>;

struct State<E: Event> {
    events: Events<E>,
    ignored: BTreeSet<E::Key>,
    broadcast: u64,
}

/// A coalescing event queue: only the latest payload of each key is pending.
pub struct EventBox<E: Event> {
    state: Mutex<State<E>>,
    ready: Condvar,
}

impl<E: Event> Default for EventBox<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Event> EventBox<E> {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                events: BTreeMap::new(),
                ignored: BTreeSet::new(),
                broadcast: 0,
            }),
            ready: Condvar::new(),
        }
    }

    /// If empty, wait for a watched event to be set. Run the callback under the
    /// lock. Another waiter may have cleared the events after a broadcast.
    pub fn wait<R>(&self, callback: impl FnOnce(&mut Events<E>) -> R) -> R {
        let mut state = self.state.lock().unwrap();
        if state.events.is_empty() {
            // Ignore spurious wakeups without requiring the queue to still be
            // nonempty by the time this waiter acquires the lock again.
            let broadcast = state.broadcast;
            state = self
                .ready
                .wait_while(state, |s| s.broadcast == broadcast)
                .unwrap();
        }
        callback(&mut state.events)
    }

    /// Leave events queued while coalescing, unless a watched event makes
    /// `urgent` true. The predicate also sees events already pending on entry.
    pub fn coalesce_until(&self, deadline: Instant, urgent: impl Fn(&Events<E>) -> bool) {
        let state = self.state.lock().unwrap();
        drop(
            self.ready
                .wait_timeout_while(
                    state,
                    deadline.saturating_duration_since(Instant::now()),
                    |s| !urgent(&s.events),
                )
                .unwrap(),
        );
    }

    pub fn set(&self, event: E) {
        self.insert(&mut self.state.lock().unwrap(), event);
    }

    /// Publish a batch without allowing a waiter to take a partial batch.
    pub fn set_many(&self, events: impl IntoIterator<Item = E>) {
        let mut state = self.state.lock().unwrap();
        for event in events {
            self.insert(&mut state, event);
        }
    }

    /// Atomically replace a pending event. Ownership of the old payload passes
    /// to the callback so it can move fields into the new event without cloning.
    pub fn update(&self, key: E::Key, update: impl FnOnce(Option<E>) -> E) {
        let mut state = self.state.lock().unwrap();
        let event = update(state.events.remove(&key));
        assert!(event.key() == key, "update changed the event key");
        self.insert(&mut state, event);
    }

    /// Skip this update if the event box is busy.
    pub fn try_set(&self, event: E) -> bool {
        let state = self.state.try_lock();
        match state {
            Ok(mut state) => {
                self.insert(&mut state, event);
                true
            }
            Err(std::sync::TryLockError::WouldBlock) => false,
            Err(std::sync::TryLockError::Poisoned(err)) => panic!("{err}"),
        }
    }

    fn insert(&self, state: &mut State<E>, event: E) {
        let key = event.key();
        state.events.insert(key, event);
        if !state.ignored.contains(&key) {
            state.broadcast = state.broadcast.wrapping_add(1);
            self.ready.notify_all();
        }
    }

    pub fn peek(&self, key: E::Key) -> bool {
        self.state.lock().unwrap().events.contains_key(&key)
    }

    /// Resume broadcasts for these keys. This does not broadcast retroactively.
    pub fn watch(&self, keys: impl IntoIterator<Item = E::Key>) {
        let mut state = self.state.lock().unwrap();
        for key in keys {
            state.ignored.remove(&key);
        }
    }

    /// Continue recording these event keys, but do not wake waiters on set.
    pub fn unwatch(&self, keys: impl IntoIterator<Item = E::Key>) {
        self.state.lock().unwrap().ignored.extend(keys);
    }

    // Unused by sif: fzf waits here for the reader in filter mode, while sif reads on the calling
    // thread. Kept for the Go test of the reader.
    /// Wait for a key without consuming it or clearing any other events.
    pub fn wait_for(&self, key: E::Key) {
        while !self.wait(|events| events.contains_key(&key)) {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Message(u8);

    impl Event for Message {
        type Key = u8;
        fn key(&self) -> Self::Key {
            self.0
        }
    }

    #[test]
    fn empty_queue_waits_for_a_broadcast() {
        for wait_for_key in [false, true] {
            let queue = Arc::new(EventBox::new());
            let (enter, entering) = mpsc::sync_channel(0);
            let (done, completed) = mpsc::channel();
            let consumer = Arc::clone(&queue);
            // Do not let a broken waiter hang the test process on timeout.
            let worker = std::thread::spawn(move || {
                enter.send(()).unwrap();
                let saw_key = if wait_for_key {
                    consumer.wait_for(3);
                    consumer.peek(3)
                } else {
                    consumer.wait(|pending| pending.remove(&3)) == Some(Message(3))
                };
                let _ = done.send(saw_key);
            });
            entering.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(
                completed.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            queue.set(Message(3));
            assert!(completed.recv_timeout(Duration::from_secs(3)).unwrap());
            worker.join().unwrap();
        }
    }

    #[test]
    fn coalescing_keeps_pending_events_and_wakes_for_urgent_work() {
        let queue = Arc::new(EventBox::new());
        queue.set(Message(1));
        let (checked, checking) = mpsc::sync_channel(0);
        let (done, completed) = mpsc::channel();
        let consumer = Arc::clone(&queue);
        let worker = std::thread::spawn(move || {
            let first = std::cell::Cell::new(true);
            consumer.coalesce_until(Instant::now() + Duration::from_secs(10), |events| {
                if first.replace(false) {
                    checked.send(()).unwrap();
                }
                events.contains_key(&3)
            });
            let _ = done.send(consumer.wait(std::mem::take));
        });
        checking.recv_timeout(Duration::from_secs(3)).unwrap();
        queue.set(Message(2));
        assert_eq!(
            completed.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        queue.set(Message(3));
        let events = completed.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(
            events.into_values().collect::<Vec<_>>(),
            [Message(1), Message(2), Message(3)]
        );
        worker.join().unwrap();
    }

    #[test]
    fn coalescing_handles_an_elapsed_deadline_and_pending_urgent_work() {
        let queue = EventBox::new();
        queue.set(Message(3));
        queue.coalesce_until(Instant::now(), |_| false);
        queue.coalesce_until(Instant::now() + Duration::from_secs(3), |events| {
            events.contains_key(&3)
        });
        assert_eq!(queue.wait(|events| events.remove(&3)), Some(Message(3)));
    }

    #[test]
    fn unwatch_records_without_broadcasting() {
        let queue = EventBox::new();
        queue.unwatch([2]);
        queue.set(Message(2));
        let generation = |q: &EventBox<Message>| q.state.lock().unwrap().broadcast;
        assert_eq!(generation(&queue), 0);
        assert!(queue.peek(2));
        queue.set(Message(1));
        assert_eq!(generation(&queue), 1);
        queue.watch([2]);
        assert_eq!(generation(&queue), 1);
        queue.set(Message(2));
        assert_eq!(generation(&queue), 2);
    }

    #[test]
    fn a_batch_publishes_every_event() {
        let queue = EventBox::new();
        queue.set_many([Message(1), Message(4)]);
        assert!(queue.peek(1) && queue.peek(4));
    }
}
