use super::super::tests::{Capture, TEST_ESC_DELAY, terminal};
use super::*;
use std::net::Shutdown;
use std::sync::mpsc;
use std::thread;

#[test]
fn query_startup() {
    for (name, replies, row, col, paste, erase) in [
        (
            "mode already set",
            "\x1b[5;10R\x1b[?2004;1$y\x1b[5;10R",
            4,
            9,
            Some(true),
            0,
        ),
        (
            "mode reset",
            "\x1b[5;10R\x1b[?2004;2$y\x1b[5;10R",
            4,
            9,
            Some(false),
            0,
        ),
        (
            "mode not recognized",
            "\x1b[5;10R\x1b[?2004;0$y\x1b[5;10R",
            4,
            9,
            None,
            0,
        ),
        ("query ignored", "\x1b[5;10R\x1b[5;10R", 4, 9, None, 0),
        ("query echoed", "\x1b[5;10R\x1b[5;11R", 4, 9, None, 1),
        ("longer echo", "\x1b[5;10R\x1b[5;13R", 4, 9, None, 3),
        ("echo wrapped", "\x1b[5;80R\x1b[6;1R", 4, 79, None, 0),
        ("no reply at all", "", -1, -1, None, 0),
    ] {
        let (mut r, mut input, mut peer) = terminal(false, false);
        let capture = Capture::attach(&r);
        peer.write_all(replies.as_bytes()).unwrap();
        assert_eq!(
            r.query_startup_for(&mut input, false),
            (row, col, paste),
            "{name}"
        );
        let out = capture.written();
        assert_eq!(out.matches("\x08 \x08").count(), erase, "{name}: {out:?}");
        assert!(
            out.contains("\x1b[6n\x1b[?2004$p\x1b[6n"),
            "{name}: {out:?}"
        );
    }
}

#[test]
fn query_startup_terminal_app() {
    let (mut r, mut input, mut peer) = terminal(false, false);
    let capture = Capture::attach(&r);
    peer.write_all(b"\x1b[5;10R").unwrap();
    assert_eq!(r.query_startup_for(&mut input, true), (4, 9, None));
    let out = capture.written();
    assert_eq!(out.matches("\x1b[6n").count(), 1, "{out:?}");
    assert!(!out.contains("\x1b[?2004$p"), "{out:?}");
}

#[test]
fn late_key_after_unfinished_sequence() {
    let (_, mut input, mut peer) = terminal(false, false);
    peer.write_all(b"\x1b[12").unwrap();
    let sender = thread::spawn(move || {
        let delay = Duration::from_millis((2 * TEST_ESC_DELAY) as u64);
        thread::sleep(delay);
        peer.write_all(b"x").unwrap();
        thread::sleep(delay);
        let _ = peer.write_all(b"y");
    });
    let event = (0..3)
        .map(|_| input.get_char(false))
        .find(|event| event.event_type == Rune);
    assert_eq!(event.expect("the late key was dropped").char, 'x');
    sender.join().unwrap();
}

#[test]
fn late_completion_of_alt_prefixed_sequence() {
    let (_, mut input, mut peer) = terminal(false, false);
    peer.write_all(b"\x1b\x1b[1;").unwrap();
    let sender = thread::spawn(move || {
        thread::sleep(Duration::from_millis((2 * TEST_ESC_DELAY) as u64));
        peer.write_all(b"5A").unwrap();
    });
    assert_eq!(input.get_char(false), CtrlUp.as_event());
    sender.join().unwrap();
}

#[test]
fn get_char_read_error() {
    // Reading a write-only descriptor yields an error without invalidating a
    // descriptor that Rust still owns.
    let tty = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/null")
        .unwrap();
    let capture = Capture::default();
    let (_r, mut input) = LightRenderer::with_output(
        tty,
        Box::new(capture.clone()),
        EMPTY_THEME,
        Palette::default(),
        false,
        8,
        false,
        false,
        Box::new(|h| h),
    );
    expect_events(&mut input, &[Fatal.as_event()]);
    assert_eq!(capture.written(), "", "input reader wrote to the terminal");
}

