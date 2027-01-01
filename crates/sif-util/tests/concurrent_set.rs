use std::sync::atomic::{AtomicBool, Ordering};

use sif_util::ConcurrentSet;

#[test]
fn concurrent_set() {
    let set = ConcurrentSet::new();
    std::thread::scope(|scope| {
        for i in 0..8 {
            let set = &set;
            scope.spawn(move || {
                set.add(i);
                set.add(i);
                if i % 2 == 0 {
                    set.remove(&i);
                }
            });
        }
    });
    let mut seen = Vec::new();
    set.for_each(|&i| seen.push(i));
    seen.sort_unstable();
    assert_eq!(seen, [1, 3, 5, 7]);
}

#[test]
fn atomic_bool() {
    // The Go wrapper is replaced by the standard library atomic.
    assert!(AtomicBool::new(true).load(Ordering::SeqCst));
    assert!(!AtomicBool::new(false).load(Ordering::SeqCst));

    let flag = AtomicBool::new(true);
    let set = |value| {
        flag.store(value, Ordering::SeqCst);
        value
    };
    assert!(!set(false));
    assert!(!flag.load(Ordering::SeqCst));
}
