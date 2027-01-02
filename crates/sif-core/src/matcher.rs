use std::collections::HashMap;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sif_util::{
    eventbox::EventBox,
    slab::{Slab, make_slab},
};

use crate::{
    cache::ChunkCache,
    chunklist::{Chunks, count_items},
    constants::{PROGRESS_MIN_DURATION, SLAB16_SIZE, SLAB32_SIZE},
    events::Event,
    merger::{Merger, Revision},
    pattern::Pattern,
    result::{RankedItem, radix_sort_results},
};

#[derive(Clone, Debug, Default)]
pub struct MatchResult {
    pub merger: Option<Arc<Merger>>,
    pub pass_merger: Option<Arc<Merger>>,
    pub cancelled: bool,
    pub query: String,
    pub header_lines: usize,
}

impl MatchResult {
    pub fn cacheable(&self) -> bool {
        self.merger.as_ref().is_some_and(|m| m.cacheable())
    }

    pub fn is_final(&self) -> bool {
        self.merger.as_ref().is_some_and(|m| m.final_)
    }
}

#[derive(Clone, Debug)]
pub struct MatchRequest {
    pub chunks: Chunks,
    pub pattern: Arc<Pattern>,
    pub query: String,
    pub header_lines: usize,
    pub final_: bool,
    pub sort: bool,
    pub revision: Revision,
}

impl MatchRequest {
    pub fn new(chunks: Chunks, pattern: Arc<Pattern>, sort: bool) -> Self {
        Self {
            query: pattern.as_str().into(),
            header_lines: pattern.options.start_index,
            revision: pattern.options.revision,
            chunks,
            pattern,
            final_: false,
            sort,
        }
    }
}

struct Worker {
    slab: Slab,
    scratch: Vec<RankedItem>,
}

/// Synchronous scanning with reusable, ownership-disjoint worker scratch space.
pub struct Scanner {
    partitions: usize,
    tac: bool,
    workers: Vec<Worker>,
}

impl Scanner {
    pub fn new(tac: bool, threads: usize) -> Self {
        let partitions = if threads == 0 {
            thread::available_parallelism().map_or(1, usize::from)
        } else {
            threads
        };
        Self {
            partitions,
            tac,
            workers: Vec::new(),
        }
    }

    pub fn scan(&mut self, request: &MatchRequest) -> MatchResult {
        self.scan_inner(request, || false, |_, _, _| ())
    }

    fn scan_inner(
        &mut self,
        request: &MatchRequest,
        cancelled: impl Fn() -> bool + Sync,
        progress: impl Fn(Instant, usize, usize) + Sync,
    ) -> MatchResult {
        let cancelled_result = || MatchResult {
            cancelled: true,
            ..MatchResult::default()
        };
        if cancelled() {
            return cancelled_result();
        }
        let result = |merger, pass_merger| MatchResult {
            merger: Some(merger),
            pass_merger: Some(pass_merger),
            cancelled: false,
            query: request.query.clone(),
            header_lines: request.header_lines,
        };
        let chunks = &request.chunks;
        let pattern = &request.pattern;
        let mut pass = if chunks.is_empty() {
            Merger::empty(request.revision)
        } else {
            Merger::pass(
                Arc::clone(chunks),
                self.tac,
                request.revision,
                pattern.options.start_index,
            )
        };
        pass.final_ = request.final_;
        let pass = Arc::new(pass);
        if chunks.is_empty() || pattern.is_empty() {
            return result(Arc::clone(&pass), pass);
        }
        pattern.cache.prune();
        let total = chunks.len();
        let n = crate::kernels::scanner_workers(self.partitions, total);
        self.workers
            .resize_with(n.max(self.workers.len()), || Worker {
                slab: make_slab(SLAB16_SIZE, SLAB32_SIZE),
                scratch: Vec::new(),
            });
        let sorted = request.sort && pattern.sortable();
        let tac = self.tac;
        let next = AtomicUsize::new(0);
        let count = AtomicUsize::new(0);
        let started = Instant::now();
        let work = |worker: &mut Worker| {
            let mut results = Vec::new();
            #[cfg(feature = "profiling")]
            let span = sif_util::trace::span("scan_worker");
            while !cancelled() {
                let i = next.fetch_add(1, Relaxed);
                let Some((chunk, index)) = crate::kernels::scan_ticket(chunks, i) else {
                    break;
                };
                pattern.match_chunk(chunk, index, &mut worker.slab, &mut results, &cancelled);
                let done = count.fetch_add(1, Relaxed) + 1;
                if done < total && !cancelled() {
                    progress(started, done, total);
                }
            }
            #[cfg(feature = "profiling")]
            {
                drop(span);
                worker.slab.scan_counters.emit();
            }
            if sorted && !cancelled() {
                sif_util::trace_measure!(
                    "sort",
                    radix_sort_results(&mut results, tac, &mut worker.scratch)
                );
            }
            results
        };
        let lists = if n == 1 {
            vec![work(&mut self.workers[0])]
        } else {
            thread::scope(|scope| {
                let running: Vec<_> = self.workers[..n]
                    .iter_mut()
                    .map(|worker| scope.spawn(|| work(worker)))
                    .collect();
                running
                    .into_iter()
                    .map(|thread| thread.join().unwrap())
                    .collect()
            })
        };
        if cancelled() {
            return cancelled_result();
        }
        let mut merger = sif_util::trace_measure!(
            "merge",
            Merger::from_lists(Arc::clone(chunks), lists, sorted, tac, request.revision)
        );
        merger.final_ = request.final_;
        result(Arc::new(merger), pass)
    }
}

