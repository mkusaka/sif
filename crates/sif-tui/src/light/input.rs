//! Byte input, terminal reply framing, and cancellation.

use super::*;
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
        let mut skipped = 0;
        let mut size = 1;
        let event = self.parse_escape(&mut skipped, &mut size);
        // An extra ESC is a prefix, not part of the CSI/SS3 being framed.
        // Remove it before checking whether the rest is still arriving.
        self.start += skipped;
        let bytes = &self.buffer[self.start..];
        if bytes.len() >= 3
            && csi_introducer(bytes[1])
            && let Ok(Some(end)) = csi_end(bytes)
        {
            if event.event_type == Invalid && size > end {
                size = end;
            }
            if end > 4 && end > size {
                return (Invalid.as_event(), end);
            }
        }
        (event, size)
    }

    fn parse_escape(&mut self, skipped: &mut usize, size: &mut usize) -> Event {
        let invalid = Invalid.as_event();
        let mut bytes = &self.buffer[self.start..];
        if bytes.len() < 2 {
            return Esc.as_event();
        }
        if let Some((end, _)) = offset_reply(bytes, false).or_else(|| paste_reply(bytes)) {
            *size = end;
            return invalid;
        }
        *size = 2;
        if bytes[1] == 8 {
            return CtrlAltBackspace.as_event();
        }
        if (1..=26).contains(&bytes[1]) {
            return ctrl_alt_key(char::from(bytes[1] + b'a' - 1));
        }
        let alt = bytes.len() > 2 && bytes[1] == ESC;
        if alt {
            *skipped = 1;
            bytes = &bytes[1..];
        }
        match bytes[1] {
            ESC => return Esc.as_event(),
            127 => return AltBackspace.as_event(),
            b'[' | b'O' => {
                let Some(&third) = bytes.get(2) else {
                    return invalid;
                };
                *size = 3;
                let result = match third {
                    b'A'..=b'D' => Some(nav(third, if alt { 2 } else { 0 })),
                    b'H' => Some(Home),
                    b'F' => Some(End),
                    b'Z' => Some(ShiftTab),
                    b'P' => Some(F1),
                    b'Q' => Some(F2),
                    b'R' => Some(F3),
                    b'S' => Some(F4),
                    b'<' => return self.mouse_sequence(*skipped, size),
                    b'1'..=b'8' => numeric_key(bytes, third, size),
                    _ => None,
                };
                if let Some(event) = result {
                    return event.as_event();
                }
                if let Ok(Some(end)) = csi_end(bytes)
                    && end > 4
                {
                    *size = end;
                    return invalid;
                }
            }
            b']' | b'P' | b'_' => {
                if let Some(end) = string_end(bytes)
                    && string_reply(bytes)
                {
                    *size = end;
                    return invalid;
                }
            }
            _ => {}
        }
        let (c, n) = width::decode(&bytes[1..]);
        *size = 1 + n;
        alt_key(c)
    }

    fn mouse_sequence(&mut self, skipped: usize, size: &mut usize) -> Event {
        let bytes = &self.buffer[self.start + skipped..];
        let invalid = Invalid.as_event();
        if bytes.len() < 9 || !self.shared.mouse.load(Relaxed) {
            return invalid;
        }
        let Ok(Some(frame)) = csi_end(bytes) else {
            return invalid;
        };
        let down = match bytes[frame - 1] {
            b'M' => true,
            b'm' => false,
            _ => return invalid,
        };
        let mut parts = bytes[*size..frame - 1].splitn(3, |&b| b == b';');
        let (Some(t), Some(x), Some(y)) = (parts.next(), parts.next(), parts.next()) else {
            return invalid;
        };
        let mut t = atoi(t, -1);
        let x = atoi(x, -1).wrapping_sub(1);
        let y = atoi(y, -1).wrapping_sub(1);
        if t < 0 || x < 0 {
            return invalid;
        }
        *size = frame;
        if !self.check_offset() {
            return invalid;
        }
        let y = y.wrapping_sub(self.shared.offset.lock().unwrap().row());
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
            if down && !drag {
                self.previous_click = if left && recent {
                    self.last_click
                } else {
                    None
                };
                self.last_click = left.then_some((x, y));
                self.prev_down = Some(Instant::now());
            } else if recent && self.last_click.is_some() && self.previous_click == self.last_click
            {
                mouse.double = true;
                self.previous_click = None;
                self.last_click = None;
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
                row = Some(reply.value.0.wrapping_sub(y));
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
            c @ 0..=31 => (CONTROL[c as usize].as_event(), 1),
            127 => (Backspace.as_event(), 1),
            _ => {
                let (c, n) = width::decode(bytes);
                if c == '\u{fffd}' {
                    (Esc.as_event(), 1)
                } else {
                    (key(c), n)
                }
            }
        };
        self.start += n;
        event
    }
}

