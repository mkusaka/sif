//! Interactive half of Go's `Run`: reader, matcher, and terminal coordination.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Instant;

use sif_algo::Scheme;
use sif_util::util_unix::Executor;

use crate::cache::ChunkCache;
use crate::chunklist::{Chunk, ChunkList, ChunkSnapshot, Chunks};
use crate::constants::{
    COORDINATOR_DELAY_MAX, COORDINATOR_DELAY_STEP, EXIT_BECOME, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK,
};
use crate::events::{Event, EventType, QuitSignal, ReloadCommand};
use crate::filter::ItemBuilder;
use crate::functions::remove_files;
use crate::matcher::{MatchRequest, MatchResult, Matcher};
use crate::options::{NthTransform, Options, Printer, apply_nth};
use crate::pattern::{Pattern, PatternCache, PatternOptions};
use crate::proxy::NativePaneEnv;
use crate::reader::Reader;
use crate::terminal::{CoordinatorEvents, Exclusions, SearchRequest, Terminal, WithNthSpec};
use crate::tokenizer::{strip_last_delimiter, tokenize_decoded_fields};
use crate::{Item, Revision};

/// Run an interactive session after option postprocessing and proxy routing.
/// `native_pane` is captured by the entry point before spawning any threads.
pub fn run_interactive(mut opts: Options, native_pane: &NativePaneEnv) -> io::Result<i32> {
    let scheme = Scheme::new(&opts.scheme)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid scoring scheme"))?;
    let printer = match opts.output.take() {
        Some(output) => Printer::records(output),
        None => std::mem::replace(&mut opts.printer, Printer::discard()),
    };
    let events = Arc::new(CoordinatorEvents::new());
    let initial = opts.extract_reload_on_start();
    let terminal = sif_util::trace_measure!(
        "startup_construct_terminal",
        Terminal::new(
            &opts,
            Arc::clone(&events),
            Arc::new(Executor::new(&opts.with_shell)),
            printer,
            native_pane,
        )
    )?;
    let (command, env, current_files) = if initial.is_empty() {
        (std::ffi::OsString::new(), None, Vec::new())
    } else {
        let expanded = terminal.replace_placeholder_in_initial_command(&initial)?;
        (
            expanded.command,
            Some(terminal.environ()),
            expanded.temp_files,
        )
    };

    let tail = opts.tail.max(0) as usize;
    let header_lines = opts.header_lines.max(0) as usize;
    let mut chunks = ChunkList::new_unbuilt();
    chunks.tail = tail;
    chunks.header_lines = header_lines;
    let ingestion = Arc::new(Ingestion {
        builder: Mutex::new(BlockBuilder {
            builder: item_builder(&opts, None),
            pending: Vec::new(),
        }),
        chunks: Mutex::new(chunks),
    });
    let pusher = {
        let ingestion = Arc::clone(&ingestion);
        Box::new(move |bytes: &[u8]| {
            ingestion.push(bytes);
            true
        }) as Pusher
    };
    let batch = {
        let ingestion = Arc::clone(&ingestion);
        Box::new(move |bytes: &[u8], delim| {
            ingestion.push_block(bytes, delim);
            true
        }) as BatchPusher
    };
    let reader = Arc::new(Reader::with_batch(
        pusher,
        Arc::clone(&events),
        Executor::new(&opts.with_shell),
        opts.read_zero,
        true,
        Some(batch),
    ));
    let (ready, started) = mpsc::sync_channel(0);
    let input = opts.input.take();
    let roots = opts.walker_root.clone();
    let walker_opts = opts.walker_opts;
    let ignores = opts.walker_skip.clone();
    let source = Arc::clone(&reader);
    thread::spawn(move || {
        source.read_source(
            input,
            &roots,
            walker_opts,
            &ignores,
            &command,
            env.as_deref(),
            Some(ready),
        )
    });
    if started.recv().is_err() {
        remove_files(&current_files);
        return Err(io::Error::other("reader exited before startup"));
    }
    if opts.sync {
        events.unwatch([EventType::ReadNew]);
        while !events.wait(|batch| {
            batch.remove(&EventType::ReadNew);
            batch.contains_key(&EventType::ReadFin)
        }) {}
        events.watch([EventType::ReadNew]);
    }

    let mut pattern_opts = PatternOptions {
        fuzzy: opts.fuzzy,
        fuzzy_algo: opts.fuzzy_algo,
        extended: opts.extended,
        case: opts.case,
        normalize: opts.normalize,
        nth: opts.nth.clone(),
        delimiter: opts.delimiter.clone(),
        scheme,
        start_index: if tail > 0 { 0 } else { header_lines },
        ..PatternOptions::default()
    };
    pattern_opts.set_criteria(opts.criteria.clone());
    let matcher = Matcher::new(opts.tac, opts.threads.max(0) as usize, Arc::clone(&events));
    let height_unknown = opts.height.auto;
    let max_fit = if height_unknown {
        terminal.max_fit_and_pad().0.max(0) as usize
    } else {
        0
    };
    let deferred = opts.select1 || opts.exit0 || opts.sync;
    let terminal_thread = {
        let terminal = terminal.clone();
        let events = Arc::clone(&events);
        thread::spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| terminal.run_loop()));
            let error = match result {
                Ok(result) => result.err(),
                Err(_) => Some(io::Error::other("terminal thread panicked")),
            };
            if let Some(err) = error {
                events.set(Event::Quit(QuitSignal {
                    code: EXIT_ERROR,
                    err: Some(err),
                }));
            }
        })
    };
    if !deferred && !height_unknown {
        let _ = terminal.start(None);
    }
    let mut coordinator = Coordinator {
        opts: &opts,
        terminal,
        events,
        reader,
        matcher,
        ingestion,
        snapshot: ChunkSnapshot::default(),
        input_revision: Revision::default(),
        snapshot_revision: Revision::default(),
        header_lines,
        header_updated: false,
        excluded: Exclusions::default(),
        applied_with_nth: None,
        pattern_cache: PatternCache::default(),
        result_patterns: HashMap::new(),
        chunk_cache: Arc::new(ChunkCache::new()),
        pattern_opts,
        reading: true,
        use_snapshot: false,
        next_command: None,
        current_files,
        query: Vec::new(),
        sort: opts.sort > 0,
        ticks: 0,
        start_tick: 0,
        max_fit,
        height_unknown,
        deferred,
    };
    let result = coordinator.run();
    coordinator.matcher.stop();
    if !coordinator.terminal.has_exited() {
        coordinator.terminal.request_quit();
    }
    if terminal_thread.join().is_err() {
        return Err(io::Error::other("terminal thread panicked"));
    }
    if coordinator.events.peek(EventType::SearchNew)
        && let Some(Event::SearchNew(request)) = coordinator
            .events
            .wait(|batch| batch.remove(&EventType::SearchNew))
        && let Some(mut command) = request.command
    {
        command.cleanup();
    }
    if matches!(result, Ok(EXIT_BECOME)) {
        // Reap killed children before exec: SIGCHLD can interrupt the replacement shell.
        coordinator.reader.wait_for_command();
        coordinator.terminal.wait_for_commands();
        coordinator.terminal.run_become()?;
    }
    result
}