#[test]
fn second_chance_read_error() {
    let (_, mut input, mut peer) = terminal(false, false);
    peer.write_all(b"x\x1b[12").unwrap();
    drop(peer);
    expect_events(&mut input, &[key('x'), Fatal.as_event()]);
}

struct CallingFd {
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl CallingFd {
    fn start(shared: Arc<Shared>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let stop = stop.clone();
            thread::spawn(move || {
                while !stop.load(Relaxed) {
                    // Unlike Go's File.Fd, AsRawFd doesn't change blocking mode.
                    std::hint::black_box(shared.tty.as_raw_fd());
                    thread::yield_now();
                }
            })
        };
        Self {
            stop,
            worker: Some(worker),
        }
    }
}
impl Drop for CallingFd {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.worker.take().unwrap().join().unwrap();
    }
}

struct Terminal {
    r: LightRenderer,
    input: LightInput,
    worker: thread::JoinHandle<String>,
}
impl Terminal {
    fn answering(typed: &str, answers: &[&str]) -> Self {
        Self::answering_with(typed, false, answers, |_, _| {})
    }
    fn answering_with<T: Send + 'static>(
        typed: &str,
        fullscreen: bool,
        answers: &[&str],
        on_query: impl FnOnce(&Arc<Shared>, &UnixStream) -> T + Send + 'static,
    ) -> Self {
        let (r, input, mut peer) = terminal(true, fullscreen);
        let (mut reader, writer) = UnixStream::pair().unwrap();
        r.shared.output.lock().unwrap().as_mut().unwrap().writer = Box::new(writer);
        r.shared.offset.lock().unwrap().stale = true;
        peer.write_all(typed.as_bytes()).unwrap();
        let answers: Vec<_> = answers.iter().map(|&answer| answer.to_owned()).collect();
        let shared = Arc::clone(&r.shared);
        let worker = thread::spawn(move || {
            let mut output = Vec::new();
            let mut buf = [0; 4096];
            let mut on_query = Some(on_query);
            let mut guard = None;
            loop {
                let n = reader.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                output.extend_from_slice(&buf[..n]);
                if on_query.is_some() && memchr::memmem::find(&output, b"\x1b[6n").is_some() {
                    guard = Some(on_query.take().unwrap()(&shared, &peer));
                    for (i, answer) in answers.iter().enumerate() {
                        if i > 0 {
                            thread::sleep(Duration::from_millis((TEST_ESC_DELAY / 2) as u64));
                        }
                        peer.write_all(answer.as_bytes()).unwrap();
                    }
                }
            }
            drop(guard);
            String::from_utf8(output).unwrap()
        });
        Self { r, input, worker }
    }
    fn written(self) -> String {
        self.r.shared.output.lock().unwrap().take();
        self.worker.join().unwrap()
    }
    fn flushed_at(&self, y: i32, x: i32) {
        let mut output = self.r.shared.output.lock().unwrap();
        let out = output.as_mut().unwrap();
        (out.y, out.x) = (y, x);
    }
    fn expect(&mut self, events: &[Event]) {
        expect_events(&mut self.input, events);
    }
    fn stale(&self) -> bool {
        self.r.shared.offset.lock().unwrap().stale
    }
    fn mouse_enabled(&self) -> bool {
        self.r.shared.mouse.load(Relaxed)
    }
}
fn at_row(y: i32) -> Event {
    Event {
        mouse_event: Some(MouseEvent {
            y,
            ..MouseEvent::default()
        }),
        ..Mouse.as_event()
    }
}
fn expect_events(input: &mut LightInput, want: &[Event]) {
    for (i, expected) in want.iter().enumerate() {
        let event = input.get_char(false);
        assert_eq!(event.comparable(), expected.comparable(), "event {i}");
        if let Some(mouse) = expected.mouse_event {
            assert_eq!(
                event.mouse_event.expect("expected mouse event").y,
                mouse.y,
                "event {i}"
            );
        }
    }
}

