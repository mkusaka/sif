//! The light renderer splits into `LightInput` and `LightRenderer`.
//! Windows own geometry and their fill cursor; drawing takes `&mut LightRenderer`.
//! Only the tty writer and its last flushed cursor, the mouse offset, and the
//! terminal handover gate are shared. Startup takes both halves before the
//! input half is moved to the reader thread. Mouse queries write between frames.

mod input;
mod window;

pub use input::{CancelHandle, LightInput};
pub use window::LightWindow;

use crate::{light_unix as unix, tty_out, tui::*, width};
use sif_util::AmbiguousWidth;
use std::cell::Cell;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

pub const DEFAULT_TTY_DEVICE: &str = "/dev/tty";
const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";
const MOUSE_OFF: &[u8] = b"\x1b[?1000l\x1b[?1002l\x1b[?1006l";

struct Output {
    writer: Box<dyn Write + Send>,
    y: i32,
    x: i32,
}

#[derive(Default)]
struct Offset {
    row: i32,
    size: TermSize,
    stale: bool,
    generation: u64,
    zoomed: bool,
}
impl Offset {
    fn invalidate(&mut self) {
        self.stale = true;
        self.generation += 1;
    }
    fn row(&self) -> i32 {
        if self.zoomed { 0 } else { self.row }
    }
}

struct Shared {
    tty: File,
    output: Mutex<Option<Output>>,
    mouse: AtomicBool,
    fullscreen: bool,
    offset: Mutex<Offset>,
    // Held while waiting for a cursor report, to avoid handing it to another program.
    handed_over: Mutex<bool>,
}
impl Shared {
    fn size(&self) -> io::Result<TermSize> {
        unix::size(self.tty.as_raw_fd())
    }
    fn raw_size(&self) -> TermSize {
        self.size().unwrap_or_default()
    }
    fn write_raw(&self, bytes: &[u8]) {
        if let Some(out) = self.output.lock().unwrap().as_mut() {
            let result = sif_util::trace_measure!("write_tty", out.writer.write_all(bytes));
            #[cfg(feature = "profiling")]
            if result.is_ok() {
                sif_util::trace::count("bytes_written", bytes.len());
            }
            let _ = result;
        }
    }
}

pub struct LightRenderer {
    shared: Arc<Shared>,
    theme: ColorTheme,
    palette: Palette,
    clear_on_exit: bool,
    orig_state: Option<libc::termios>,
    dimensions: Cell<(i32, i32)>,
    xoffset: i32,
    tabstop: i32,
    ambiguous: AmbiguousWidth,
    zoomed: bool,
    alt_screen: bool,
    up_one_line: bool,
    queued: Vec<u8>,
    sgr: String,
    y: i32,
    x: i32,
    max_height_fn: HeightFn,
    show_cursor: bool,
    paste_was_set: Option<bool>,
}

/// Construct the two halves. Resolve `theme` and `palette` with `init_theme` first.
pub fn new_light_renderer(
    tty_default: &str,
    tty_in: File,
    theme: ColorTheme,
    palette: Palette,
    mouse: bool,
    tabstop: i32,
    clear_on_exit: bool,
    fullscreen: bool,
    max_height: HeightFn,
) -> (LightRenderer, LightInput) {
    let out: Box<dyn Write + Send> = match tty_out(tty_default) {
        Ok(file) => Box::new(file),
        Err(_) => Box::new(io::stderr()),
    };
    LightRenderer::with_output(
        tty_in,
        out,
        theme,
        palette,
        mouse,
        tabstop,
        clear_on_exit,
        fullscreen,
        max_height,
    )
}

impl LightRenderer {
    /// The resolved theme, including whether embedded ANSI colors are enabled.
    pub fn theme(&self) -> &ColorTheme {
        &self.theme
    }

    /// Set the width policy before creating windows. Defaults to narrow.
    pub fn set_ambiguous_width(&mut self, ambiguous_width: AmbiguousWidth) {
        self.ambiguous = ambiguous_width;
    }

