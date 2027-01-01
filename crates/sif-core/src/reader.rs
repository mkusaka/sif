use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::io::{self, IsTerminal, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use memchr::{memchr_iter, memrchr};
use sif_util::eventbox::EventBox;
use sif_util::util_unix::Executor;

use crate::constants::{
    READER_BUFFER_SIZE, READER_POLL_INTERVAL_MAX, READER_POLL_INTERVAL_MIN,
    READER_POLL_INTERVAL_STEP,
};
use crate::events::{Event, ReloadCommand};
use crate::options::WalkerOpts;

#[path = "reader_dir.rs"]
mod dir;

use dir::{Entries, Kind};

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;

const READY: u8 = 0;
const NEW: u8 = 1;
const FIN: u8 = 2;

struct Poller {
    state: Arc<AtomicU8>,
    thread: Option<JoinHandle<()>>,
}

impl Poller {
    fn stop(&mut self, wait: bool) {
        self.state.store(FIN, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            if wait {
                thread.join().unwrap();
            }
        }
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        self.stop(false);
    }
}

#[derive(Default)]
struct CommandState {
    command: Option<OsString>,
    pid: Option<u32>,
    wake: Option<UnixStream>,
    close_stdin: bool,
}

/// Reads a source on the caller's thread, reporting coalesced events from a poller.
/// `pusher` may be called concurrently while walking directories.
pub struct Reader<P, S = (), B = fn(&[u8], u8) -> bool> {
    pusher: P,
    batch: Option<B>,
    event_box: Arc<EventBox<Event<S>>>,
    executor: Executor,
    delim_nil: bool,
    wait: bool,
    killed: AtomicBool,
    command: Mutex<CommandState>,
    cmd_wait: Condvar,
}

impl<P, S> Reader<P, S>
where
    P: Fn(&[u8]) -> bool + Sync,
    S: Send + 'static,
{
    pub fn new(
        pusher: P,
        event_box: Arc<EventBox<Event<S>>>,
        executor: Executor,
        delim_nil: bool,
        wait: bool,
    ) -> Self {
        Self::with_batch(pusher, event_box, executor, delim_nil, wait, None)
    }
}

impl<P, S, B> Reader<P, S, B>
where
    P: Fn(&[u8]) -> bool + Sync,
    S: Send + 'static,
    B: Fn(&[u8], u8) -> bool + Sync,
{
    /// Use `batch` for runs of complete, delimiter-terminated records from a read block.
    /// Standalone and cross-block records still go to `pusher`.
    pub(crate) fn with_batch(
        pusher: P,
        event_box: Arc<EventBox<Event<S>>>,
        executor: Executor,
        delim_nil: bool,
        wait: bool,
        batch: Option<B>,
    ) -> Self {
        Self {
            pusher,
            batch,
            event_box,
            executor,
            delim_nil,
            wait,
            killed: AtomicBool::new(false),
            command: Mutex::default(),
            cmd_wait: Condvar::new(),
        }
    }

    fn start_event_poller(&self) -> Poller {
        let state = Arc::new(AtomicU8::new(READY));
        let thread = {
            let state = state.clone();
            let event_box = self.event_box.clone();
            thread::spawn(move || {
                let mut interval = READER_POLL_INTERVAL_MIN;
                loop {
                    match state.compare_exchange(NEW, READY, Ordering::AcqRel, Ordering::Acquire) {
                        Ok(_) => {
                            event_box.set(Event::ReadNew);
                            interval = READER_POLL_INTERVAL_MIN;
                        }
                        Err(FIN) => break,
                        Err(_) => {
                            interval =
                                (interval + READER_POLL_INTERVAL_STEP).min(READER_POLL_INTERVAL_MAX)
                        }
                    }
                    // Coalesce new data on the usual interval, but do not hold
                    // ReadFin (including startup on a small file) until the next tick.
                    thread::park_timeout(interval);
                }
            })
        };
        Poller {
            state,
            thread: Some(thread),
        }
    }

    fn fin(&self, mut poller: Poller, success: bool) {
        poller.stop(self.wait);
        let failed = if success || self.killed.load(Ordering::Acquire) {
            None
        } else {
            self.command.lock().unwrap().command.take()
        };
        self.event_box.set(Event::ReadFin(failed));
    }

    pub fn terminate(&self, close_stdin: bool) {
        let mut command = self.command.lock().unwrap();
        self.killed.store(true, Ordering::Release);
        command.close_stdin |= close_stdin;
        if close_stdin || command.command.is_some() {
            if let Some(wake) = command.wake.take() {
                let _ = wake.shutdown(std::net::Shutdown::Both);
            }
            if let Some(pid) = command.pid {
                let _ = sif_util::kill_process_group(pid);
            }
        }
    }

    /// Wait for the source command to be reaped after termination.
    pub fn wait_for_command(&self) {
        drop(
            self.cmd_wait
                .wait_while(self.command.lock().unwrap(), |cmd| cmd.pid.is_some())
                .unwrap(),
        );
    }

    pub fn restart(&self, command: &ReloadCommand, ready: Option<SyncSender<()>>) {
        let poller = self.start_event_poller();
        let success = self.read_from_command(
            &poller.state,
            &command.command,
            command.environ.as_deref(),
            || signal_ready(ready),
        );
        #[cfg(feature = "profiling")]
        sif_util::trace::checkpoint();
        self.fin(poller, success);
    }

    pub fn read_source(
        &self,
        input: Option<Receiver<Vec<u8>>>,
        roots: &[String],
        opts: WalkerOpts,
        ignores: &[String],
        init_cmd: impl AsRef<OsStr>,
        init_env: Option<&[OsString]>,
        ready: Option<SyncSender<()>>,
    ) {
        let poller = self.start_event_poller();
        let signal = || signal_ready(ready);
        let init_cmd = init_cmd.as_ref();
        let success = if let Some(input) = input {
            signal();
            for item in input {
                self.push(&poller.state, &item);
            }
            true
        } else if !init_cmd.is_empty() {
            self.read_from_command(&poller.state, init_cmd, init_env, signal)
        } else if io::stdin().is_terminal() {
            let cmd = std::env::var_os("FZF_DEFAULT_COMMAND").unwrap_or_default();
            if cmd.is_empty() {
                signal();
                sif_util::trace_measure!(
                    "walk_and_build_items",
                    self.read_files(&poller.state, roots, opts, ignores)
                )
            } else {
                self.read_from_command(&poller.state, &cmd, init_env, signal)
            }
        } else {
            self.read_from_stdin(&poller.state, signal)
        };
        #[cfg(feature = "profiling")]
        sif_util::trace::checkpoint();
        self.fin(poller, success);
    }

    #[inline]
    fn push(&self, state: &AtomicU8, bytes: &[u8]) {
        if (self.pusher)(bytes) {
            state.store(NEW, Ordering::Release);
        }
    }

    /// Push each complete line as a borrowed slice. Only a line spanning blocks is copied.
    fn feed(&self, state: &AtomicU8, mut src: impl Read) {
        let delim = if self.delim_nil { b'\0' } else { b'\n' };
        let mut block = vec![0; READER_BUFFER_SIZE];
        let mut leftover = Vec::new();
        loop {
            let n = match sif_util::trace_measure!("read", src.read(&mut block)) {
                Ok(0) => break,
                Ok(n) => n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let mut bytes = &block[..n];
            if let Some(batch) = &self.batch {
                if !leftover.is_empty() {
                    let Some(end) = memchr::memchr(delim, bytes) else {
                        leftover.extend_from_slice(bytes);
                        continue;
                    };
                    leftover.extend_from_slice(&bytes[..end]);
                    self.push(state, &leftover);
                    leftover.clear();
                    bytes = &bytes[end + 1..];
                }
                if let Some(last) = sif_util::trace_measure!("split", memrchr(delim, bytes)) {
                    let (complete, incomplete) = bytes.split_at(last + 1);
                    if sif_util::trace_measure!("build_items", batch(complete, delim)) {
                        state.store(NEW, Ordering::Release);
                    }
                    bytes = incomplete;
                }
                leftover.extend_from_slice(bytes);
                continue;
            }
            #[cfg(feature = "profiling")]
            let _span = sif_util::trace::span("split_build_items");
            let mut start = 0;
            for end in memchr_iter(delim, bytes) {
                let line = &bytes[start..end];
                if leftover.is_empty() {
                    self.push(state, line);
                } else {
                    leftover.extend_from_slice(line);
                    self.push(state, &leftover);
                    leftover.clear();
                }
                start = end + 1;
            }
            leftover.extend_from_slice(&bytes[start..]);
        }
        if !leftover.is_empty() {
            self.push(state, &leftover);
        }
    }

    fn read_from_stdin(&self, event: &AtomicU8, ready: impl FnOnce()) -> bool {
        let mut state = self.command.lock().unwrap();
        let Ok((wake, cancelled)) = UnixStream::pair() else {
            ready();
            return false;
        };
        if state.close_stdin {
            let _ = wake.shutdown(std::net::Shutdown::Both);
        } else {
            state.wake = Some(wake);
        }
        ready();
        drop(state);
        self.feed(
            event,
            Cancellable {
                src: io::stdin(),
                cancelled,
            },
        );
        self.command.lock().unwrap().wake = None;
        true
    }

    fn read_from_command(
        &self,
        event: &AtomicU8,
        command: impl AsRef<OsStr>,
        environ: Option<&[OsString]>,
        ready: impl FnOnce(),
    ) -> bool {
        let command = command.as_ref();
        let mut state = self.command.lock().unwrap();
        assert!(state.pid.is_none(), "a reader source is already active");
        self.killed.store(false, Ordering::Release);
        state.command = Some(command.to_owned());
        state.wake = None;
        let Ok(mut cmd) = self.executor.exec_command(command, true) else {
            ready();
            return false;
        };
        if let Some(environ) = environ {
            sif_util::command_env(&mut cmd, environ);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let Ok((wake, cancelled)) = UnixStream::pair() else {
            ready();
            return false;
        };
        let Ok(mut child) = cmd.spawn() else {
            ready();
            return false;
        };
        state.pid = Some(child.id());
        state.wake = Some(wake);
        ready();
        drop(state);
        self.feed(
            event,
            Cancellable {
                src: child.stdout.take().unwrap(),
                cancelled,
            },
        );
        let exited = sif_util::observe_exit(child.id());
        let mut state = self.command.lock().unwrap();
        if exited.is_err() {
            let _ = sif_util::kill_process_group(child.id());
        }
        let status = child.wait();
        state.pid = None;
        state.wake = None;
        self.cmd_wait.notify_all();
        status.is_ok_and(|status| status.success())
    }

    fn read_files(
        &self,
        event: &AtomicU8,
        roots: &[String],
        opts: WalkerOpts,
        ignores: &[String],
    ) -> bool {
        let mut walker = Walker {
            opts,
            ignores: Ignores::new(ignores),
            abs_root: None,
            root_id: None,
            killed: &self.killed,
            push: |paths: &[u8]| {
                // NUL cannot occur in Unix pathnames, regardless of --read0.
                let added = if let Some(batch) = &self.batch {
                    batch(paths, 0)
                } else {
                    let mut added = false;
                    let mut start = 0;
                    for end in memchr_iter(0, paths) {
                        added |= (self.pusher)(&paths[start..end]);
                        start = end + 1;
                    }
                    added
                };
                if added {
                    event.store(NEW, Ordering::Release);
                }
            },
        };
        roots.iter().all(|root| walker.walk(Path::new(root)))
    }
}

/// Count paths through the real walker without starting the terminal or building items.
#[cfg(feature = "bench-internals")]
#[doc(hidden)]
pub fn bench_walk_files(roots: &[String]) -> usize {
    use std::sync::atomic::AtomicUsize;

    let count = AtomicUsize::new(0);
    let reader = Reader::with_batch(
        |_: &[u8]| unreachable!("walker publishes batches"),
        Arc::new(EventBox::<Event>::new()),
        Executor::new(""),
        false,
        false,
        Some(|bytes: &[u8], delim| {
            count.fetch_add(memchr_iter(delim, bytes).count(), Ordering::Relaxed);
            true
        }),
    );
    assert!(reader.read_files(
        &AtomicU8::new(READY),
        roots,
        WalkerOpts {
            file: true,
            follow: true,
            ..WalkerOpts::default()
        },
        &[],
    ));
    count.into_inner()
}

fn signal_ready(sender: Option<SyncSender<()>>) {
    if let Some(sender) = sender {
        let _ = sender.send(());
    }
}

struct Cancellable<F> {
    src: F,
    cancelled: UnixStream,
}

impl<F: AsFd> Read for Cancellable<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        read_cancellable(self.src.as_fd(), self.cancelled.as_fd(), buf)
    }
}

pub(crate) fn read_cancellable(
    src: BorrowedFd<'_>,
    cancelled: BorrowedFd<'_>,
    buf: &mut [u8],
) -> io::Result<usize> {
    let (_, cancelled) = sif_util::wait_readable(Some(src), Some(cancelled), None)?;
    if cancelled {
        return Ok(0);
    }
    sif_util::read(src, buf)
}

pub fn trim_path(path: &[u8]) -> &[u8] {
    let path = trim_path_prefix(path);
    if path.is_empty() { b"." } else { path }
}

fn trim_path_prefix(mut path: &[u8]) -> &[u8] {
    while matches!(path, [b'.', b'/' | b'\\', ..]) {
        path = &path[2..];
    }
    path
}

struct Ignores<'a> {
    base: Vec<&'a [u8]>,
    full: Vec<&'a [u8]>,
    suffix: Vec<Vec<u8>>,
}