#[derive(Default)]
struct Queue {
    pending: Option<(u64, MatchRequest)>,
    #[cfg(feature = "profiling")]
    queued_at: Option<Instant>,
    running: bool,
    paused: bool,
    stopped: bool,
}

#[derive(Default)]
struct Control {
    generation: AtomicU64,
    queue: Mutex<Queue>,
    change: Condvar,
}

pub struct Matcher {
    control: Arc<Control>,
    worker: Option<JoinHandle<()>>,
}

impl Matcher {
    /// Start the search loop; completed results and lossy progress use the coordinator's event box.
    pub fn new<S: Send + 'static>(
        tac: bool,
        threads: usize,
        events: Arc<EventBox<Event<S>>>,
    ) -> Self {
        let control = Arc::new(Control::default());
        let shared = Arc::clone(&control);
        let worker = thread::spawn(move || run(tac, threads, events, shared));
        Self {
            control,
            worker: Some(worker),
        }
    }

    pub fn reset(&self, request: MatchRequest, cancel: bool) {
        let mut queue = self.control.queue.lock().unwrap();
        let generation = if cancel {
            self.control
                .generation
                .fetch_add(1, Relaxed)
                .wrapping_add(1)
        } else {
            self.control.generation.load(Relaxed)
        };
        #[cfg(feature = "profiling")]
        {
            queue.queued_at = sif_util::trace::now();
        }
        queue.pending = Some((generation, request));
        self.control.change.notify_all();
    }

    pub fn cancel_scan(&self) {
        let mut queue = self.control.queue.lock().unwrap();
        queue.paused = true;
        self.control.generation.fetch_add(1, Relaxed);
        drop(
            self.control
                .change
                .wait_while(queue, |q| q.running)
                .unwrap(),
        );
    }

    pub fn resume_scan(&self) {
        self.control.queue.lock().unwrap().paused = false;
        self.control.change.notify_all();
    }

    pub fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.control.generation.fetch_add(1, Relaxed);
            self.control.queue.lock().unwrap().stopped = true;
            self.control.change.notify_all();
            worker.join().unwrap();
        }
    }
}

