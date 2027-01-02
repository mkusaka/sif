//! Byte input, terminal reply framing, and cancellation.

use super::*;
use crate::kernels::{
    csi_end, csi_introducer, escape_frame, escape_key, mouse_frame, mouse_sub, offset_reply,
    ordinary_key, paste_reply,
};
#[cfg(test)]
use crate::kernels::{string_end, string_reply};
use EventType::*;
use std::os::{fd::AsFd, unix::net::UnixStream};
use std::time::{Duration, Instant};
use std::{io::Read, result::Result};

pub(super) const DEFAULT_ESC_DELAY: i32 = 100;
const QUERY_TIMEOUT: Duration = Duration::from_millis(500);
const OFFSET_POLL_TRIES: usize = 10;
const MAX_INPUT_BUFFER: usize = 1024 * 1024;
const ESCAPE_LOOKBACK: usize = 256;
const DOUBLE_CLICK_DURATION: Duration = Duration::from_millis(500);
const ESC: u8 = b'\x1b';

#[derive(Clone, Default)]
pub struct CancelHandle(Arc<Mutex<ReadCancellation>>);

#[derive(Default)]
struct ReadCancellation {
    stopped: bool,
    wake: Option<UnixStream>,
}

impl CancelHandle {
    /// Wake a cancellable read if one is currently waiting.
    pub fn cancel(&self) {
        self.0.lock().unwrap().wake.take();
    }

    /// Wake the current read and prevent future cancellable reads from blocking.
    pub fn stop(&self) {
        let mut state = self.0.lock().unwrap();
        state.stopped = true;
        state.wake.take();
    }
}

pub struct LightInput {
    pub(super) shared: Arc<Shared>,
    pub(super) esc_delay: i32,
    cancel: CancelHandle,
    buffer: Vec<u8>,
    start: usize,
    prev_down: Option<Instant>,
    // Only the last two positions ever participate in double click detection.
    previous_click: Option<(i32, i32)>,
    last_click: Option<(i32, i32)>,
}

#[derive(Clone, Copy, Debug)]
enum ReadError {
    Error,
    Cancelled,
}