impl<'a> Ignores<'a> {
    fn new(list: &'a [String]) -> Self {
        let mut result = Self {
            base: Vec::new(),
            full: Vec::new(),
            suffix: Vec::new(),
        };
        for ignore in list {
            let path = ignore.as_bytes();
            if path.starts_with(b"/") {
                result.suffix.push(path.to_vec());
            } else if path.contains(&b'/') {
                result.full.push(path);
                result.suffix.push([b"/", path].concat());
            } else {
                result.base.push(path);
            }
        }
        result
    }

    fn contains(&self, path: &[u8], base: &[u8]) -> bool {
        self.base.contains(&base)
            || self.full.contains(&path)
            || self.suffix.iter().any(|suffix| path.ends_with(suffix))
    }
}

struct Walker<'a, P> {
    opts: WalkerOpts,
    ignores: Ignores<'a>,
    abs_root: Option<PathBuf>,
    root_id: Option<(u64, u64)>,
    killed: &'a AtomicBool,
    push: P,
}

struct PathBatch<'a, P> {
    bytes: Vec<u8>,
    push: &'a P,
}

impl<'a, P: Fn(&[u8])> PathBatch<'a, P> {
    fn new(push: &'a P) -> Self {
        Self {
            bytes: Vec::new(),
            push,
        }
    }

