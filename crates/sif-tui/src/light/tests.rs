use super::*;
use std::os::{fd::OwnedFd, unix::net::UnixStream};

/// Longer than the real default, in the same proportion to the pauses in the tests, so that a busy
/// machine doesn't turn a pause into a timeout.
pub(super) const TEST_ESC_DELAY: i32 = 5 * super::input::DEFAULT_ESC_DELAY;

pub(super) fn terminal(mouse: bool, fullscreen: bool) -> (LightRenderer, LightInput, UnixStream) {
    let (tty, peer) = UnixStream::pair().unwrap();
    let (r, mut input) = LightRenderer::with_output(
        File::from(OwnedFd::from(tty)),
        Box::new(io::sink()),
        EMPTY_THEME,
        Palette::default(),
        mouse,
        8,
        false,
        fullscreen,
        Box::new(|h| h),
    );
    input.esc_delay = TEST_ESC_DELAY;
    (r, input, peer)
}

#[derive(Clone, Default)]
pub(super) struct Capture(Arc<Mutex<Vec<u8>>>);
impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Capture {
    pub(super) fn attach(r: &LightRenderer) -> Self {
        let capture = Self::default();
        r.shared.output.lock().unwrap().as_mut().unwrap().writer = Box::new(capture.clone());
        capture
    }
    pub(super) fn written(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[test]
fn hyperlink_payload_is_byte_exact() {
    let (mut renderer, _, _) = terminal(false, true);
    let mut window = renderer.new_window(
        0,
        0,
        40,
        4,
        WindowType::List,
        make_border_style(BorderShape::None, true),
        false,
    );
    renderer.queued.clear();
    window.link_begin(&mut renderer, b"https://example.org/\xff", b"id=\xfe");
    window.link_end(&mut renderer);
    assert_eq!(
        renderer.queued,
        b"\x1b]8;id=\xfe;https://example.org/\xff\x1b\\\x1b]8;;\x1b\\"
    );
}

#[test]
fn light_renderer_sgr_deduplication() {
    let (mut r, _, _) = terminal(false, true);
    r.dimensions.set((80, 24));
    r.theme.list_fg = ColorAttr::plain(Color::DEFAULT);
    r.theme.list_bg = ColorAttr::plain(Color::DEFAULT);
    let capture = Capture::attach(&r);
    let mut w = r.new_window(
        0,
        0,
        40,
        4,
        WindowType::List,
        make_border_style(BorderShape::None, true),
        false,
    );
    r.queued.clear();
    let red = ColorPair::new(Color(196), Color::DEFAULT, Attr::REGULAR);
    let blue = ColorPair::new(Color(21), Color::DEFAULT, Attr::REGULAR);
    w.move_to(&mut r, 0, 0);
    w.cprint(&mut r, red, b"ab");
    w.cprint(&mut r, red, b"cd");
    w.cprint(&mut r, blue, b"ef");
    w.print(&mut r, b"gh");
    w.print(&mut r, b"ij");
    w.move_to(&mut r, 1, 2);
    w.cprint(&mut r, red, b"kl");
    r.invalidate_sgr();
    w.cprint(&mut r, red, b"mn");
    r.flush();
    assert_eq!(
        capture.written(),
        concat!(
            "\x1b[?2026h\x1b[?7l\x1b[?25l",
            "\r",
            "\x1b[;38;5;196mab",
            "cd",
            "\x1b[;38;5;21mef",
            "\x1b[0mgh",
            "ij",
            "\x1b[1B\x1b[3G",
            "\x1b[;38;5;196mkl",
            "\x1b[;38;5;196mmn",
            "\x1b[0m",
            "\x1b[?25h\x1b[?7h\x1b[?2026l",
        )
    );
}

#[test]
fn clear_to_margin_only_on_the_alternate_screen_with_default_background() {
    for (alt_screen, width, bg, use_el) in [
        (true, 80, Color::DEFAULT, true),
        (true, 40, Color::DEFAULT, false),
        (true, 80, Color(21), false),
        (false, 80, Color::DEFAULT, false),
    ] {
        let (mut r, _, _) = terminal(false, alt_screen);
        r.dimensions.set((80, 24));
        r.alt_screen = alt_screen;
        r.theme.list_bg = ColorAttr::plain(bg);
        let mut w = r.new_window(
            0,
            0,
            width,
            4,
            WindowType::List,
            make_border_style(BorderShape::None, true),
            false,
        );
        r.queued.clear();
        w.move_and_clear(&mut r, 2, 3);
        assert_eq!((r.y, r.x), (2, 3));
        assert_eq!(r.queued.ends_with(b"\x1b[K"), use_el);
        assert_eq!(
            r.queued.iter().filter(|&&b| b == b' ').count(),
            if use_el { 0 } else { (width - 3) as usize },
        );
    }
}

#[test]
fn preview_fill_tracks_rows_across_chunks_and_respects_the_bottom_edge() {
    use crate::FillReturn::{Continue, NextLine, Suspend};

    for (height, chunks) in [
        (
            4,
            &[
                ("a", Continue, (0, 1)),
                ("bc", NextLine, (1, 0)),
                ("defg", Continue, (2, 2)),
                ("\nh", Continue, (3, 1)),
                ("ij", Suspend, (3, 3)),
                ("\u{301}", Suspend, (3, 3)),
            ][..],
        ),
        (1, &[("a\nb", Suspend, (0, 1))][..]),
    ] {
        let (mut r, _, _) = terminal(false, true);
        r.dimensions.set((80, 24));
        let mut w = r.new_window(
            0,
            0,
            3,
            height,
            WindowType::Preview,
            make_border_style(BorderShape::None, true),
            false,
        );
        w.set_wrap_sign(">".into(), 1);
        for &(text, status, cursor) in chunks {
            r.queued.clear();
            assert_eq!(w.fill(&mut r, text.as_bytes()), status, "{text:?}");
            assert_eq!((w.y(), w.x()), cursor, "{text:?}");
            if text == "defg" {
                assert!(memchr::memmem::find(&r.queued, b"def").is_some());
                assert!(memchr::memmem::find(&r.queued, b"\x1b[2m>").is_some());
                assert!(r.queued.ends_with(b"g"));
            } else if text == "a\nb" {
                assert!(r.queued.ends_with(b"a"));
            } else if text == "\u{301}" {
                // Once the bottom row is full, don't draw even a zero-column chunk.
                assert!(memchr::memmem::find(&r.queued, text.as_bytes()).is_none());
            }
        }
    }
}

#[test]
fn preview_fill_truncates_an_oversize_continuation_sign() {
    for (width, display_sign) in [(4, ">>>"), (3, ">>>>"), (2, ">>>>")] {
        let (mut r, _, _) = terminal(false, true);
        r.dimensions.set((80, 24));
        let mut w = r.new_window(
            0,
            0,
            3,
            4,
            WindowType::Preview,
            make_border_style(BorderShape::None, true),
            false,
        );
        // The caller supplies the sign's layout width. The text is truncated only
        // when that width exceeds the window, as with a preview resized narrower.
        w.set_wrap_sign(">>>>".into(), width);
        r.queued.clear();
        w.fill(&mut r, b"abcd");
        let painted = r
            .queued
            .windows(4)
            .position(|bytes| bytes == b"\x1b[2m")
            .unwrap()
            + 4;
        let sign_end = r.queued[painted..]
            .iter()
            .position(|&byte| byte != b'>')
            .unwrap()
            + painted;
        assert_eq!(&r.queued[painted..sign_end], display_sign.as_bytes());
    }
}

#[test]
fn light_renderer_zoom() {
    let (mut r, _, _) = terminal(false, false);
    r.clear_on_exit = true;
    r.max_height_fn = Box::new(|_| 5);
    r.shared.offset.lock().unwrap().row = 10;
    let capture = Capture::attach(&r);
    r.y = 3;
    r.zoom(true);
    assert_eq!((r.zoomed, r.y, r.max_height(30), r.top()), (true, 0, 30, 0));
    r.flush();
    r.zoom(true);
    r.zoom(false);
    let stale = r.shared.offset.lock().unwrap().stale;
    assert_eq!(
        (r.zoomed, r.y, r.max_height(30), r.top(), stale),
        (false, 0, 5, 10, true)
    );
    let frame = |body| format!("\x1b[?2026h\x1b[?7l\x1b[?25l{body}\x1b[?25h\x1b[?7h\x1b[?2026l");
    assert_eq!(
        capture.written(),
        frame("\x1b[3A\r\x1b[0m") + "\x1b[?1049h" + &frame("\x1b[H") + "\x1b[?1049l"
    );
}

/// Compare the renderer-owned portions of the Go binary's PTY session:
/// startup queries, reserving a six-line region, and cleanup from row five.
#[test]
fn pty_startup_and_close_match_go() {
    struct ReplyingPty {
        capture: Capture,
        master: File,
    }
    impl Write for ReplyingPty {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if memchr::memmem::find(bytes, b"\x1b[6n").is_some() {
                self.master.write_all(
                    if memchr::memmem::find(bytes, b"\x1b[?2004$p").is_some() {
                        b"\x1b[5;1R\x1b[?2004;2$y\x1b[5;1R"
                    } else {
                        b"\x1b[5;1R"
                    },
                )?;
            }
            self.capture.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (mut master, slave) = unix::open_test_pty(24, 80).unwrap();
    let inspector = slave.try_clone().unwrap();
    let orig = unix::termios(inspector.as_raw_fd()).unwrap();
    let capture = Capture::default();
    let (mut r, mut input) = LightRenderer::with_output(
        slave,
        Box::new(ReplyingPty {
            capture: capture.clone(),
            master: master.try_clone().unwrap(),
        }),
        EMPTY_THEME,
        Palette::default(),
        false,
        8,
        true,
        false,
        Box::new(|_| 6),
    );
    r.init(&mut input).unwrap();
    let startup = if std::env::var("TERM_PROGRAM").as_deref() == Ok("Apple_Terminal") {
        "\x1b[6n"
    } else {
        "\x1b[6n\x1b[?2004$p\x1b[6n"
    };
    assert_eq!(
        capture.written(),
        format!("\x1b[?2026h\x1b[?7l\x1b[?25l{startup}\x1b[0m\x1b[?25h\x1b[?7h\x1b[?2026l")
    );
    assert_eq!((r.max_x(), r.max_y()), (80, 6));
    let raw = unix::termios(inspector.as_raw_fd()).unwrap();
    assert_eq!(raw.c_lflag & (libc::ICANON | libc::ISIG | libc::ECHO), 0);
    r.move_to(5, 2);
    r.refresh_windows(&[]);
    assert!(
        capture
            .written()
            .contains("\x1b[J\n\n\n\n\n\x1b[5A\x1b[G\x1b[?2004h\x1b[K")
    );
    master.write_all(b"\x03").unwrap();
    assert_eq!(input.get_char(false), EventType::CtrlC.as_event());
    r.close();
    assert!(capture.written().ends_with(
        "\x1b[?2026h\x1b[?7l\x1b[?25l\x1b[5A\r\x1b[J\x1b[?2004l\x1b[?25h\x1b[?7h\x1b[?2026l"
    ));
    let restored = unix::termios(inspector.as_raw_fd()).unwrap();
    // Darwin sets PENDIN when switching back to canonical mode. It is a
    // kernel-managed flag and clears when the next input is processed.
    #[cfg(target_os = "macos")]
    let local = |flags| flags & !libc::PENDIN;
    #[cfg(not(target_os = "macos"))]
    let local = |flags| flags;
    assert_eq!(
        (
            restored.c_iflag,
            restored.c_oflag,
            restored.c_cflag,
            local(restored.c_lflag),
            restored.c_cc
        ),
        (
            orig.c_iflag,
            orig.c_oflag,
            orig.c_cflag,
            local(orig.c_lflag),
            orig.c_cc
        )
    );
}

#[test]
fn print_cleanses_escape_bytes_before_decoding() {
    let (mut r, _, _) = terminal(false, true);
    let mut w = r.new_window(
        0,
        0,
        40,
        4,
        WindowType::Base,
        make_border_style(BorderShape::None, true),
        false,
    );
    w.print(&mut r, b"\xc3\x1b\xa9\xff\r\n");
    assert_eq!(
        r.queued,
        "\x1b[0mé\x1b[2m␍\x1b[0m\x1b[2m␊\x1b[0m".as_bytes()
    );
}
