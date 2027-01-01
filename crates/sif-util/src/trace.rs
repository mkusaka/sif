//! Feature-only Perfetto/Chrome trace writer. No formatting or file I/O occurs
//! on instrumented threads. Each thread hands off whole batches, normally on exit.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, mpsc};
use std::time::Instant;

const BATCH_SIZE: usize = 1024;

struct Recorder {
    clock: Instant,
    next_tid: AtomicU64,
    sender: mpsc::Sender<(u64, Vec<Event>)>,
}

static RECORDER: OnceLock<Recorder> = OnceLock::new();

struct Event {
    name: &'static str,
    ts: u64,
    kind: Kind,
}

enum Kind {
    Span(u64),
    Counter(usize),
    Instant,
}

struct Buffer {
    tid: u64,
    events: Vec<Event>,
}

impl Buffer {
    fn flush(&mut self) {
        if !self.events.is_empty() {
            let _ = RECORDER
                .get()
                .unwrap()
                .sender
                .send((self.tid, std::mem::take(&mut self.events)));
        }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.flush();
    }
}

thread_local! {
    static BUFFER: RefCell<Option<Buffer>> = const { RefCell::new(None) };
}

fn timestamp(recorder: &Recorder) -> u64 {
    recorder.clock.elapsed().as_nanos() as u64
}

fn record(recorder: &Recorder, event: Event) {
    let _ = BUFFER.try_with(|cell| {
        let mut buffer = cell.borrow_mut();
        let buffer = buffer.get_or_insert_with(|| Buffer {
            tid: recorder.next_tid.fetch_add(1, Ordering::Relaxed),
            events: Vec::new(),
        });
        buffer.events.push(event);
        if buffer.events.len() == BATCH_SIZE {
            buffer.flush();
        }
    });
}

/// Publish the current thread's partial batch, e.g. before waking a consumer
/// that can end the process. Joined threads flush automatically on exit.
pub fn checkpoint() {
    if RECORDER.get().is_some() {
        let _ = BUFFER.try_with(|cell| {
            if let Some(buffer) = cell.borrow_mut().as_mut() {
                buffer.flush();
            }
        });
    }
}

/// A span is completed in the thread that started it.
#[must_use]
pub struct Span {
    recorder: &'static Recorder,
    name: &'static str,
    ts: u64,
    _thread: std::marker::PhantomData<*const ()>,
}

pub fn now() -> Option<Instant> {
    RECORDER.get().map(|_| Instant::now())
}

/// Complete work that was queued by another thread.
pub fn complete(name: &'static str, start: Option<Instant>) {
    if let (Some(recorder), Some(start)) = (RECORDER.get(), start) {
        record(
            recorder,
            Event {
                name,
                ts: start.duration_since(recorder.clock).as_nanos() as u64,
                kind: Kind::Span(start.elapsed().as_nanos() as u64),
            },
        );
    }
}

pub fn span(name: &'static str) -> Option<Span> {
    let recorder = RECORDER.get()?;
    Some(Span {
        recorder,
        name,
        ts: timestamp(recorder),
        _thread: std::marker::PhantomData,
    })
}

impl Drop for Span {
    fn drop(&mut self) {
        record(
            self.recorder,
            Event {
                name: self.name,
                ts: self.ts,
                kind: Kind::Span(timestamp(self.recorder) - self.ts),
            },
        );
    }
}

/// Record a batch delta, not a per-item event.
pub fn count(name: &'static str, delta: usize) {
    if let Some(recorder) = RECORDER.get() {
        record(
            recorder,
            Event {
                name,
                ts: timestamp(recorder),
                kind: Kind::Counter(delta),
            },
        );
    }
}

pub fn instant(name: &'static str) {
    if let Some(recorder) = RECORDER.get() {
        record(
            recorder,
            Event {
                name,
                ts: timestamp(recorder),
                kind: Kind::Instant,
            },
        );
    }
}

pub struct Session {
    file: File,
    batches: mpsc::Receiver<(u64, Vec<Event>)>,
}

impl Session {
    pub fn from_env() -> io::Result<Option<Self>> {
        let Some(path) = std::env::var_os("SIF_TRACE") else {
            return Ok(None);
        };
        let file = File::create(path)?;
        let (sender, batches) = mpsc::channel();
        RECORDER
            .set(Recorder {
                clock: Instant::now(),
                next_tid: AtomicU64::new(1),
                sender,
            })
            .map_err(|_| io::Error::other("trace session already initialized"))?;
        Ok(Some(Self { file, batches }))
    }

    pub fn finish(mut self) -> io::Result<()> {
        checkpoint();
        let mut out = BufWriter::new(&mut self.file);
        let pid = std::process::id();
        let mut sep = "";
        write!(out, "{{\"traceEvents\":[")?;
        for (tid, events) in self.batches.try_iter() {
            for Event { name, ts, kind } in events {
                // Names are compile-time phase labels, never user text.
                assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
                write!(
                    out,
                    "{sep}{{\"name\":\"{name}\",\"pid\":{pid},\"tid\":{tid},\"ts\":{}.{:03},",
                    ts / 1000,
                    ts % 1000
                )?;
                match kind {
                    Kind::Span(ns) => {
                        write!(out, "\"ph\":\"X\",\"dur\":{}.{:03}", ns / 1000, ns % 1000)?
                    }
                    Kind::Counter(delta) => write!(
                        out,
                        "\"ph\":\"C\",\"id\":{tid},\"args\":{{\"delta\":{delta}}}"
                    )?,
                    Kind::Instant => write!(out, "\"ph\":\"i\",\"s\":\"t\"")?,
                }
                write!(out, "}}")?;
                sep = ",\n";
            }
        }
        writeln!(out, "]}}")?;
        out.flush()
    }
}