    fn add(&mut self, path: &[u8], trailing_slash: bool) {
        self.bytes.extend_from_slice(path);
        if trailing_slash {
            self.bytes.push(b'/');
        }
        self.finish_path();
    }

    fn add_child(&mut self, prefix: &[u8], name: &[u8]) {
        if prefix.is_empty() {
            let name = trim_path(name);
            if name != b"." {
                self.add(name, false);
            }
        } else {
            self.bytes.extend_from_slice(prefix);
            self.bytes.extend_from_slice(name);
            self.finish_path();
        }
    }

    fn finish_path(&mut self) {
        self.bytes.push(0);
        if self.bytes.len() >= 16 * 1024 {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.bytes.is_empty() {
            (self.push)(&self.bytes);
            self.bytes.clear();
        }
    }
}

fn id(meta: &Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

struct Job {
    path: PathBuf,
    visit: bool,
}

struct Pending {
    jobs: Vec<Job>,
    active: usize,
    sleeping: usize,
    panicked: bool,
}

struct WorkQueue {
    pending: Mutex<Pending>,
    wake: Condvar,
}

struct Worker<'a> {
    queue: &'a WorkQueue,
    active: bool,
}

impl Worker<'_> {
    fn next(&mut self, children: &mut Vec<Job>, killed: &AtomicBool) -> Option<Job> {
        let mut pending = self.queue.pending.lock().unwrap();
        if self.active {
            pending.active -= 1;
            self.active = false;
        }
        let added = children.len();
        pending.jobs.append(children);
        if added != 0 && pending.sleeping != 0 {
            if added >= pending.sleeping {
                self.queue.wake.notify_all();
            } else {
                for _ in 0..added {
                    self.queue.wake.notify_one();
                }
            }
        }
        loop {
            if pending.panicked || killed.load(Ordering::Acquire) {
                self.queue.wake.notify_all();
                return None;
            }
            if let Some(job) = pending.jobs.pop() {
                pending.active += 1;
                self.active = true;
                return Some(job);
            }
            if pending.active == 0 {
                self.queue.wake.notify_all();
                return None;
            }
            pending.sleeping += 1;
            pending = self.queue.wake.wait(pending).unwrap();
            pending.sleeping -= 1;
        }
    }
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        if self.active {
            // An unwinding callback must not leave the other workers waiting for its job.
            let mut pending = self.queue.pending.lock().unwrap();
            pending.active -= 1;
            pending.panicked = true;
            self.queue.wake.notify_all();
        }
    }
}

