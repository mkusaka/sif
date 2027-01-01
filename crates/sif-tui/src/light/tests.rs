use super::*;
use std::os::{fd::OwnedFd, unix::net::UnixStream};

pub(super) fn terminal(mouse: bool, fullscreen: bool) -> (LightRenderer, LightInput, UnixStream) {
    let (tty, peer) = UnixStream::pair().unwrap();
    let (r, input) = LightRenderer::with_output(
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
fn light_renderer_sgr_deduplication() {
    let (mut r, _, _) = terminal(false, true);
    r.width = 80;
    r.height = 24;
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