const CONTROL: [EventType; 32] = [
    CtrlSpace,
    CtrlA,
    CtrlB,
    CtrlC,
    CtrlD,
    CtrlE,
    CtrlF,
    CtrlG,
    CtrlBackspace,
    Tab,
    CtrlJ,
    CtrlK,
    CtrlL,
    Enter,
    CtrlN,
    CtrlO,
    CtrlP,
    CtrlQ,
    CtrlR,
    CtrlS,
    CtrlT,
    CtrlU,
    CtrlV,
    CtrlW,
    CtrlX,
    CtrlY,
    CtrlZ,
    Esc,
    CtrlBackSlash,
    CtrlRightBracket,
    CtrlCaret,
    CtrlSlash,
];

fn same_geometry(a: TermSize, b: TermSize) -> bool {
    (a.lines, a.columns) == (b.lines, b.columns)
}
fn atoi(bytes: &[u8], fallback: i32) -> i32 {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(fallback)
}
fn csi_introducer(b: u8) -> bool {
    matches!(b, b'[' | b'O')
}

/// Length of the frame; `None` is an unfinished frame, `Err` a malformed one.
fn csi_end(bytes: &[u8]) -> Result<Option<usize>, ()> {
    let mut digits = true;
    for (i, &byte) in bytes.iter().enumerate().skip(2) {
        // rxvt ends a key with $ after at least one digit.
        if (0x40..=0x7e).contains(&byte) || (byte == b'$' && digits && i > 2) {
            return Ok(Some(i + 1));
        }
        if !(0x20..=0x3f).contains(&byte) {
            return Err(());
        }
        digits &= byte.is_ascii_digit();
    }
    Ok(None)
}
fn string_end(bytes: &[u8]) -> Option<usize> {
    for (i, &b) in bytes.iter().enumerate().skip(2) {
        if b == b'\x07' && bytes[1] == b']' {
            return Some(i + 1);
        }
        if b == ESC {
            return bytes
                .get(i + 1)
                .map(|&b| if b == b'\\' { i + 2 } else { i });
        }
    }
    None
}
fn string_reply(bytes: &[u8]) -> bool {
    let Some(payload) = bytes.get(2..) else {
        return false;
    };
    match bytes[1] {
        b']' => digits(payload).is_some_and(|n| payload.get(n) == Some(&b';')),
        b'P' => matches!(
            payload,
            [b'>' | b'!', b'|', ..] | [b'0' | b'1', b'$' | b'+', b'r', ..]
        ),
        b'_' => matches!(payload, [b'G', b, b'=', ..] if b.is_ascii_alphabetic()),
        _ => false,
    }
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

fn numeric_key(bytes: &[u8], third: u8, size: &mut usize) -> Option<EventType> {
    let Some(&fourth) = bytes.get(3) else {
        return Some(Invalid);
    };
    if csi_end(bytes).is_err() {
        return None;
    }
    *size = 4;
    let get = |i| bytes.get(i).copied().unwrap_or_default();
    let rxvt = matches!(fourth, b'~' | b'$' | b'^' | b'@');
    let event = match third {
        b'2' => {
            if fourth == b'~' {
                return Some(Insert);
            }
            if get(4) == b'~' {
                *size = 5;
                match fourth {
                    b'0' => return Some(F9),
                    b'1' => return Some(F10),
                    b'3' => return Some(F11),
                    b'4' => return Some(F12),
                    _ => {}
                }
            }
            if fourth == b'0' && matches!(get(4), b'0' | b'1') && get(5) == b'~' {
                *size = 6;
                return Some(if get(4) == b'0' {
                    BracketedPasteBegin
                } else {
                    BracketedPasteEnd
                });
            }
            Invalid
        }
        b'3' | b'5' | b'6' => {
            let events = match third {
                b'3' => [
                    Delete,
                    ShiftDelete,
                    AltDelete,
                    AltShiftDelete,
                    CtrlDelete,
                    CtrlShiftDelete,
                    CtrlAltDelete,
                    CtrlAltShiftDelete,
                ],
                b'5' => [
                    PageUp,
                    ShiftPageUp,
                    AltPageUp,
                    AltShiftPageUp,
                    CtrlPageUp,
                    CtrlShiftPageUp,
                    CtrlAltPageUp,
                    CtrlAltShiftPageUp,
                ],
                _ => [
                    PageDown,
                    ShiftPageDown,
                    AltPageDown,
                    AltShiftPageDown,
                    CtrlPageDown,
                    CtrlShiftPageDown,
                    CtrlAltPageDown,
                    CtrlAltShiftPageDown,
                ],
            };
            if fourth == b'~' {
                return Some(events[0]);
            }
            if get(6) == b'~' && get(4) == b'1' {
                *size = 7;
                if let Some(m) = meta_modifier(get(5)) {
                    return Some(events[m]);
                }
            }
            if get(5) == b'~' {
                *size = 6;
                if let Some(m) = modifier(get(4)).filter(|&m| m != 0) {
                    return Some(events[m]);
                }
            }
            Invalid
        }
        b'4' | b'8' if rxvt => End,
        b'7' if rxvt => Home,
        b'1' => match fourth {
            b'~' => Home,
            b'1'..=b'5' | b'7'..=b'9' => {
                if get(4) == b'~' {
                    *size = 5;
                    [F1, F2, F3, F4, F5, Invalid, F6, F7, F8][(fourth - b'1') as usize]
                } else {
                    Invalid
                }
            }
            b';' => {
                if bytes.len() < 6 {
                    return Some(Invalid);
                }
                *size = 6;
                if let Some(m) = modifier(get(4)) {
                    let mut c = get(5);
                    let m = if get(4) == b'1'
                        && let Some(m) = meta_modifier(c)
                    {
                        if bytes.len() < 7 {
                            return Some(Invalid);
                        }
                        *size = 7;
                        c = get(6);
                        m
                    } else {
                        m
                    };
                    if matches!(c, b'A'..=b'D' | b'H' | b'F') {
                        return Some(nav(c, m));
                    }
                }
                return None;
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(event)
}

fn modifier(c: u8) -> Option<usize> {
    match c {
        b'1'..=b'8' => Some((c - b'1') as usize),
        b'9' => Some(2),
        _ => None,
    }
}
fn meta_modifier(c: u8) -> Option<usize> {
    match c {
        b'0' | b'2' => Some(3),
        b'1' => Some(2),
        b'3' | b'5' => Some(6),
        b'4' | b'6' => Some(7),
        _ => None,
    }
}
fn nav(c: u8, m: usize) -> EventType {
    let events = match c {
        b'A' => [
            Up,
            ShiftUp,
            AltUp,
            AltShiftUp,
            CtrlUp,
            CtrlShiftUp,
            CtrlAltUp,
            CtrlAltShiftUp,
        ],
        b'B' => [
            Down,
            ShiftDown,
            AltDown,
            AltShiftDown,
            CtrlDown,
            CtrlShiftDown,
            CtrlAltDown,
            CtrlAltShiftDown,
        ],
        b'C' => [
            Right,
            ShiftRight,
            AltRight,
            AltShiftRight,
            CtrlRight,
            CtrlShiftRight,
            CtrlAltRight,
            CtrlAltShiftRight,
        ],
        b'D' => [
            Left,
            ShiftLeft,
            AltLeft,
            AltShiftLeft,
            CtrlLeft,
            CtrlShiftLeft,
            CtrlAltLeft,
            CtrlAltShiftLeft,
        ],
        b'H' => [
            Home,
            ShiftHome,
            AltHome,
            AltShiftHome,
            CtrlHome,
            CtrlShiftHome,
            CtrlAltHome,
            CtrlAltShiftHome,
        ],
        b'F' => [
            End,
            ShiftEnd,
            AltEnd,
            AltShiftEnd,
            CtrlEnd,
            CtrlShiftEnd,
            CtrlAltEnd,
            CtrlAltShiftEnd,
        ],
        _ => return Invalid,
    };
    events[m]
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

fn digits(bytes: &[u8]) -> Option<usize> {
    let n = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    (n > 0).then_some(n)
}
fn offset_reply(bytes: &[u8], first_column: bool) -> Option<(usize, (i32, i32))> {
    let rest = bytes.strip_prefix(b"\x1b[")?;
    let n = digits(rest)?;
    if rest.get(n) != Some(&b';') {
        return None;
    }
    let col = &rest[n + 1..];
    let m = digits(col)?;
    if col.get(m) != Some(&b'R') || (first_column && &col[..m] != b"1") {
        return None;
    }
    Some((
        2 + n + 1 + m + 1,
        (atoi(&rest[..n], 0) - 1, atoi(&col[..m], 0) - 1),
    ))
}
fn paste_reply(bytes: &[u8]) -> Option<(usize, (i32, i32))> {
    let rest = bytes.strip_prefix(b"\x1b[?2004;")?;
    if let [mode @ b'0'..=b'4', b'$', b'y', ..] = rest {
        Some((11, ((mode - b'0').into(), 0)))
    } else {
        None
    }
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