pub(crate) fn build_item_transformer(
    opts: &Options,
) -> impl for<'a> Fn(&'a Item) -> Cow<'a, [u8]> + '_ {
    let accept = opts.accept_nth.as_ref().map(|make| make(&opts.delimiter));
    move |item| {
        let original = if item.orig_text.is_some() {
            item.as_bytes(opts.ansi)
        } else {
            match item.text.to_str() {
                Cow::Borrowed(text) => Cow::Borrowed(text.as_bytes()),
                Cow::Owned(text) => Cow::Owned(text.into_bytes()),
            }
        };
        if let Some(accept) = &accept {
            let tokens = tokenize_decoded_fields(&original, &opts.delimiter);
            let mut transformed = apply_nth(accept, &tokens, item.index());
            transformed.truncate(strip_last_delimiter(&transformed, &opts.delimiter).len());
            Cow::Owned(transformed)
        } else {
            original
        }
    }
}

fn item_builder(opts: &Options, spec: Option<&Arc<WithNthSpec>>) -> ItemBuilder {
    let mut builder = ItemBuilder::new(opts.ansi, opts.delimiter.clone(), None);
    if let Some(spec) = spec {
        let transform = spec.transform.as_ref().map(|_| {
            let spec = Arc::clone(spec);
            Box::new(move |tokens: &[crate::Token], index, out: &mut Vec<u8>| {
                spec.transform.as_ref().unwrap()(tokens, index, out)
            }) as NthTransform
        });
        builder.set_transform(transform);
    } else if let Some(make) = &opts.with_nth {
        builder.set_transform(Some(make(&opts.delimiter)));
    }
    builder
}