impl LightInput {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            esc_delay: 0,
            cancel: CancelHandle::default(),
            buffer: Vec::new(),
            start: 0,
            prev_down: None,
            previous_click: None,
            last_click: None,
        }
    }

    /// Decode an already framed input event without acquiring it from the tty.
    #[cfg(feature = "bench-internals")]
    #[doc(hidden)]
    pub fn bench_parse(&mut self, frame: &[u8]) -> Event {
        self.buffer.clear();
        self.buffer.extend_from_slice(frame);
        self.start = 0;
        self.get_char(false)
    }

    fn wait_readable(&self, timeout: Duration) -> bool {
        sif_util::wait_readable(Some(self.shared.tty.as_fd()), None, Some(timeout))
            .is_ok_and(|(ready, _)| ready)
    }

    fn getch(&self, cancellable: bool, timeout: Option<Duration>) -> Result<u8, ReadError> {
        let fd = self.shared.tty.as_fd();
        let read = || {
            let mut byte = [0];
            loop {
                match (&self.shared.tty).read(&mut byte) {
                    Ok(1) => return Ok(byte[0]),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    _ => return Err(ReadError::Error),
                }
            }
        };
        if let Some(timeout) = timeout {
            if !self.wait_readable(timeout) {
                return Err(ReadError::Error);
            }
        } else if cancellable {
            let (reader, writer) = UnixStream::pair().map_err(|_| ReadError::Error)?;
            let mut state = self.cancel.0.lock().unwrap();
            if state.stopped {
                return Err(ReadError::Cancelled);
            }
            state.wake = Some(writer);
            drop(state);
            let result = sif_util::wait_readable(Some(fd), Some(reader.as_fd()), None);
            self.cancel.0.lock().unwrap().wake.take();
            match result {
                Ok((_, true)) => return Err(ReadError::Cancelled),
                Ok((true, false)) => {}
                _ => return Err(ReadError::Error),
            }
        }
        read()
    }

    fn get_bytes_internal(
        &self,
        cancellable: bool,
        buffer: &mut Vec<u8>,
        nonblock: bool,
    ) -> Result<(), ReadError> {
        let first = self.getch(cancellable, nonblock.then_some(Duration::ZERO));
        // Wait until a point in time. Counting short sleeps, as fzf does, stretches the delay on a
        // busy machine, and a later key is then taken for the rest of an escape sequence.
        let wait = |ms: i32| (ms > 0).then(|| Instant::now() + Duration::from_millis(ms as u64));
        let mut deadline = if matches!(first, Ok(ESC)) || nonblock {
            wait(self.esc_delay)
        } else {
            None
        };
        let mut prev = match first {
            Ok(c) => {
                buffer.push(c);
                c
            }
            Err(ReadError::Error) if nonblock => 0,
            Err(err) => return Err(err),
        };
        loop {
            let left = deadline.map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(Instant::now())
            });
            let Ok(c) = self.getch(false, Some(left)) else {
                break;
            };
            deadline = if c == ESC && prev != c {
                wait(self.esc_delay)
            } else {
                None
            };
            buffer.push(c);
            if deadline.is_none() && incomplete_escape(buffer) {
                deadline = wait(self.esc_delay.max(DEFAULT_ESC_DELAY));
            }
            prev = c;
            if buffer.len() > MAX_INPUT_BUFFER {
                buffer.clear();
                return Err(ReadError::Error);
            }
        }
        Ok(())
    }

    fn get_bytes(&mut self, cancellable: bool) -> Result<(), ReadError> {
        let mut buffer = std::mem::take(&mut self.buffer);
        if self.start == buffer.len() {
            buffer.clear();
        } else if self.start != 0 {
            buffer.drain(..self.start);
        }
        self.start = 0;
        let result = self.get_bytes_internal(cancellable, &mut buffer, false);
        self.buffer = buffer;
        result
    }

    fn esc_sequence(&mut self) -> (Event, usize) {
        let bytes = &self.buffer[self.start..];
        let (kind, char, mut size, skipped) = escape_key(bytes);
        let event = if kind == Mouse {
            self.mouse_sequence(skipped, &mut size)
        } else {
            Event {
                event_type: kind,
                char,
                mouse_event: None,
            }
        };
        // The extra ESC is a prefix, not part of the framed CSI/SS3.
        self.start += skipped;
        if let Some(size) = escape_frame(&self.buffer[self.start..], event.event_type, size) {
            (Invalid.as_event(), size)
        } else {
            (event, size)
        }
    }

    fn mouse_sequence(&mut self, skipped: usize, size: &mut usize) -> Event {
        let bytes = &self.buffer[self.start + skipped..];
        let invalid = Invalid.as_event();
        if bytes.len() < 9 || !self.shared.mouse.load(Relaxed) {
            return invalid;
        }
        let Some((frame, down, mut t, x, y)) = mouse_frame(bytes) else {
            return invalid;
        };
        *size = frame;
        if !self.check_offset() {
            return invalid;
        }
        let y = mouse_sub(y, self.shared.offset.lock().unwrap().row());
        let wheel = t >= 64;
        let scroll = if wheel {
            t -= 64;
            match t & 3 {
                0 => 1,
                1 => -1,
                _ => 0,
            }
        } else {
            0
        };
        let left = t & 3 == 0;
        let mut mouse = MouseEvent {
            y,
            x,
            s: scroll,
            ctrl: t & 16 != 0,
            alt: t & 8 != 0,
            shift: t & 4 != 0,
            ..MouseEvent::default()
        };
        if !wheel {
            let drag = t & 32 != 0;
            let recent = self
                .prev_down
                .is_some_and(|t| t.elapsed() < DOUBLE_CLICK_DURATION);
            (self.previous_click, self.last_click, mouse.double) = crate::kernels::click_update(
                self.previous_click,
                self.last_click,
                recent,
                down,
                drag,
                left,
                (x, y),
            );
            if down && !drag {
                self.prev_down = Some(Instant::now());
            }
            mouse.left = left;
            mouse.down = down;
        }
        Event {
            mouse_event: Some(mouse),
            ..Mouse.as_event()
        }
    }

    fn check_offset(&mut self) -> bool {
        if self.shared.fullscreen {
            return true;
        }
        let size = self.shared.raw_size();
        let generation = {
            let offset = self.shared.offset.lock().unwrap();
            if offset.zoomed || (!offset.stale && same_geometry(size, offset.size)) {
                return true;
            }
            offset.generation
        };
        let shared = Arc::clone(&self.shared);
        let handover = shared.handed_over.lock().unwrap();
        if *handover {
            return false;
        }
        let Some(row) = self.query_offset() else {
            shared.write_raw(MOUSE_OFF);
            shared.mouse.store(false, Relaxed);
            return false;
        };
        if row < 0 {
            return false;
        }
        let mut offset = shared.offset.lock().unwrap();
        offset.row = row;
        // The screen may have redrawn or resized during the query.
        if generation == offset.generation && same_geometry(size, shared.raw_size()) {
            offset.size = size;
            offset.stale = false;
        }
        true
    }

    fn query_offset(&mut self) -> Option<i32> {
        let y = {
            let mut output = self.shared.output.lock().unwrap();
            let out = output.as_mut()?;
            // Column 1 distinguishes the answer from modified F3.
            let query = format!("\x1b[G\x1b[6n\x1b[{}G", out.x + 1);
            let result =
                sif_util::trace_measure!("write_tty", out.writer.write_all(query.as_bytes()));
            #[cfg(feature = "profiling")]
            if result.is_ok() {
                sif_util::trace::count("bytes_written", query.len());
            }
            let _ = result;
            out.y
        };
        let mut buffer = Vec::new();
        let mut chunk = [0; 1024];
        let deadline = Instant::now() + QUERY_TIMEOUT;
        let mut row = None;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            if !self.wait_readable(remaining) {
                break;
            }
            let n = self.read_available(&mut chunk);
            if n == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..n]);
            if let Some(reply) = find_reply(&buffer, Query::FirstColumn) {
                row = Some(mouse_sub(reply.value.0, y));
                buffer.drain(reply.start..reply.end);
                self.read_rest(&mut buffer, &mut chunk);
                break;
            }
        }
        self.buffer.extend_from_slice(&buffer);
        row
    }

    fn read_available(&self, chunk: &mut [u8]) -> usize {
        if !self.wait_readable(Duration::ZERO) {
            return 0;
        }
        loop {
            match (&self.shared.tty).read(chunk) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                other => return other.unwrap_or_default(),
            }
        }
    }

    fn read_rest(&self, buffer: &mut Vec<u8>, chunk: &mut [u8]) {
        while buffer.len() < MAX_INPUT_BUFFER {
            let n = self.read_available(chunk);
            if n > 0 {
                buffer.extend_from_slice(&chunk[..n]);
                continue;
            }
            let wait = if buffer.last() == Some(&ESC) {
                self.esc_delay
            } else if incomplete_escape(buffer) {
                self.esc_delay.max(DEFAULT_ESC_DELAY)
            } else {
                0
            };
            if wait <= 0 || !self.wait_readable(Duration::from_millis(wait as u64)) {
                break;
            }
            let n = self.read_available(chunk);
            if n == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..n]);
        }
    }
}

