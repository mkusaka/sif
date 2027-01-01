//! Interactive half of Go's `Run`: reader, matcher, and terminal coordination.
#![allow(dead_code, unused_variables)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

use crate::cache::ChunkCache;
use crate::chunklist::{ChunkList, ChunkSnapshot, Chunks};
use crate::events::{Event, ReloadCommand};
use crate::filter::ItemBuilder;
use crate::matcher::{MatchResult, Matcher};
use crate::options::Options;
use crate::pattern::{Pattern, PatternCache, PatternOptions};
use crate::proxy::NativePaneEnv;
use crate::reader::Reader;
use crate::terminal::{CoordinatorEvents, Exclusions, SearchRequest, Terminal, WithNthSpec};
use crate::{Item, Revision};

/// Run an interactive session after option postprocessing and proxy routing.
/// `native_pane` is captured by the entry point before spawning any threads.
pub fn run_interactive(opts: Options, native_pane: &NativePaneEnv) -> io::Result<i32> {
    todo!("Run/interactive")
}

pub(crate) fn build_item_transformer(
    opts: &Options,
) -> impl for<'a> Fn(&'a Item) -> Cow<'a, [u8]> + '_ {
    let accept = opts.accept_nth.as_ref().map(|make| make(&opts.delimiter));
    move |item| match &accept {
        Some(accept) => Cow::Owned(item.accept_nth(opts.ansi, &opts.delimiter, accept)),
        None => item.as_bytes(opts.ansi),
    }
}

type Pusher = Box<dyn Fn(&[u8]) -> bool + Sync + Send>;
type BuildItem = fn(&[u8]) -> Option<Item>;

/// Shared between ingestion and snapshot publication; no terminal lock is
/// needed to take a snapshot, and the matcher only reads immutable chunks.
struct Ingestion {
    builder: ItemBuilder,
    chunks: ChunkList<BuildItem>,
}

struct Coordinator<'a> {
    opts: &'a Options,
    terminal: Terminal,
    events: Arc<CoordinatorEvents>,
    reader: Arc<Reader<Pusher, SearchRequest>>,
    matcher: Matcher,
    ingestion: Arc<Mutex<Ingestion>>,
    snapshot: ChunkSnapshot,
    input_revision: Revision,
    snapshot_revision: Revision,
    header_lines: usize,
    header_updated: bool,
    excluded: Exclusions,
    applied_with_nth: Option<Arc<WithNthSpec>>,
    pattern_cache: PatternCache,
    // MatchResult carries query and merger revision, but not the Pattern.
    result_patterns: HashMap<(Revision, String), Arc<Pattern>>,
    chunk_cache: Arc<ChunkCache>,
    pattern_opts: PatternOptions,
    reading: bool,
    use_snapshot: bool,
    next_command: Option<ReloadCommand>,
    current_command: Option<ReloadCommand>,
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
        todo!("Run/event coordination")
    }

    fn clear_exclusions(&mut self) {
        todo!("Run.clearExclusions")
    }

    fn search_chunks(&self, snapshot: &ChunkSnapshot) -> Chunks {
        todo!("Run.searchChunks")
    }

    fn pattern_builder(&mut self, query: &[char]) -> Arc<Pattern> {
        todo!("Run.patternBuilder")
    }

    fn determine(&mut self, final_: bool) {
        todo!("Run.determine")
    }

    fn restart(&mut self, command: ReloadCommand) {
        todo!("Run.restart")
    }

    fn reset_matcher(&mut self, cancel: bool) {
        todo!("Run.resetMatcher")
    }

    fn handle_event(&mut self, event: Event<SearchRequest>) -> io::Result<Option<i32>> {
        todo!("Run/event dispatch")
    }

    fn handle_search(&mut self, request: SearchRequest) {
        todo!("Run/EvtSearchNew")
    }

    fn handle_result(&mut self, result: MatchResult) -> Option<i32> {
        todo!("Run/EvtSearchFin")
    }
}