#[test]
fn mouse_offset_requery() {
    let press = "\x1b[<0;3;28M";
    let mut t = Terminal::answering(&format!("{press}a"), &["b\x1b[1;2Rc\x1b[20;1Rd"]);
    t.r.shared.offset.lock().unwrap().row = 24;
    t.flushed_at(2, 5);
    t.expect(&[
        at_row(27 - (20 - 1 - 2)),
        key('a'),
        key('b'),
        Invalid.as_event(),
        key('c'),
        key('d'),
    ]);
    assert!(!t.stale() && t.mouse_enabled());
    t.input.buffer.extend_from_slice(press.as_bytes());
    t.expect(&[at_row(10)]);
    let out = t.written();
    assert_eq!(out.matches("\x1b[6n").count(), 1, "{out:?}");
    assert!(out.contains("\x1b[G\x1b[6n\x1b[6G"), "{out:?}");
}

#[test]
fn mouse_offset_no_reply() {
    let mut t = Terminal::answering("\x1b[<0;3;28Mx", &[]);
    t.expect(&[Invalid.as_event(), key('x')]);
    assert!(!t.mouse_enabled());
    let out = t.written();
    assert!(out.contains("\x1b[?1000l"), "{out:?}");
}

#[test]
fn mouse_offset_above_screen() {
    let mut t = Terminal::answering("\x1b[<0;3;5Mx", &["\x1b[5;1R"]);
    t.flushed_at(15, 0);
    t.expect(&[Invalid.as_event(), key('x')]);
    assert!(t.mouse_enabled() && t.stale());
    let out = t.written();
    assert!(!out.contains("\x1b[?1000l"), "{out:?}");
}

#[test]
fn mouse_offset_handed_over() {
    let mut t = Terminal::answering("\x1b[<0;3;28Mx", &["\x1b[20;1R"]);
    t.r.hand_over(true);
    t.expect(&[Invalid.as_event(), key('x')]);
    let out = t.written();
    assert!(!out.contains("\x1b[6n"), "{out:?}");
}

#[test]
fn resume_without_pause() {
    let mut t = Terminal::answering_with("", true, &[], |_, _| {});
    t.r.pause(true);
    t.r.resume(true, true);
    t.r.resume(true, true);
    let out = t.written();
    assert_eq!(out.matches("\x1b[?1049h").count(), 1, "{out:?}");
}

#[test]
fn suspend_during_pause() {
    let mut t = Terminal::answering_with("", true, &[], |_, _| {});
    t.r.pause(false);
    t.r.pause(true);
    t.r.resume(false, false);
    t.r.resume(true, true);
    let out = t.written();
    assert!(
        out.rfind("\x1b[?1049h") >= out.rfind("\x1b[?1049l"),
        "{out:?}"
    );
}

#[test]
fn mouse_offset_fullscreen() {
    let mut t = Terminal::answering_with("\x1b[<0;3;28M", true, &[], |_, _| {});
    t.expect(&[at_row(27)]);
    let out = t.written();
    assert!(!out.contains("\x1b[6n"), "{out:?}");
}

#[test]
fn mouse_offset_eof() {
    let t = Terminal::answering_with("\x1b[<0;3;28M", false, &[], |_, peer| {
        peer.shutdown(Shutdown::Write).unwrap()
    });
    let (tx, rx) = mpsc::channel();
    let mut input = t.input;
    let worker = thread::spawn(move || tx.send(input.get_char(false)).unwrap());
    assert_eq!(
        rx.recv_timeout(2 * QUERY_TIMEOUT)
            .expect("query did not end after EOF")
            .event_type,
        Invalid
    );
    worker.join().unwrap();
    t.r.shared.output.lock().unwrap().take();
    t.worker.join().unwrap();
}