    /// As `new_light_renderer`, with a caller-supplied output stream.
    pub fn with_output(
        tty_in: File,
        out: Box<dyn Write + Send>,
        theme: ColorTheme,
        palette: Palette,
        mouse: bool,
        tabstop: i32,
        clear_on_exit: bool,
        fullscreen: bool,
        max_height_fn: HeightFn,
    ) -> (Self, LightInput) {
        let shared = Arc::new(Shared {
            tty: tty_in,
            output: Mutex::new(Some(Output {
                writer: out,
                x: 0,
                y: 0,
            })),
            mouse: AtomicBool::new(mouse),
            fullscreen,
            offset: Mutex::default(),
            handed_over: Mutex::default(),
        });
        let input = LightInput::new(Arc::clone(&shared));
        let renderer = Self {
            shared,
            theme,
            palette,
            clear_on_exit,
            orig_state: None,
            dimensions: Cell::new((0, 0)),
            xoffset: 0,
            tabstop,
            ambiguous: AmbiguousWidth::Narrow,
            zoomed: false,
            alt_screen: false,
            up_one_line: false,
            queued: Vec::new(),
            sgr: String::new(),
            y: 0,
            x: 0,
            max_height_fn,
            show_cursor: true,
            paste_was_set: None,
        };
        (renderer, input)
    }

    fn text(&mut self, mut bytes: &[u8], reset_code: &str) {
        while !bytes.is_empty() {
            let (c, n) = width::decode(bytes);
            if matches!(c, '\n' | '\r') {
                self.queued.extend_from_slice(DIM.as_bytes());
                self.queued
                    .extend_from_slice(if c == '\r' { "␍" } else { "␊" }.as_bytes());
                self.queued.extend_from_slice(reset_code.as_bytes());
            } else if c == '\x1b' || (c >= ' ' && !matches!(c, '\u{80}'..='\u{9f}' | '\u{fffd}')) {
                self.queued.extend_from_slice(&bytes[..n]);
            }
            bytes = &bytes[n..];
        }
    }

    fn csi(&mut self, code: &str) {
        self.queued.extend_from_slice(b"\x1b[");
        self.queued.extend_from_slice(code.as_bytes());
    }

    // Each sequence resets before setting attributes and fully determines SGR.
    fn set_sgr(&mut self, code: &str) {
        if self.sgr != code {
            self.queued.extend_from_slice(code.as_bytes());
            code.clone_into(&mut self.sgr);
        }
    }
    fn invalidate_sgr(&mut self) {
        self.sgr.clear();
    }

    fn flush(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("flush");
        self.set_sgr(RESET);
        // Use synchronized updates so cooperating terminals apply the whole frame at once.
        if self.show_cursor {
            self.queued.extend_from_slice(b"\x1b[?25h");
        }
        self.queued.extend_from_slice(b"\x1b[?7h\x1b[?2026l");
        const PREFIX: &[u8] = b"\x1b[?2026h\x1b[?7l\x1b[?25l";
        let len = self.queued.len();
        self.queued.resize(len + PREFIX.len(), 0);
        self.queued.copy_within(..len, PREFIX.len());
        self.queued[..PREFIX.len()].copy_from_slice(PREFIX);
        if let Some(out) = self.shared.output.lock().unwrap().as_mut() {
            let result = sif_util::trace_measure!("write_tty", out.writer.write_all(&self.queued));
            #[cfg(feature = "profiling")]
            if result.is_ok() {
                sif_util::trace::count("bytes_written", self.queued.len());
            }
            let _ = result;
            (out.y, out.x) = (self.y, self.x);
        }
        self.queued.clear();
    }

    fn smcup(&mut self) {
        // Entering twice breaks restoration in GNU screen on a late SIGCONT.
        if !self.alt_screen {
            self.flush();
            self.shared.write_raw(b"\x1b[?1049h");
            self.alt_screen = true;
        }
    }
    fn rmcup(&mut self) {
        self.flush();
        self.shared.write_raw(b"\x1b[?1049l");
        self.alt_screen = false;
    }

