use std::{
    borrow::Cow,
    io::{self, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use sif_algo::Scheme;
use sif_tui::{Attr, Color, EventType};
use sif_util::{
    chars::{ByteSlice, Chars, TextArena, to_chars},
    eventbox::EventBox,
    slab::make_slab,
    util_unix::Executor,
};

use crate::{
    actions::ActionType,
    ansi::{AnsiOffset, AnsiState, extract_color},
    cache::ChunkCache,
    chunklist::{ChunkList, count_items},
    constants::{EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, SLAB16_SIZE, SLAB32_SIZE},
    events::Event,
    item::Item,
    matcher::{MatchRequest, Scanner},
    options::{NthTransform, Options},
    pattern::{Pattern, PatternOptions},
    reader::Reader,
    tokenizer::{Delimiter, strip_last_delimiter, tokenize_decoded_fields},
};

/// Builds records in source order, preserving ANSI state across record boundaries.
pub struct ItemBuilder {
    ansi: bool,
    delimiter: Delimiter,
    with_nth: Option<NthTransform>,
    keep_original: bool,
    index: i32,
    state: Option<AnsiState>,
    previous_state: Option<AnsiState>,
}

impl ItemBuilder {
    pub fn new(ansi: bool, delimiter: Delimiter, with_nth: Option<NthTransform>) -> Self {
        Self {
            ansi,
            delimiter,
            keep_original: with_nth.is_some(),
            with_nth,
            index: 0,
            state: None,
            previous_state: None,
        }
    }

    fn process<'a>(&mut self, bytes: &'a [u8]) -> (Cow<'a, [u8]>, Vec<AnsiOffset>) {
        if !self.ansi {
            return (Cow::Borrowed(bytes), Vec::new());
        }
        self.previous_state = self.state.take();
        let (text, mut offsets, mut state) =
            extract_color(bytes, self.previous_state.as_ref(), None);
        if let Some(state) = &mut state
            && state.lbg.0 >= 0
            && let Some(last) = offsets.last()
        {
            let mut marker = last.clone();
            marker.offset[0] = marker.offset[1];
            marker.color.bg = state.lbg;
            marker.color.attr |= Attr::FULL_BG;
            offsets.push(marker);
            state.lbg = Color::DEFAULT;
        }
        self.state = state;
        (text, offsets)
    }

    pub(crate) fn set_transform(&mut self, with_nth: Option<NthTransform>) {
        self.keep_original = true;
        self.with_nth = with_nth;
    }

    pub(crate) fn rebuild(&mut self, item: &Item) -> Item {
        self.index = item.index();
        if let Some(raw) = &item.orig_text {
            self.build_with_original(raw, Some(raw.clone()), None::<fn() -> Chars>)
        } else {
            self.build(&item.text.to_bytes())
        }
    }

    pub fn build(&mut self, bytes: &[u8]) -> Item {
        let orig_text = self.keep_original.then(|| ByteSlice::from(bytes));
        self.build_with_original(bytes, orig_text, None::<fn() -> Chars>)
    }

    fn build_with_original(
        &mut self,
        bytes: &[u8],
        orig_text: Option<ByteSlice>,
        arena_view: Option<impl FnOnce() -> Chars>,
    ) -> Item {
        let (mut text, offsets) = if let Some(transform) = &self.with_nth {
            let mut tokens = tokenize_decoded_fields(bytes, &self.delimiter);
            if self.ansi && tokens.len() > 1 {
                let mut state = self.previous_state.clone();
                for token in &mut tokens {
                    let next = extract_color(&token.text.to_bytes(), state.as_ref(), None).2;
                    let mut prefix = String::from("\x1b[m");
                    if let Some(s) = state {
                        use std::fmt::Write;
                        write!(&mut prefix, "{s}").unwrap();
                    }
                    state = next;
                    Arc::get_mut(&mut token.text)
                        .expect("fresh token")
                        .prepend(&prefix);
                }
            }
            let transformed = transform(&tokens, self.index);
            let (text, offsets) = self.process(&transformed);
            let mut text = to_chars(text);
            let end = offsets
                .iter()
                .filter(|a| a.color.bg.0 >= 0)
                .map(|a| a.offset[1] as usize)
                .max()
                .unwrap_or(0);
            text.trim_trailing_whitespaces(end);
            (text, offsets)
        } else {
            let (text, offsets) = self.process(bytes);
            // When ANSI left the record unchanged, reuse the input block.
            let text = match (text, arena_view) {
                (Cow::Borrowed(_), Some(view)) => view(),
                (text, _) => to_chars(text),
            };
            (text, offsets)
        };
        self.set_index(&mut text);
        Item {
            text,
            orig_text,
            colors: (!offsets.is_empty()).then(|| offsets.into()),
        }
    }

    fn set_index(&mut self, text: &mut Chars) {
        text.index = self.index;
        self.index = self.index.wrapping_add(1);
    }

    pub(crate) fn push_block(&mut self, list: &mut ChunkList<()>, bytes: &[u8], delim: u8) {
        let arena = TextArena::new(bytes);
        let mut start = 0;
        if !self.ansi && !self.keep_original {
            for end in memchr::memchr_iter(delim, bytes) {
                let mut text = arena.view(start..end);
                self.set_index(&mut text);
                list.push_built_item(Item {
                    text,
                    orig_text: None,
                    colors: None,
                });
                start = end + 1;
            }
        } else {
            for end in memchr::memchr_iter(delim, bytes) {
                let original = self.keep_original.then(|| arena.raw(start..end));
                let item = self.build_with_original(
                    &bytes[start..end],
                    original,
                    Some(|| arena.view(start..end)),
                );
                list.push_built_item(item);
                start = end + 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunklist::CHUNK_SIZE;

    #[test]
    fn batched_records_match_single_push_across_tail_and_rebuild() {
        let records: &[&[u8]] = &[
            b"\x1b[41mold: header",
            b"",
            b"snow: \xe9\x9b\xaa ",
            b"bad: \xff ",
            b"\x1b[mnew: text",
        ];
        let transform = || -> NthTransform {
            Box::new(|tokens, _| {
                tokens
                    .last()
                    .map_or_else(Vec::new, |t| t.text.to_bytes().into_owned())
            })
        };
        for (ansi, with_nth) in [(false, false), (true, false), (false, true), (true, true)] {
            let builder = || {
                ItemBuilder::new(
                    ansi,
                    Delimiter::Literal(b":".to_vec()),
                    with_nth.then(transform),
                )
            };
            let (mut batched, mut single) = (builder(), builder());
            let mut batch_list = ChunkList::new_unbuilt();
            batch_list.header_lines = 2;
            batch_list.tail = 4;
            let mut expected = Vec::new();
            for n in [7, CHUNK_SIZE + 5, CHUNK_SIZE + 6] {
                let mut block = Vec::new();
                for i in expected.len()..expected.len() + n {
                    let record = records[i % records.len()];
                    block.extend_from_slice(record);
                    block.push(0);
                    expected.push(single.build(record));
                }
                batched.push_block(&mut batch_list, &block, 0);
            }
            let snapshot = batch_list.snapshot(4).0;
            let take = || {
                expected
                    .iter()
                    .take(2)
                    .chain(&expected[expected.len() - 4..])
            };
            let compare = |a: &Item, b: &Item| {
                assert_eq!(a.index(), b.index());
                assert_eq!(a.text.to_bytes(), b.text.to_bytes());
                assert_eq!(a.original_bytes(), b.original_bytes());
                assert_eq!(a.colors(), b.colors());
            };
            assert_eq!(snapshot.count(), 6);
            for (a, b) in snapshot.items().zip(take()) {
                compare(a, b);
            }
            let (mut rebuilt, mut oracle) = (builder(), builder());
            rebuilt.set_transform(None);
            oracle.set_transform(None);
            batch_list.remap_items(|item| rebuilt.rebuild(item));
            for ((a, b), before) in batch_list.items().zip(take()).zip(snapshot.items()) {
                compare(a, &oracle.rebuild(b));
                compare(before, b);
            }
        }
    }
}

fn output_item(item: &Item, opts: &OutputOptions, print: &mut dyn FnMut(&[u8])) {
    // Go keeps the raw input only for --with-nth; otherwise it encodes the
    // decoded search text, including one replacement character per bad byte.
    let original = if item.orig_text.is_some() {
        item.as_bytes(opts.ansi)
    } else {
        match item.text.to_str() {
            std::borrow::Cow::Borrowed(s) => std::borrow::Cow::Borrowed(s.as_bytes()),
            std::borrow::Cow::Owned(s) => std::borrow::Cow::Owned(s.into_bytes()),
        }
    };
    if let Some(transform) = &opts.accept {
        let tokens = tokenize_decoded_fields(&original, &opts.delimiter);
        let transformed = transform(&tokens, item.index());
        print(strip_last_delimiter(&transformed, &opts.delimiter));
    } else {
        print(&original);
    }
}

struct OutputOptions {
    ansi: bool,
    accept: Option<NthTransform>,
    delimiter: Delimiter,
}

/// Run filter mode with parsed, post-processed options.
pub fn run_filter(mut opts: Options) -> io::Result<i32> {
    let Some(query) = opts.filter.take() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "filter query required",
        ));
    };
    let Some(scheme) = Scheme::new(&opts.scheme) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid scoring scheme",
        ));
    };
    let mut print = if let Some(output) = opts.output.take() {
        Box::new(move |bytes: &[u8]| {
            let _ = output.send(bytes.into());
        }) as crate::options::Printer
    } else {
        opts.printer
    };
    if opts.print_query {
        print(query.as_bytes());
    }
    let sort = opts.sort > 0;
    let tail = opts.tail.max(0) as usize;
    let header = opts.header_lines.max(0) as usize;
    let streaming = !sort && !opts.tac && !opts.sync && tail == 0 && opts.bench == 0;
    let mut po = PatternOptions {
        fuzzy: opts.fuzzy,
        fuzzy_algo: opts.fuzzy_algo,
        extended: opts.extended,
        case: opts.case,
        normalize: opts.normalize,
        cacheable: false,
        nth: opts.nth,
        delimiter: opts.delimiter.clone(),
        scheme,
        start_index: if tail > 0 { 0 } else { header },
        ..PatternOptions::default()
    };
    po.set_criteria(opts.criteria);
    let cache = Arc::new(ChunkCache::new());
    let pattern = Arc::new(Pattern::new(&query, po, Arc::clone(&cache)));
    let output = OutputOptions {
        ansi: opts.ansi,
        accept: opts.accept_nth.as_ref().map(|f| f(&opts.delimiter)),
        delimiter: opts.delimiter.clone(),
    };
    let transform = opts.with_nth.as_ref().map(|f| f(&opts.delimiter));
    let builder = ItemBuilder::new(opts.ansi, opts.delimiter, transform);
    let executor = Executor::new(&opts.with_shell);
    let events = Arc::new(EventBox::<Event>::new());
    let start_cmd = opts
        .keymap
        .get(&EventType::Start.into())
        .and_then(|actions| {
            actions
                .iter()
                .rev()
                .find(|action| matches!(action.t, ActionType::Reload | ActionType::ReloadSync))
        })
        .map_or("", |action| action.a.as_str());
    let found = if streaming {
        let state = Mutex::new((builder, make_slab(SLAB16_SIZE, SLAB32_SIZE), print, false));
        let reader = Reader::new(
            |bytes: &[u8]| {
                // The directory walker may call this callback concurrently.
                let mut guard = state.lock().unwrap();
                let (builder, slab, print, found) = &mut *guard;
                let item = builder.build(bytes);
                if (item.index() as usize) >= header && pattern.matches_item(&item, slab) {
                    output_item(&item, &output, print);
                    *found = true;
                }
                false
            },
            events,
            executor,
            opts.read_zero,
            false,
        );
        reader.read_source(
            opts.input,
            &opts.walker_root,
            opts.walker_opts,
            &opts.walker_skip,
            start_cmd,
            None,
            None,
        );
        state.into_inner().unwrap().3
    } else {
        let mut list = ChunkList::new_unbuilt();
        list.tail = tail;
        list.header_lines = header;
        let state = Mutex::new((list, builder));
        let reader = Reader::with_batch(
            |bytes: &[u8]| {
                let (list, builder) = &mut *state.lock().unwrap();
                list.push_built_item(builder.build(bytes));
                true
            },
            events,
            executor,
            opts.read_zero,
            false,
            Some(|bytes: &[u8], delim| {
                let (list, builder) = &mut *state.lock().unwrap();
                builder.push_block(list, bytes, delim);
                true
            }),
        );
        let started = Instant::now();
        reader.read_source(
            opts.input,
            &opts.walker_root,
            opts.walker_opts,
            &opts.walker_skip,
            start_cmd,
            None,
            None,
        );
        let ingestion = started.elapsed();
        let (snapshot, _) = state.into_inner().unwrap().0.snapshot(tail);
        let chunks = if tail > 0 {
            snapshot.body(header)
        } else {
            snapshot.chunks
        };
        let mut request = MatchRequest::new(chunks, pattern, sort);
        request.query = query;
        let mut scanner = Scanner::new(opts.tac, opts.threads.max(0) as usize);
        if opts.bench > 0 {
            benchmark(
                &mut io::stdout().lock(),
                &mut scanner,
                &request,
                &cache,
                Duration::from_nanos(opts.bench as u64),
                ingestion,
            )?;
            return Ok(EXIT_OK);
        }
        let matched = scanner.scan(&request);
        let Some(merger) = matched.merger else {
            return Ok(EXIT_ERROR);
        };
        for item in merger.iter() {
            output_item(item.item, &output, &mut print);
        }
        !merger.is_empty()
    };
    Ok(if found { EXIT_OK } else { EXIT_NO_MATCH })
}

