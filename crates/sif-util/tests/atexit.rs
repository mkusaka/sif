use sif_util::AtExit;
use std::sync::mpsc::channel;

#[test]
fn at_exit() {
    let (tx, rx) = channel();
    let mut exit = AtExit::new();
    for n in 0..4 {
        let tx = tx.clone();
        exit.at_exit(move || tx.send(n).unwrap());
    }
    exit.run_at_exit_funcs();
    let mut called: Vec<_> = rx.try_iter().collect();
    assert_eq!(called, [3, 2, 1, 0]);

    exit.run_at_exit_funcs();
    called.extend(rx.try_iter());
    assert_eq!(called, [3, 2, 1, 0]);
}