struct WalkScratch<'a, P> {
    output: PathBatch<'a, P>,
    entries: Entries,
    prefix: Vec<u8>,
    children: Vec<Job>,
}

impl<'a, P: Fn(&[u8])> WalkScratch<'a, P> {
    fn new(push: &'a P) -> Self {
        Self {
            output: PathBatch::new(push),
            entries: Entries::default(),
            prefix: Vec::new(),
            children: Vec::new(),
        }
    }
}

fn walker_workers() -> usize {
    let cpus = thread::available_parallelism().map_or(4, usize::from);
    if cfg!(target_os = "macos") {
        match cpus {
            ..=8 => 4,
            9..=10 => 6,
            _ => 10,
        }
    } else {
        cpus.clamp(4, 32)
    }
}

impl<P: Fn(&[u8]) + Sync> Walker<'_, P> {
    fn walk(&mut self, root: &Path) -> bool {
        let Ok(meta) = fs::metadata(root) else {
            return false;
        };
        self.abs_root = if self.opts.follow {
            root.canonicalize().ok()
        } else {
            None
        };
        self.root_id = Some(id(&meta));
        let raw = root.as_os_str().as_bytes();
        let end = raw.iter().rposition(|&b| b != b'/').map_or(1, |i| i + 1);
        let root = Path::new(OsStr::from_bytes(&raw[..end]));
        let mut output = PathBatch::new(&self.push);
        let visit = self.visit(root, meta.is_dir(), false, None, &mut output);
        output.flush();
        if !visit {
            return true;
        }
        if self.killed.load(Ordering::Acquire) {
            return false;
        }
        if !meta.is_dir() {
            return true;
        }
        let mut scratch = WalkScratch::new(&self.push);
        let mut job = Job {
            path: root.into(),
            visit: false,
        };
        loop {
            self.read_dir(job, &mut scratch);
            scratch.output.flush();
            if self.killed.load(Ordering::Acquire) {
                return false;
            }
            // The caller handles a flat root or a single chain without spawning
            // parked workers. Once there is parallel work, it joins the pool.
            match scratch.children.len() {
                0 => return true,
                1 => job = scratch.children.pop().unwrap(),
                _ => break,
            }
        }
        let queue = WorkQueue {
            pending: Mutex::new(Pending {
                jobs: std::mem::take(&mut scratch.children),
                active: 0,
                sleeping: 0,
                panicked: false,
            }),
            wake: Condvar::new(),
        };
        thread::scope(|scope| {
            for _ in 1..walker_workers() {
                scope.spawn(|| self.run_worker(&queue, &mut WalkScratch::new(&self.push)));
            }
            self.run_worker(&queue, &mut scratch);
        });
        !self.killed.load(Ordering::Acquire)
    }

    fn run_worker(&self, queue: &WorkQueue, scratch: &mut WalkScratch<'_, P>) {
        let mut worker = Worker {
            queue,
            active: false,
        };
        while let Some(job) = worker.next(&mut scratch.children, self.killed) {
            self.read_dir(job, scratch);
            scratch.output.flush();
        }
    }

    fn read_dir(&self, job: Job, scratch: &mut WalkScratch<'_, P>) {
        let WalkScratch {
            output,
            entries,
            prefix,
            children,
        } = scratch;
        if job.visit
            && (!self.visit(&job.path, true, false, None, output)
                || self.killed.load(Ordering::Acquire))
        {
            return;
        }
        if entries.read(&job.path).is_err() {
            return;
        }
        prefix.clear();
        prefix.extend_from_slice(job.path.as_os_str().as_bytes());
        if !prefix.ends_with(b"/") {
            prefix.push(b'/');
        }
        let trimmed_prefix = trim_path_prefix(prefix);
        for (name, kind) in entries.iter() {
            if self.killed.load(Ordering::Acquire) {
                break;
            }
            if matches!(kind, Kind::File | Kind::Other) {
                if self.opts.file {
                    output.add_child(trimmed_prefix, name);
                }
                continue;
            }
            let path = job.path.join(OsStr::from_bytes(name));
            if kind == Kind::Dir {
                children.push(Job { path, visit: true });
                continue;
            }
            let target = fs::metadata(&path).ok().filter(Metadata::is_dir);
            let is_dir = target.is_some();
            if self.visit(&path, is_dir, is_dir, target.as_ref(), output)
                && is_dir
                && !self.killed.load(Ordering::Acquire)
            {
                children.push(Job { path, visit: false });
            }
        }
    }

    fn visit(
        &self,
        path: &Path,
        is_dir: bool,
        link: bool,
        target: Option<&Metadata>,
        output: &mut PathBatch<'_, P>,
    ) -> bool {
        let trimmed = trim_path(path.as_os_str().as_bytes());
        if trimmed == b"." {
            return true;
        }
        if link && (!self.opts.follow || self.is_root_ancestor(path)) {
            return false;
        }
        if is_dir {
            let base = if trimmed == b"/" {
                trimmed
            } else {
                trimmed.rsplit(|&byte| byte == b'/').next().unwrap()
            };
            if (!self.opts.hidden && base.starts_with(b".") && base != b"..")
                || self.ignores.contains(trimmed, base)
            {
                return false;
            }
            if self.opts.dir {
                output.add(trimmed, trimmed != b"/");
            }
        } else if self.opts.file {
            output.add(trimmed, false);
        }
        // The link itself is reported before fastwalk checks its ancestor inodes.
        target.is_none_or(|target| {
            let target = id(target);
            Some(target) != self.root_id
                && path.ancestors().skip(1).all(|parent| {
                    let parent = if parent.as_os_str().is_empty() {
                        Path::new(".")
                    } else {
                        parent
                    };
                    fs::metadata(parent).is_ok_and(|meta| id(&meta) != target)
                })
        })
    }

    fn is_root_ancestor(&self, path: &Path) -> bool {
        self.abs_root.as_ref().is_some_and(|root| {
            path.canonicalize()
                .is_ok_and(|target| target == Path::new("/") || root.starts_with(&target))
        })
    }
}