impl Drop for Matcher {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn report_progress<S>(
    events: &EventBox<Event<S>>,
    started: Instant,
    count: usize,
    total: usize,
) {
    report_elapsed_progress(events, started.elapsed(), count, total);
}

fn report_elapsed_progress<S>(
    events: &EventBox<Event<S>>,
    elapsed: Duration,
    count: usize,
    total: usize,
) {
    if elapsed > PROGRESS_MIN_DURATION {
        events.try_set(Event::SearchProgress(count as f32 / total as f32));
    }
}

fn run<S: Send + 'static>(
    tac: bool,
    threads: usize,
    events: Arc<EventBox<Event<S>>>,
    control: Arc<Control>,
) {
    let mut scanner = Scanner::new(tac, threads);
    let mut state: Option<(usize, bool, Revision, Arc<ChunkCache>)> = None;
    let mut cache: HashMap<String, MatchResult> = HashMap::new();
    loop {
        let (generation, request) = {
            let queue = control.queue.lock().unwrap();
            let mut queue = control
                .change
                .wait_while(queue, |q| !q.stopped && (q.paused || q.pending.is_none()))
                .unwrap();
            if queue.stopped {
                break;
            }
            queue.running = true;
            #[cfg(feature = "profiling")]
            sif_util::trace::complete("queueing", queue.queued_at.take());
            queue.pending.take().unwrap()
        };
        let cancelled = || control.generation.load(Relaxed) != generation;
        let count = count_items(&request.chunks);
        if !state.as_ref().is_some_and(|(n, sort, revision, cache)| {
            *n == count
                && *sort == request.sort
                && *revision == request.revision
                && Arc::ptr_eq(cache, &request.pattern.cache)
        }) {
            if state
                .as_ref()
                .is_some_and(|(_, _, r, _)| !r.compatible(request.revision))
            {
                request.pattern.cache.clear();
            }
            cache.clear();
            state = Some((
                count,
                request.sort,
                request.revision,
                Arc::clone(&request.pattern.cache),
            ));
        }
        let key = request.pattern.as_str();
        let cached = cache.get(key).filter(|r| r.is_final() == request.final_);
        let mut result = if let Some(result) = cached {
            #[cfg(feature = "profiling")]
            sif_util::trace::count("chunks_skipped_by_result_cache", request.chunks.len());
            result.clone()
        } else {
            scanner.scan_inner(&request, cancelled, |started, count, total| {
                report_progress(&events, started, count, total)
            })
        };
        control.queue.lock().unwrap().running = false;
        control.change.notify_all();
        // A cancelled scan implies this, because the generation never goes back.
        if cancelled() {
            continue;
        }
        if result.cacheable() {
            cache.insert(key.into(), result.clone());
        }
        result.query = request.query;
        result.header_lines = request.header_lines;
        events.set(Event::SearchFin(result));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Item,
        chunklist::{CHUNK_SIZE, Chunk},
        pattern::PatternOptions,
    };

    const SECOND_CHUNK: i32 = CHUNK_SIZE as i32;

    #[test]
    fn a_cancelled_scan_does_not_publish_an_empty_success() {
        let chunks = vec![Arc::new(Chunk::new(vec![Item::new(b"data", 0)]))].into();
        let pattern = Arc::new(Pattern::new(
            "data",
            PatternOptions::default(),
            Arc::default(),
        ));
        let request = MatchRequest::new(chunks, pattern, true);
        let mut scanner = Scanner::new(false, 1);
        let result = scanner.scan_inner(
            &request,
            || true,
            |_, _, _| panic!("cancelled scan reported progress"),
        );
        assert!(result.cancelled);
        assert!(result.merger.is_none() && result.pass_merger.is_none());
        let completed = scanner.scan(&request);
        assert!(!completed.cancelled);
        assert_eq!(completed.merger.unwrap().len(), 1);
    }

    #[test]
    fn stopping_a_matcher_joins_the_worker_once() {
        let mut matcher = Matcher::new(false, 1, Arc::new(EventBox::<Event<()>>::default()));
        matcher.stop();
        assert!(matcher.worker.is_none());
        assert!(matcher.control.queue.lock().unwrap().stopped);
        matcher.stop();
    }

    #[test]
    fn dropping_a_matcher_stops_and_joins_the_worker() {
        let matcher = Matcher::new(false, 1, Arc::new(EventBox::<Event<()>>::default()));
        let control = Arc::clone(&matcher.control);
        drop(matcher);
        assert!(control.queue.lock().unwrap().stopped);
        assert_eq!(Arc::strong_count(&control), 1);
    }

    #[test]
    fn cancelling_a_scan_pauses_the_worker_until_it_is_resumed() {
        let events = Arc::new(EventBox::<Event<()>>::default());
        let matcher = Matcher::new(false, 1, events);
        let generation = matcher.control.generation.load(Relaxed);
        matcher.cancel_scan();
        assert_ne!(matcher.control.generation.load(Relaxed), generation);
        matcher.reset(request("x", true), false);
        {
            let queue = matcher.control.queue.lock().unwrap();
            assert!(queue.paused && !queue.running && queue.pending.is_some());
        }
        matcher.resume_scan();
        let queue = matcher.control.queue.lock().unwrap();
        drop(
            matcher
                .control
                .change
                .wait_while(queue, |q| q.running || q.pending.is_some())
                .unwrap(),
        );
    }

    fn request(query: &str, sort: bool) -> MatchRequest {
        let chunks = [b"scattered x".as_slice(), b"x", b"nonmatch"]
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                let base = i * CHUNK_SIZE;
                let len = if i < 2 { CHUNK_SIZE } else { 1 };
                Arc::new(Chunk::new(
                    (0..len)
                        .map(|j| Item::new(if j == 0 { text } else { b"other" }, (base + j) as i32))
                        .collect(),
                ))
            })
            .collect();
        let pattern = Arc::new(Pattern::new(
            query,
            PatternOptions::default(),
            Arc::default(),
        ));
        MatchRequest::new(chunks, pattern, sort)
    }

    #[test]
    fn scan_reports_completed_chunks_except_the_last_and_keeps_pass_order() {
        let mut scanner = Scanner::new(false, 1);
        let progress = Mutex::new(Vec::new());
        let request = request("x", true);
        let result = scanner.scan_inner(
            &request,
            || false,
            |_, n, total| {
                progress.lock().unwrap().push((n, total));
            },
        );
        assert_eq!(progress.into_inner().unwrap(), [(1, 3), (2, 3)]);
        let indices = |merger: Arc<Merger>| merger.iter().map(|r| r.index()).collect::<Vec<_>>();
        assert_eq!(indices(result.merger.unwrap()), [SECOND_CHUNK, 0]);
        assert!(
            indices(result.pass_merger.unwrap())
                .into_iter()
                .eq(0..=2 * SECOND_CHUNK)
        );

        let empty_pattern = Arc::new(Pattern::new("", PatternOptions::default(), Arc::default()));
        let result = scanner.scan(&MatchRequest::new(
            Arc::clone(&request.chunks),
            empty_pattern,
            true,
        ));
        assert!(Arc::ptr_eq(
            &result.merger.unwrap(),
            &result.pass_merger.unwrap()
        ));
        let result = scanner.scan(&MatchRequest::new(Arc::from([]), request.pattern, true));
        assert!(Arc::ptr_eq(
            &result.merger.unwrap(),
            &result.pass_merger.unwrap()
        ));
    }

    #[test]
    fn matcher_reuses_only_results_for_the_same_sort_and_final_state() {
        let events = Arc::new(EventBox::<Event<()>>::default());
        let matcher = Matcher::new(false, 1, Arc::clone(&events));
        let search_fin = crate::events::EventType::SearchFin;
        let run = |request| {
            matcher.reset(request, false);
            events.coalesce_until(Instant::now() + Duration::from_secs(2), |pending| {
                pending.contains_key(&search_fin)
            });
            assert!(events.peek(search_fin), "matcher never published a result");
            let Event::SearchFin(result) =
                events.wait(|pending| pending.remove(&search_fin).unwrap())
            else {
                panic!("expected completed search");
            };
            result
        };
        let mut request = request("x", true);
        let first = run(request.clone()).merger.unwrap();
        request.query = "fresh query metadata".into();
        let same = run(request.clone());
        assert_eq!(same.query, request.query);
        assert!(Arc::ptr_eq(&first, &same.merger.unwrap()));
        request.final_ = true;
        let final_result = run(request.clone());
        assert!(final_result.is_final());
        let sorted = final_result.merger.unwrap();
        assert!(!Arc::ptr_eq(&first, &sorted));
        assert_eq!(
            sorted.iter().map(|r| r.index()).collect::<Vec<_>>(),
            [SECOND_CHUNK, 0]
        );
        request.sort = false;
        let unsorted = run(request.clone()).merger.unwrap();
        assert_eq!(
            unsorted.iter().map(|r| r.index()).collect::<Vec<_>>(),
            [0, SECOND_CHUNK]
        );

        // Cached chunk matches survive a minor revision, but not a major one.
        let (cache, chunk) = (&request.pattern.cache, &request.chunks[0]);
        cache.add(chunk, "marker", Default::default(), 0);
        request.revision.bump_minor();
        run(request.clone());
        assert!(cache.lookup(chunk, "marker").is_some());
        request.revision.bump_major();
        run(request.clone());
        assert!(cache.lookup(chunk, "marker").is_none());
    }

    #[test]
    fn progress_is_lossy_and_starts_after_the_threshold() {
        let events = EventBox::<Event<()>>::default();
        let search_progress = crate::events::EventType::SearchProgress;
        report_elapsed_progress(&events, PROGRESS_MIN_DURATION, 1, 4);
        assert!(!events.peek(search_progress));
        report_elapsed_progress(
            &events,
            PROGRESS_MIN_DURATION + Duration::from_nanos(1),
            1,
            4,
        );
        assert!(events.peek(search_progress));
        let event = events.wait(|pending| pending.remove(&search_progress));
        assert!(matches!(event, Some(Event::SearchProgress(0.25))));
    }
}