    fn update_terminal_size(&self) {
        let (width, height) = self.shared.size().map_or_else(
            |_| (env_int("COLUMNS", 80), env_int("LINES", 24)),
            |s| (s.columns, s.lines),
        );
        self.dimensions.set((width, self.max_height(height)));
    }
    fn max_height(&self, height: i32) -> i32 {
        if self.zoomed {
            height
        } else {
            (self.max_height_fn)(height)
        }
    }
    fn make_space(&mut self) {
        self.queued.push(b'\n');
        self.csi("G");
    }
    // Line feeds scroll at the bottom; cursor-down does not.
    fn reserve_height(&mut self) {
        let h = self.max_y();
        if h > 1 {
            self.queued
                .resize(self.queued.len() + (h - 1) as usize, b'\n');
            self.csi(&format!("{}A", h - 1));
        }
        self.csi("G");
        if !self.clear_on_exit {
            self.queued.extend_from_slice(b"\x1b7");
        }
    }
    fn move_to(&mut self, y: i32, x: i32) {
        if self.y < y {
            self.csi(&format!("{}B", y - self.y));
        } else if self.y > y {
            self.csi(&format!("{}A", self.y - y));
        }
        if x == 0 {
            self.queued.push(b'\r');
        } else {
            self.csi(&format!("{}G", x + 1));
        }
        (self.y, self.x) = (y, x);
    }
    fn origin(&mut self) {
        self.move_to(0, 0);
    }
    fn hand_over(&self, handed_over: bool) {
        *self.shared.handed_over.lock().unwrap() = handed_over;
    }
    fn enable_modes(&mut self) {
        if self.shared.mouse.load(Relaxed) {
            self.queued
                .extend_from_slice(b"\x1b[?1000h\x1b[?1002h\x1b[?1006h");
        }
        self.csi("?2004h");
    }
    fn disable_modes(&mut self) {
        if self.shared.mouse.load(Relaxed) {
            self.queued.extend_from_slice(MOUSE_OFF);
        }
        self.csi(if self.paste_was_set == Some(true) {
            "?2004h"
        } else {
            "?2004l"
        });
    }
    fn restore_terminal(&self) {
        if let Some(orig) = &self.orig_state {
            let _ = unix::restore(self.shared.tty.as_raw_fd(), orig);
        }
    }
}

impl Renderer for LightRenderer {
    type Input = LightInput;
    type Window = LightWindow;