impl Input for LightInput {
    type Cancel = CancelHandle;
    fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }
    fn get_char(&mut self, cancellable: bool) -> Event {
        if self.start == self.buffer.len() {
            match self.get_bytes(cancellable) {
                Err(ReadError::Error) => return Fatal.as_event(),
                Err(ReadError::Cancelled) => return Invalid.as_event(),
                Ok(()) => {}
            }
        }
        let bytes = &self.buffer[self.start..];
        let (event, n) = match bytes[0] {
            ESC => {
                let (event, mut size) = self.esc_sequence();
                if event.event_type == Invalid && still_arriving(&self.buffer[self.start..]) {
                    let waited = self.buffer.len() - self.start;
                    match self.get_bytes(true) {
                        Err(err) => {
                            self.start += size.min(self.buffer.len());
                            return if matches!(err, ReadError::Cancelled) {
                                Invalid
                            } else {
                                Fatal
                            }
                            .as_event();
                        }
                        Ok(()) => {
                            let (event, n) = self.esc_sequence();
                            size = if event.event_type == Invalid {
                                n.min(waited)
                            } else {
                                n
                            };
                            (event, size)
                        }
                    }
                } else {
                    (event, size)
                }
            }
            _ => {
                let (event_type, char, n) = ordinary_key(bytes);
                (
                    Event {
                        event_type,
                        char,
                        mouse_event: None,
                    },
                    n,
                )
            }
        };
        self.start += n;
        event
    }
}