fn remap_snapshot(snapshot: &mut ChunkSnapshot, builder: &mut ItemBuilder) {
    snapshot.pinned = snapshot
        .pinned
        .iter()
        .map(|item| builder.rebuild(item))
        .collect();
    snapshot.chunks = snapshot
        .chunks
        .iter()
        .map(|chunk| {
            Arc::new(Chunk::new(
                chunk
                    .items()
                    .iter()
                    .map(|item| builder.rebuild(item))
                    .collect(),
            ))
        })
        .collect();
}

type Pusher = Box<dyn Fn(&[u8]) -> bool + Sync + Send>;
type BatchPusher = Box<dyn Fn(&[u8], u8) -> bool + Sync + Send>;

/// Shared between ingestion and snapshot publication; the matcher only reads immutable chunks.
struct Ingestion {
    // If both locks are needed, take the builder first. This also makes a field
    // change wait for any in-flight block to publish with the old representation.
    builder: Mutex<BlockBuilder>,
    chunks: Mutex<ChunkList<()>>,
}

struct BlockBuilder {
    builder: ItemBuilder,
    pending: Vec<Item>,
}

impl Ingestion {
    fn push(&self, bytes: &[u8]) {
        let mut builder = self.builder.lock().unwrap();
        let item = builder.builder.build(bytes);
        self.chunks.lock().unwrap().push_built_item(item);
    }

    fn push_block(&self, bytes: &[u8], delim: u8) {
        let BlockBuilder { builder, pending } = &mut *self.builder.lock().unwrap();
        if builder.is_plain() {
            // Keep the fast path single-pass; tokenizing and parsing ANSI are
            // the expensive work that needs to stay off the snapshot lock.
            builder.push_block(&mut self.chunks.lock().unwrap(), bytes, delim);
            return;
        }
        builder.build_block(bytes, delim, |item| pending.push(item));
        let mut chunks = self.chunks.lock().unwrap();
        for item in pending.drain(..) {
            chunks.push_built_item(item);
        }
    }
}

struct Coordinator<'a> {
    opts: &'a Options,
    terminal: Terminal,
    events: Arc<CoordinatorEvents>,
    reader: Arc<Reader<Pusher, SearchRequest, BatchPusher>>,
    matcher: Matcher,
    ingestion: Arc<Ingestion>,
    snapshot: ChunkSnapshot,
    input_revision: Revision,
    snapshot_revision: Revision,
    header_lines: usize,
    header_updated: bool,
    excluded: Exclusions,
    applied_with_nth: Option<Arc<WithNthSpec>>,
    pattern_cache: PatternCache,
    // MatchResult carries query and merger revision, but not the Pattern.
    result_patterns: HashMap<Revision, HashMap<String, Arc<Pattern>>>,
    chunk_cache: Arc<ChunkCache>,
    pattern_opts: PatternOptions,
    reading: bool,
    use_snapshot: bool,
    next_command: Option<ReloadCommand>,
    current_files: Vec<PathBuf>,
    query: Vec<char>,
    sort: bool,
    ticks: usize,
    start_tick: usize,
    max_fit: usize,
    height_unknown: bool,
    deferred: bool,
}