    fn default_theme(&self) -> &'static ColorTheme {
        unix::default_theme()
    }
    fn init(&mut self, input: &mut LightInput) -> io::Result<()> {
        if !Arc::ptr_eq(&self.shared, &input.shared) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "input belongs to another renderer",
            ));
        }
        input.esc_delay = env_int("ESCDELAY", input::DEFAULT_ESC_DELAY);
        self.orig_state = Some(unix::make_raw(self.shared.tty.as_raw_fd())?);
        self.update_terminal_size();
        if self.shared.fullscreen {
            self.smcup();
        }
        let (y, x, paste) = self.query_startup(input);
        self.paste_was_set = paste;
        if self.shared.fullscreen {
            self.csi("H");
        } else {
            self.shared.mouse.fetch_and(y >= 0, Relaxed);
            if x > 0 && self.clear_on_exit {
                self.up_one_line = true;
                self.xoffset = x;
                self.make_space();
            }
            if self.clear_on_exit {
                self.csi("J");
            }
            self.reserve_height();
        }
        self.enable_modes();
        self.csi("K");
        if !self.shared.fullscreen && self.shared.mouse.load(Relaxed) {
            let (row, _) = self.find_offset(input);
            let mut offset = self.shared.offset.lock().unwrap();
            offset.row = row;
            offset.size = self.shared.raw_size();
        }
        Ok(())
    }
    fn resize(&mut self, fit: HeightFn) {
        let limit = std::mem::replace(&mut self.max_height_fn, Box::new(|h| h));
        self.max_height_fn = Box::new(move |h| fit(limit(h)));
    }
    fn zoom(&mut self, zoom: bool) {
        if self.shared.fullscreen || self.zoomed == zoom {
            return;
        }
        if zoom {
            self.origin();
            self.smcup();
            self.csi("H");
        } else {
            self.rmcup();
        }
        (self.y, self.x) = (0, 0);
        self.zoomed = zoom;
        let mut offset = self.shared.offset.lock().unwrap();
        offset.zoomed = zoom;
        if !zoom {
            offset.invalidate();
        }
    }
    fn pause(&mut self, clear: bool) {
        self.hand_over(true);
        // A slow --info-command can pause in the middle of a frame.
        let frame = std::mem::take(&mut self.queued);
        self.disable_modes();
        self.restore_terminal();
        if clear {
            if self.shared.fullscreen {
                self.rmcup();
            } else {
                if self.zoomed {
                    self.rmcup();
                }
                self.smcup();
                self.csi("H");
            }
        }
        self.flush();
        self.queued = frame;
    }
    fn resume(&mut self, clear: bool, sigcont: bool) {
        let _ = unix::make_raw(self.shared.tty.as_raw_fd());
        self.invalidate_sgr();
        if clear {
            if self.shared.fullscreen {
                self.smcup();
            } else {
                self.rmcup();
                if self.zoomed {
                    self.smcup();
                }
            }
        } else if sigcont && !self.shared.fullscreen {
            self.shared.offset.lock().unwrap().invalidate();
        }
        self.enable_modes();
        self.flush();
        self.hand_over(false);
    }
    fn clear(&mut self) {
        if self.shared.fullscreen || self.zoomed {
            self.csi("H");
        }
        self.origin();
        self.csi("J");
        self.flush();
    }
    fn refresh_windows(&mut self, _: &[LightWindow]) {
        self.flush();
    }
    fn refresh(&mut self) {
        self.update_terminal_size();
        if !self.shared.fullscreen && !self.zoomed {
            self.reserve_height();
        }
        if !self.shared.fullscreen && self.shared.mouse.load(Relaxed) {
            self.shared.offset.lock().unwrap().invalidate();
        }
    }
    fn close(&mut self) {
        self.hand_over(true);
        self.zoom(false);
        if self.clear_on_exit {
            if self.shared.fullscreen {
                self.rmcup();
            } else {
                self.origin();
                self.csi("J");
                if self.up_one_line {
                    self.csi("A");
                    self.csi(&format!("{}G", self.xoffset + 1));
                }
            }
        } else if !self.shared.fullscreen {
            self.queued.extend_from_slice(b"\x1b8");
        }
        if !self.show_cursor {
            self.csi("?25h");
        }
        self.disable_modes();
        self.flush();
        if let Some(orig) = self.orig_state.take() {
            let _ = unix::restore(self.shared.tty.as_raw_fd(), &orig);
        }
        self.shared.output.lock().unwrap().take();
    }
    fn pass_through(&mut self, text: &[u8]) {
        self.queued.extend_from_slice(b"\x1b7");
        self.queued.extend_from_slice(text);
        self.queued.extend_from_slice(b"\x1b8");
        self.invalidate_sgr();
    }
    fn need_scrollbar_redraw(&self) -> bool {
        false
    }
    fn should_emit_resize_event(&self) -> bool {
        false
    }
    fn bell(&mut self) {
        self.shared.write_raw(b"\x07");
    }
    fn hide_cursor(&mut self) {
        self.show_cursor = false;
        self.csi("?25l");
    }
    fn show_cursor(&mut self) {
        self.show_cursor = true;
        self.csi("?25h");
    }
    fn top(&self) -> i32 {
        self.shared.offset.lock().unwrap().row()
    }
    fn max_x(&self) -> i32 {
        self.dimensions.get().0
    }
    fn max_y(&self) -> i32 {
        if self.dimensions.get().1 == 0 {
            self.update_terminal_size();
        }
        self.dimensions.get().1
    }
    fn size(&self) -> TermSize {
        self.shared.raw_size()
    }
    fn new_window(
        &mut self,
        top: i32,
        left: i32,
        width: i32,
        height: i32,
        window_type: WindowType,
        border_style: BorderStyle,
        erase: bool,
    ) -> LightWindow {
        LightWindow::new(
            self,
            top,
            left,
            width,
            height,
            window_type,
            border_style,
            erase,
        )
    }
}

impl Drop for LightRenderer {
    fn drop(&mut self) {
        if self.orig_state.is_some() {
            self.close();
        }
    }
}

fn env_int(name: &str, default: i32) -> i32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[cfg(test)]
mod tests;