fn same_geometry(a: TermSize, b: TermSize) -> bool {
    (a.lines, a.columns) == (b.lines, b.columns)
}
fn still_arriving(bytes: &[u8]) -> bool {
    bytes
        .get(1..)
        .is_some_and(|rest| memchr::memchr(ESC, rest).is_none())
        && incomplete_escape(bytes)
}
fn incomplete_escape(bytes: &[u8]) -> bool {
    // Do not scan all of a large paste for every byte read.
    let tail = &bytes[bytes.len().saturating_sub(ESCAPE_LOOKBACK)..];
    memchr::memrchr(ESC, tail).is_some_and(|i| {
        tail.get(i + 1).is_some_and(|&b| csi_introducer(b)) && csi_end(&tail[i..]) == Ok(None)
    })
}

#[derive(Clone, Copy)]
enum Query {
    Offset,
    Paste,
    FirstColumn,
}
struct Reply {
    start: usize,
    end: usize,
    value: (i32, i32),
}

fn find_reply(bytes: &[u8], query: Query) -> Option<Reply> {
    memchr::memchr_iter(ESC, bytes).find_map(|i| {
        let (n, value) = match query {
            Query::Offset => offset_reply(&bytes[i..], false),
            Query::Paste => paste_reply(&bytes[i..]),
            Query::FirstColumn => offset_reply(&bytes[i..], true),
        }?;
        let start = if !matches!(query, Query::FirstColumn) && i > 0 && bytes[i - 1] == 0 {
            i - 1
        } else {
            i
        };
        Some(Reply {
            start,
            end: i + n,
            value,
        })
    })
}

impl LightRenderer {
    fn query_terminal<const N: usize>(
        &mut self,
        input: &mut LightInput,
        queries: [Query; N],
    ) -> [Option<(i32, i32)>; N] {
        for query in queries {
            self.csi(match query {
                Query::Offset => "6n",
                Query::Paste => "?2004$p",
                Query::FirstColumn => unreachable!(),
            });
        }
        self.flush();
        let mut replies = [None; N];
        let mut bytes = Vec::new();
        for attempt in 0..OFFSET_POLL_TRIES {
            if attempt == 0 && !input.wait_readable(QUERY_TIMEOUT) {
                return replies;
            }
            if input
                .get_bytes_internal(false, &mut bytes, attempt > 0)
                .is_err()
            {
                return replies;
            }
            for (slot, query) in replies.iter_mut().zip(queries) {
                if slot.is_none()
                    && let Some(reply) = find_reply(&bytes, query)
                {
                    *slot = Some(reply.value);
                    bytes.drain(reply.start..reply.end);
                }
            }
            if replies[N - 1].is_some() {
                break;
            }
        }
        input.buffer.extend_from_slice(&bytes);
        replies
    }
    pub(super) fn query_startup(&mut self, input: &mut LightInput) -> (i32, i32, Option<bool>) {
        self.query_startup_for(
            input,
            std::env::var("TERM_PROGRAM").as_deref() == Ok("Apple_Terminal"),
        )
    }
    fn query_startup_for(
        &mut self,
        input: &mut LightInput,
        apple_terminal: bool,
    ) -> (i32, i32, Option<bool>) {
        // Terminal.app prints the trailing 'p' over existing text rather than reporting the mode.
        if apple_terminal {
            let (row, col) = self.find_offset(input);
            return (row, col, None);
        }
        let [before, paste, after] =
            self.query_terminal(input, [Query::Offset, Query::Paste, Query::Offset]);
        let (row, col) = before.unwrap_or((-1, -1));
        if let Some((row2, col2)) = after
            && row >= 0
            && row == row2
            && col2 > col
        {
            self.shared
                .write_raw(&b"\x08 \x08".repeat((col2 - col) as usize));
        }
        (
            row,
            col,
            paste.and_then(|(p, _)| (p != 0).then_some(matches!(p, 1 | 3))),
        )
    }
    pub(super) fn find_offset(&mut self, input: &mut LightInput) -> (i32, i32) {
        self.query_terminal(input, [Query::Offset])[0].unwrap_or((-1, -1))
    }
}

#[cfg(test)]
mod csi_tests;
#[cfg(test)]
mod escape_tests;
#[cfg(test)]
mod input_tests;

#[cfg(test)]
mod query_tests;