impl Coordinator<'_> {
    fn run(&mut self) -> io::Result<i32> {
        loop {
            self.ticks += 1;
            // Never hold the event box while waiting for a reader or taking a terminal lock.
            let mut batch = self.events.wait(std::mem::take);
            if let Some(Event::Quit(signal)) = batch.remove(&EventType::Quit) {
                if let Some(Event::SearchNew(request)) = batch.remove(&EventType::SearchNew)
                    && let Some(mut command) = request.command
                {
                    command.cleanup();
                }
                self.cleanup(signal.code);
                return signal.err.map_or(Ok(signal.code), Err);
            }
            if batch.contains_key(&EventType::ReadFin) {
                batch.remove(&EventType::ReadNew);
            }
            let delay = !matches!(batch.get(&EventType::SearchNew), Some(Event::SearchNew(request)) if request.changed);
            for event in batch.into_values() {
                if let Some(code) = self.handle_event(event)? {
                    self.cleanup(code);
                    return Ok(code);
                }
            }
            if delay && self.reading {
                let steps = (self.ticks - self.start_tick)
                    .try_into()
                    .unwrap_or(u32::MAX);
                let timeout = COORDINATOR_DELAY_STEP
                    .saturating_mul(steps)
                    .min(COORDINATOR_DELAY_MAX);
                // Keep batching reader and matcher notifications, but don't
                // put a new query (or quit) behind the read throttle.
                #[cfg(feature = "profiling")]
                let _span = sif_util::trace::span("read_coalesce");
                self.events.coalesce_until(Instant::now() + timeout, |pending| {
                    pending.contains_key(&EventType::Quit)
                        || matches!(pending.get(&EventType::SearchNew), Some(Event::SearchNew(request)) if request.changed)
                });
            }
        }
    }

    fn cleanup(&mut self, code: i32) {
        if self.reading {
            self.reader.terminate(code != EXIT_BECOME);
        }
        remove_files(&std::mem::take(&mut self.current_files));
        if let Some(mut command) = self.next_command.take() {
            command.cleanup();
        }
    }

    fn clear_exclusions(&mut self) {
        if !self.excluded.indices.is_empty() {
            self.pattern_cache.clear();
        }
        self.excluded = Exclusions::default();
    }

    fn search_chunks(&self, snapshot: &ChunkSnapshot) -> Chunks {
        if self.opts.tail > 0 {
            snapshot.body(self.header_lines)
        } else {
            Arc::clone(&snapshot.chunks)
        }
    }

    fn pattern_builder(&mut self, query: &[char]) -> Arc<Pattern> {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("pattern_build");
        let query = query.iter().collect::<String>();
        self.pattern_cache
            .build(&query, &self.pattern_opts, &self.chunk_cache)
    }

    fn determine(&mut self, final_: bool) {
        if self.height_unknown {
            let items = self.snapshot.count().saturating_sub(self.header_lines);
            if items >= self.max_fit || final_ {
                self.deferred = false;
                self.height_unknown = false;
                let _ = self.terminal.start(Some(items));
            }
        } else if self.deferred {
            self.deferred = false;
            let _ = self.terminal.start(None);
        }
    }

    fn restart(&mut self, mut command: ReloadCommand) {
        if !self.use_snapshot {
            self.clear_exclusions();
        }
        self.reading = true;
        self.header_updated = false;
        self.start_tick = self.ticks;
        {
            let mut builder = self.ingestion.builder.lock().unwrap();
            self.ingestion.chunks.lock().unwrap().clear();
            builder.builder = item_builder(self.opts, self.applied_with_nth.as_ref());
        }
        self.input_revision.bump_major();
        self.current_files = std::mem::take(&mut command.temp_files);
        let (ready, started) = mpsc::sync_channel(0);
        let reader = Arc::clone(&self.reader);
        thread::spawn(move || reader.restart(&command, Some(ready)));
        // The new source must be cancellable before the next event is handled.
        let _ = started.recv();
    }

    fn reset_matcher(&mut self, cancel: bool) {
        let (paused, input) = self.terminal.input();
        if !paused {
            self.query = input;
        }
        if self.pattern_opts.revision != self.snapshot_revision {
            self.pattern_opts.revision = self.snapshot_revision;
            self.pattern_opts.start_index = if self.opts.tail > 0 {
                0
            } else {
                self.header_lines
            };
            self.pattern_opts
                .denylist
                .clone_from(&self.excluded.indices);
            self.pattern_cache.clear();
        }
        let query_chars = std::mem::take(&mut self.query);
        let pattern = self.pattern_builder(&query_chars);
        self.query = query_chars;
        let query = self.query.iter().collect::<String>();
        self.result_patterns
            .entry(self.snapshot_revision)
            .or_default()
            .insert(query.clone(), Arc::clone(&pattern));
        self.matcher.reset(
            MatchRequest {
                chunks: self.search_chunks(&self.snapshot),
                pattern,
                query,
                header_lines: self.header_lines,
                final_: !self.reading,
                sort: self.sort,
                revision: self.snapshot_revision,
            },
            cancel,
        );
    }

    fn publish_snapshot(&mut self, snapshot: ChunkSnapshot) {
        if !self.snapshot_revision.compatible(self.input_revision) {
            self.query.clear();
        }
        self.snapshot = snapshot;
        self.snapshot_revision = self.input_revision;
    }

    fn take_snapshot(&mut self) -> ChunkSnapshot {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("snapshot");
        let (snapshot, changed) =
            sif_util::trace_measure!("snapshot_wait", self.ingestion.chunks.lock().unwrap())
                .snapshot(self.opts.tail.max(0) as usize);
        if changed {
            self.input_revision.bump_minor();
        }
        snapshot
    }

    fn handle_event(&mut self, event: Event<SearchRequest>) -> io::Result<Option<i32>> {
        match event {
            Event::ReadNew | Event::ReadFin(_) => {
                let final_ = matches!(event, Event::ReadFin(_));
                let failed = if let Event::ReadFin(failed) = event {
                    remove_files(&std::mem::take(&mut self.current_files));
                    if let Some(command) = self.next_command.take() {
                        self.restart(command);
                        return Ok(None);
                    }
                    failed
                } else {
                    None
                };
                self.reading &= !final_;
                if self.use_snapshot && final_ {
                    self.clear_exclusions();
                    self.use_snapshot = false;
                }
                if !self.use_snapshot {
                    let snapshot = self.take_snapshot();
                    self.publish_snapshot(snapshot);
                }
                let total = self.snapshot.count();
                self.terminal.update_count(
                    total.saturating_sub(self.header_lines),
                    !self.reading,
                    failed,
                );
                if !self.use_snapshot && self.header_lines > 0 && !self.header_updated {
                    self.terminal
                        .update_header(self.snapshot.header(self.header_lines));
                    self.header_updated = total >= self.header_lines;
                }
                if self.height_unknown && !self.deferred {
                    self.determine(!self.reading);
                }
                if !self.use_snapshot || final_ {
                    self.reset_matcher(false);
                }
            }
            Event::SearchNew(request) => self.handle_search(request),
            Event::SearchProgress(progress) => self.terminal.update_progress(progress),
            Event::SearchFin(result) => return Ok(self.handle_result(result)),
            Event::Ready => (),
            Event::Quit(signal) => return signal.err.map_or(Ok(Some(signal.code)), Err),
        }
        Ok(None)
    }

    fn handle_search(&mut self, request: SearchRequest) {
        self.sort = request.sort;
        let revision = if self.use_snapshot {
            self.snapshot_revision
        } else {
            self.input_revision
        };
        let mut bump = false;
        if request.excluded.version != self.excluded.version
            && request.revision.compatible(revision)
        {
            self.excluded = request.excluded;
            bump = true;
        }
        if request.nth != self.pattern_opts.nth {
            self.pattern_opts.nth = request.nth;
            bump = true;
        }
        let header_changed = request.header_lines != self.header_lines;
        if header_changed {
            self.header_lines = request.header_lines;
            self.header_updated = false;
            if self.header_lines == 0 {
                self.terminal.update_header(Vec::new());
            }
        }
        let with_nth = request.with_nth.filter(|spec| {
            !self
                .applied_with_nth
                .as_ref()
                .is_some_and(|applied| Arc::ptr_eq(applied, spec))
        });
        let with_nth_changed = with_nth.is_some();
        let previous = self.snapshot_revision;
        let changed = bump || header_changed || with_nth_changed;
        if changed {
            self.pattern_cache.clear();
            self.chunk_cache = Arc::new(ChunkCache::new());
            self.ingestion.chunks.lock().unwrap().header_lines = self.header_lines;
            self.input_revision.bump_minor();
            self.snapshot_revision.bump_minor();
        }
        if let Some(spec) = with_nth {
            #[cfg(feature = "profiling")]
            let _span = sif_util::trace::span("rebuild_with_nth");
            self.matcher.cancel_scan();
            let keep_snapshot = self.use_snapshot || request.command.is_some();
            let same_input = self.snapshot_revision.compatible(self.input_revision);
            self.terminal.with_rendering_paused(Some(previous), || {
                let mut builder = item_builder(self.opts, Some(&spec));
                if keep_snapshot && !same_input {
                    remap_snapshot(&mut self.snapshot, &mut builder);
                    builder = item_builder(self.opts, Some(&spec));
                }
                let mut building = self.ingestion.builder.lock().unwrap();
                let mut chunks = self.ingestion.chunks.lock().unwrap();
                chunks.remap_items(|item| builder.rebuild(item));
                building.builder = builder;
                if keep_snapshot && same_input {
                    self.snapshot = chunks.snapshot(self.opts.tail.max(0) as usize).0;
                }
            });
            self.applied_with_nth = Some(spec);
            self.matcher.resume_scan();
        }
        let has_command = request.command.is_some();
        if let Some(command) = request.command {
            self.use_snapshot = command.sync;
            if self.reading {
                self.reader.terminate(true);
                if let Some(mut discarded) = self.next_command.replace(command) {
                    discarded.cleanup();
                }
            } else {
                self.restart(command);
            }
        }
        if !request.changed && !changed {
            return;
        }
        if !self.use_snapshot {
            let snapshot = self.take_snapshot();
            // Do not flicker an empty list when the same binding reloads and edits the query.
            if !has_command || snapshot.count() > 0 {
                self.publish_snapshot(snapshot);
            }
        }
        if header_changed {
            if self.snapshot.pinned.len() > self.header_lines {
                self.snapshot.pinned = self.snapshot.pinned[..self.header_lines].into();
            }
            self.terminal.update_count(
                self.snapshot.count().saturating_sub(self.header_lines),
                !self.reading,
                None,
            );
        }
        if (header_changed || with_nth_changed) && self.header_lines > 0 {
            self.terminal
                .update_header(self.snapshot.header(self.header_lines));
        }
        self.reset_matcher(true);
    }

    fn handle_result(&mut self, result: MatchResult) -> Option<i32> {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("publish");
        let merger = result.merger.as_ref()?;
        if self.deferred {
            let count = merger.len();
            if self.opts.select1 && count > 1 || self.opts.exit0 && !self.opts.select1 && count > 0
            {
                self.determine(merger.final_);
            } else if merger.final_ {
                if self.opts.exit0 && count == 0 || self.opts.select1 && count == 1 {
                    let mut printer = self.terminal.take_printer();
                    if self.opts.print_query {
                        printer.print(self.opts.query.as_bytes());
                    }
                    if !self.opts.expect.is_empty() {
                        printer.print(b"");
                    }
                    let transform = build_item_transformer(self.opts);
                    for item in merger.iter() {
                        printer.print(&transform(item.item));
                    }
                    return Some(if count == 0 { EXIT_NO_MATCH } else { EXIT_OK });
                }
                self.determine(true);
            }
        }
        let revision = merger.revision;
        let pattern = self
            .result_patterns
            .get(&revision)
            .and_then(|patterns| patterns.get(&result.query))
            .cloned();
        self.result_patterns.retain(|r, _| *r >= revision);
        self.terminal.update_list(result, pattern);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merger::Merger;
    use crate::options::{parse_options, post_process_options};
    use crate::terminal::test_terminal_with_printer;
    use std::time::Duration;

    // Keep the master open so the slave remains a valid terminal device. These sessions
    // should finish before rendering; no terminal emulator or timing of keypresses is needed.
    #[allow(unsafe_code)]
    fn test_tty() -> (std::fs::File, String) {
        use std::ffi::CStr;
        use std::os::fd::FromRawFd;
        use std::ptr;

        let (mut master, mut slave) = (-1, -1);
        let mut name = [0; libc::PATH_MAX as usize];
        // SAFETY: the descriptors are writable out-pointers. With null termios and winsize,
        // openpty uses the defaults. Fetch the slave path separately with a bounded buffer.
        let open = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        assert_eq!(open, 0, "{}", io::Error::last_os_error());
        // SAFETY: successful openpty returned two fresh, owned descriptors.
        let (master, _slave) = unsafe {
            (
                std::fs::File::from_raw_fd(master),
                std::fs::File::from_raw_fd(slave),
            )
        };
        // SAFETY: the slave is still open and name is writable for its stated length.
        let status = unsafe { libc::ttyname_r(slave, name.as_mut_ptr().cast(), name.len()) };
        assert_eq!(status, 0);
        let path = CStr::from_bytes_until_nul(&name)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        (master, path)
    }

    #[test]
    fn interactive_auto_exit_uses_the_command_line_matching_options() {
        let (master, tty) = test_tty();
        let (done, result) = mpsc::channel();
        let session = thread::spawn(move || {
            let _master = master;
            let cases = [
                ("a-x-b", &["--exact"][..], "ab", None),
                ("BETA", &["+i"][..], "beta", None),
                ("café", &["--literal"][..], "cafe", None),
                ("ab", &["--no-extended"][..], "a b", None),
                (
                    "needle:other",
                    &["--nth=2", "--delimiter=:"][..],
                    "needle",
                    None,
                ),
                (
                    "other:needle",
                    &["--nth=2", "--delimiter=:"][..],
                    "needle",
                    Some("other:needle"),
                ),
                (
                    "needle heading\nneedle",
                    &["--sync", "--header-lines=1"][..],
                    "needle",
                    Some("needle"),
                ),
                (
                    "needle heading\nneedle",
                    &["--header-lines=1", "--tail=2"][..],
                    "",
                    Some("needle"),
                ),
                (
                    "needle heading\nneedle discarded\nneedle",
                    &["--header-lines=1", "--tail=1"][..],
                    "needle",
                    Some("needle"),
                ),
            ];
            for (input, flags, query, accepted) in cases {
                let automatic = if accepted.is_some() {
                    "--select-1"
                } else {
                    "--exit-0"
                };
                let args = [automatic, "--bind=start:abort"]
                    .into_iter()
                    .chain(flags.iter().copied())
                    .map(str::to_owned)
                    .chain([format!("--query={query}")])
                    .collect::<Vec<_>>();
                let mut opts = parse_options(false, &args).unwrap();
                post_process_options(&mut opts);
                let (send_input, recv_input) = mpsc::channel();
                for line in input.lines() {
                    send_input.send(line.as_bytes().to_vec()).unwrap();
                }
                drop(send_input);
                let (output, records) = mpsc::channel();
                opts.input = Some(recv_input);
                opts.output = Some(output);
                opts.tty_default.clone_from(&tty);
                let status = run_interactive(opts, &NativePaneEnv::default()).unwrap();
                let expected = if accepted.is_some() {
                    EXIT_OK
                } else {
                    EXIT_NO_MATCH
                };
                assert_eq!(status, expected, "{args:?}, input {input:?}");
                assert_eq!(
                    records.try_iter().collect::<Vec<_>>(),
                    accepted.map(str::as_bytes).as_slice()
                );
            }
            done.send(()).unwrap();
        });
        match result.recv_timeout(Duration::from_secs(30)) {
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("automatic exit did not finish"),
            _ => session.join().unwrap(),
        }
    }

    #[test]
    fn deferred_search_waits_for_final_counts_unless_interaction_is_inevitable() {
        let cases = [
            // (options, match count, final, starts UI, automatic exit)
            (&["--select-1"][..], 0, false, false, None),
            (&["--select-1"][..], 1, false, false, None),
            (&["--select-1"][..], 2, false, true, None),
            (&["--select-1"][..], 0, true, true, None),
            (&["--select-1"][..], 1, true, false, Some(EXIT_OK)),
            (&["--exit-0"][..], 0, false, false, None),
            (&["--exit-0"][..], 1, false, true, None),
            (&["--exit-0"][..], 2, false, true, None),
            (&["--exit-0"][..], 0, true, false, Some(EXIT_NO_MATCH)),
            (&["--exit-0"][..], 1, true, true, None),
            (&["--exit-0", "--select-1"][..], 1, false, false, None),
            (
                &["--exit-0", "--select-1"][..],
                1,
                true,
                false,
                Some(EXIT_OK),
            ),
            (&["--exit-0", "--select-1"][..], 2, true, true, None),
            (&["--sync"][..], 2, false, false, None),
            (&["--sync"][..], 1, true, true, None),
        ];
        for (flags, count, final_, starts_ui, exit) in cases {
            let args = flags.iter().copied().chain([
                "--expect=ctrl-x",
                "--print-query",
                "--query=al",
                "--accept-nth=2",
                "--delimiter=:",
            ]);
            let args = args.map(str::to_owned).collect::<Vec<_>>();
            let opts = || parse_options(false, &args).unwrap();
            let (output, records) = mpsc::channel();
            let terminal = test_terminal_with_printer(opts(), Printer::records(output));
            let opts = opts();
            let events = Arc::new(CoordinatorEvents::new());
            let mut chunks = ChunkList::new_unbuilt();
            let mut builder = item_builder(&opts, None);
            for line in [b"alpha:one".as_slice(), b"alpine:two"]
                .into_iter()
                .take(count)
            {
                chunks.push_built_item(builder.build(line));
            }
            let (snapshot, _) = chunks.snapshot(0);
            let revision = Revision::default();
            let pass = || {
                let mut merger = Merger::pass(snapshot.chunks.clone(), false, revision, 0);
                merger.final_ = final_;
                Arc::new(merger)
            };
            let (merger, pass_merger) = (pass(), pass());
            let reader = Reader::with_batch(
                Box::new(|_: &[u8]| true) as Pusher,
                Arc::clone(&events),
                Executor::new("sh -c"),
                false,
                true,
                None,
            );
            let mut coordinator = Coordinator {
                opts: &opts,
                terminal,
                matcher: Matcher::new(false, 1, Arc::clone(&events)),
                events,
                reader: Arc::new(reader),
                ingestion: Arc::new(Ingestion {
                    builder: Mutex::new(BlockBuilder {
                        builder,
                        pending: Vec::new(),
                    }),
                    chunks: Mutex::new(chunks),
                }),
                snapshot,
                input_revision: revision,
                snapshot_revision: revision,
                header_lines: 0,
                header_updated: false,
                excluded: Exclusions::default(),
                applied_with_nth: None,
                pattern_cache: PatternCache::default(),
                result_patterns: HashMap::new(),
                chunk_cache: Arc::new(ChunkCache::new()),
                pattern_opts: PatternOptions::default(),
                reading: !final_,
                use_snapshot: false,
                next_command: None,
                current_files: Vec::new(),
                query: vec!['a', 'l'],
                sort: true,
                ticks: 0,
                start_tick: 0,
                max_fit: 0,
                height_unknown: false,
                deferred: true,
            };
            let pattern = coordinator.pattern_builder(&['a', 'l']);
            coordinator
                .result_patterns
                .entry(revision)
                .or_default()
                .insert("al".into(), Arc::clone(&pattern));
            let result = MatchResult {
                merger: Some(merger),
                pass_merger: Some(pass_merger),
                query: "al".into(),
                ..MatchResult::default()
            };
            let scenario = (flags, count, final_);
            assert_eq!(
                coordinator.handle_result(result.clone()),
                exit,
                "{scenario:?}"
            );
            assert_eq!(!coordinator.deferred, starts_ui, "{scenario:?}");
            if starts_ui {
                // Another result for the same input revision must still carry the matching
                // pattern, so preview/list highlighting uses the query that found the item.
                assert_eq!(coordinator.handle_result(result), None, "{scenario:?}");
                let displayed = coordinator.terminal.test_display_pattern().unwrap();
                assert!(Arc::ptr_eq(&displayed, &pattern), "{scenario:?}");
            }
            let expected: &[&[u8]] = match exit {
                Some(EXIT_OK) => &[b"al", b"", b"one"],
                Some(EXIT_NO_MATCH) => &[b"al", b""],
                _ => &[],
            };
            assert_eq!(
                records.try_iter().collect::<Vec<_>>(),
                expected,
                "{scenario:?}"
            );
        }
    }

    #[test]
    fn with_nth_rebuilds_tail_without_mutating_displayed_snapshot() {
        let opts = parse_options(false, &["--with-nth=2".into()]).unwrap();
        let mut builder = item_builder(&opts, None);
        let mut chunks = ChunkList::new_unbuilt();
        chunks.tail = 2;
        chunks.header_lines = 1;
        for line in [
            b"header old".as_slice(),
            b"discard discarded",
            b"left old1",
            b"right old2",
        ] {
            chunks.push_built_item(builder.build(line));
        }
        let (old, _) = chunks.snapshot(2);
        let replacement = parse_options(false, &["--with-nth=1".into()]).unwrap();
        let spec = Arc::new(WithNthSpec {
            transform: replacement.with_nth.unwrap()(&opts.delimiter).into(),
        });
        let mut builder = item_builder(&opts, Some(&spec));
        chunks.remap_items(|item| builder.rebuild(item));
        chunks.push_built_item(builder.build(b"latest old3"));
        let (new, _) = chunks.snapshot(2);
        let list = |snapshot: &ChunkSnapshot| {
            snapshot
                .items()
                .map(|item| (item.index(), item.text.to_str().into_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            list(&old),
            [(0, "old".into()), (2, "old1".into()), (3, "old2".into())]
        );
        assert_eq!(
            list(&new),
            [
                (0, "header".into()),
                (3, "right".into()),
                (4, "latest".into())
            ]
        );
        assert_eq!(
            new.items().last().unwrap().original_bytes(),
            b"latest old3".as_slice()
        );
    }
}