#[test]
fn mouse_offset_split_key_after_reply() {
    let mut t = Terminal::answering("\x1b[<0;3;28M", &["\x1b[20;1R\x1b", "[A"]);
    t.flushed_at(2, 0);
    t.expect(&[at_row(10), Up.as_event()]);
    t.written();
}

#[test]
fn mouse_offset_ctrl_space_before_reply() {
    let mut t = Terminal::answering("\x1b[<0;3;28M", &["a\x00\x1b[20;1Rb"]);
    t.flushed_at(2, 0);
    t.expect(&[at_row(10), key('a'), CtrlSpace.as_event(), key('b')]);
    t.written();
}

#[test]
fn mouse_offset_stale_on_refresh() {
    let mut t = Terminal::answering("", &[]);
    t.r.shared.offset.lock().unwrap().stale = false;
    t.r.refresh();
    assert!(t.stale(), "offset not marked stale");
    t.written();
}

#[test]
fn mouse_offset_redraw_during_query() {
    // Run Refresh on the output half before the simulated terminal answers.
    let (query, querying) = mpsc::sync_channel(0);
    let (redrawn, ack) = mpsc::sync_channel(0);
    let t = Terminal::answering_with("\x1b[<0;3;28M", false, &["\x1b[20;1R"], move |_, _| {
        query.send(()).unwrap();
        ack.recv().unwrap();
    });
    let Terminal {
        mut r,
        mut input,
        worker,
    } = t;
    thread::scope(|scope| {
        let event = scope.spawn(|| expect_events(&mut input, &[at_row(8)]));
        querying.recv_timeout(QUERY_TIMEOUT).unwrap();
        r.refresh();
        redrawn.send(()).unwrap();
        event.join().unwrap();
    });
    let t = Terminal { r, input, worker };
    assert!(t.stale(), "offset no longer stale");
    t.written();
}

#[test]
fn mouse_offset_read_all_after_reply() {
    let reply = "\x1b[20;1R";
    let filler = "a".repeat(1024 - reply.len() - 1);
    let mut t = Terminal::answering("\x1b[<0;3;28M", &[&format!("{reply}{filler}é")]);
    t.expect(&[at_row(8)]);
    for _ in filler.bytes() {
        t.expect(&[key('a')]);
    }
    t.expect(&[key('é')]);
    t.written();
}

#[test]
fn mouse_offset_fd_from_other_goroutine() {
    let Terminal {
        r,
        mut input,
        worker,
    } = Terminal::answering_with("\x1b[<0;3;28M", false, &["\x1b[20;1R"], |shared, _| {
        CallingFd::start(Arc::clone(shared))
    });
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || tx.send(input.get_char(false)).unwrap());
    assert_eq!(
        rx.recv_timeout(2 * QUERY_TIMEOUT)
            .expect("blocked reading after the reply")
            .event_type,
        Mouse
    );
    reader.join().unwrap();
    r.shared.output.lock().unwrap().take();
    worker.join().unwrap();
}

#[test]
fn get_char_fd_from_other_goroutine() {
    let (r, mut input, mut peer) = terminal(false, false);
    let _fd_caller = CallingFd::start(Arc::clone(&r.shared));
    for key in "abcde".chars() {
        peer.write_all(&[key as u8]).unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            tx.send(input.get_char(false)).unwrap();
            input
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_millis((10 * TEST_ESC_DELAY) as u64))
                .unwrap_or_else(|_| panic!("blocked after reading {key:?}"))
                .char,
            key
        );
        input = worker.join().unwrap();
    }
}

#[test]
fn pause_keeps_queued_frame() {
    let (mut r, _, _peer) = terminal(true, false);
    let capture = Capture::attach(&r);
    r.queued.extend_from_slice(b"frame");
    r.pause(false);
    let out = capture.written();
    assert!(
        !out.contains("frame") && out.contains("\x1b[?1000l"),
        "after pause: {out:?}"
    );
    r.resume(false, false);
    let out = capture.written();
    assert!(out.contains("frame\x1b[?1000h"), "after resume: {out:?}");
}
