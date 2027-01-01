use std::sync::mpsc::sync_channel;
use std::time::Duration;

use sif_util::{Event, EventBox};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Key {
    ReadNew,
    ReadFin,
    SearchNew,
    SearchProgress,
    SearchFin,
}

#[derive(Debug, PartialEq)]
enum TestEvent {
    ReadNew(i32),
    ReadFin,
    SearchNew(i32),
    SearchProgress(i32),
    SearchFin(i32),
}

impl Event for TestEvent {
    type Key = Key;

    fn key(&self) -> Key {
        match self {
            Self::ReadNew(_) => Key::ReadNew,
            Self::ReadFin => Key::ReadFin,
            Self::SearchNew(_) => Key::SearchNew,
            Self::SearchProgress(_) => Key::SearchProgress,
            Self::SearchFin(_) => Key::SearchFin,
        }
    }
}

#[test]
fn event_box() {
    use TestEvent::*;
    let eb = EventBox::new();
    std::thread::scope(|scope| {
        let (sent, recv) = sync_channel(0);
        let (ack, confirmed) = sync_channel(0);
        let producer = &eb;
        scope.spawn(move || {
            producer.set(ReadNew(10));
            sent.send(()).unwrap();
            confirmed.recv().unwrap();
            producer.set(SearchNew(10));
            producer.set(SearchNew(15));
            producer.set(SearchNew(20));
            producer.set(SearchProgress(30));
            sent.send(()).unwrap();
            confirmed.recv().unwrap();
            producer.set(SearchFin(40));
            sent.send(()).unwrap();
            confirmed.recv().unwrap();
        });

        let mut count = 0;
        let mut sum = 0;
        let mut looping = true;
        while looping {
            recv.recv_timeout(Duration::from_secs(3)).unwrap();
            // With pending events, wait returns immediately.
            eb.wait(|events| {
                for event in events.values() {
                    match event {
                        ReadNew(val) | SearchNew(val) | SearchProgress(val) | SearchFin(val) => {
                            sum += val;
                            looping = sum < 100;
                        }
                        ReadFin => (),
                    }
                }
                events.clear();
            });
            ack.send(()).unwrap();
            count += 1;
        }
        assert_eq!(count, 3);
        assert_eq!(sum, 100);
    });
}

#[test]
fn update_try_set_and_order() {
    use TestEvent::*;
    let eb = EventBox::new();
    eb.update(Key::SearchNew, |prev| {
        assert_eq!(prev, None);
        SearchNew(2)
    });
    eb.update(Key::SearchNew, |prev| {
        assert_eq!(prev, Some(SearchNew(2)));
        SearchNew(3)
    });
    assert!(eb.try_set(ReadFin));
    assert!(eb.peek(Key::SearchNew));
    eb.wait(|events| {
        assert!(!eb.try_set(SearchFin(4)));
        assert!(events.values().eq([&ReadFin, &SearchNew(3)]));
        events.clear();
    });
    assert!(!eb.peek(Key::ReadFin));
    assert!(!eb.peek(Key::SearchFin));
}

#[test]
fn wait_for_leaves_pending_events() {
    let eb = EventBox::new();
    eb.unwatch([Key::ReadNew]);
    eb.set(TestEvent::ReadNew(1));
    // An ignored event still counts as pending even before being watched.
    eb.wait_for(Key::ReadNew);
    assert!(eb.peek(Key::ReadNew));
    eb.watch([Key::ReadNew]);
    std::thread::scope(|scope| {
        scope.spawn(|| eb.set(TestEvent::ReadFin));
        eb.wait_for(Key::ReadFin);
    });
    assert!(eb.peek(Key::ReadNew));
    assert!(eb.peek(Key::ReadFin));
}