fn benchmark(
    out: &mut impl Write,
    scanner: &mut Scanner,
    request: &MatchRequest,
    cache: &ChunkCache,
    time: Duration,
    ingestion: Duration,
) -> io::Result<()> {
    let started = Instant::now();
    let (mut iterations, mut total, mut min, mut max) =
        (0u32, Duration::ZERO, Duration::MAX, Duration::ZERO);
    let items = count_items(&request.chunks);
    let matches = loop {
        cache.clear();
        let start = Instant::now();
        let result = scanner.scan(request);
        let elapsed = start.elapsed();
        let matches = result.merger.expect("uncancellable scan").len();
        min = min.min(elapsed);
        max = max.max(elapsed);
        total += elapsed;
        iterations += 1;
        if started.elapsed() >= time {
            break matches;
        }
    };
    let ms = |d: Duration| d.as_micros() as f64 / 1000.0;
    let ratio = if items == 0 {
        "NaN".into()
    } else {
        format!("{:.2}", matches as f64 / items as f64 * 100.0)
    };
    writeln!(
        out,
        "  {iterations} iterations  avg: {:.2}ms  min: {:.2}ms  max: {:.2}ms  total: {:.2}s  items: {items}  matches: {matches} ({ratio}%)  ingestion: {:.2}ms",
        ms(total / iterations),
        ms(min),
        ms(max),
        total.as_secs_f64(),
        ms(ingestion)
    )
}
