use std::{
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
    ansi::{AnsiOffset, AnsiState, extract_color, extract_record_color},
    cache::ChunkCache,
    chunklist::{ChunkList, count_items},
    constants::{EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, SLAB16_SIZE, SLAB32_SIZE},
    events::Event,
    item::Item,
    kernels::{FieldOffsets, RecordRanges, dispatch_records},
    matcher::{MatchRequest, Scanner},
    options::{NthTransform, Options, Printer, apply_nth},
    pattern::{Pattern, PatternOptions},
    reader::Reader,
    tokenizer::{
        Delimiter, Token, strip_last_delimiter, tokenize_decoded_fields, tokenize_decoded_into,
        tokenize_record_into,
    },
};

struct RecordEnds<'a>(memchr::Memchr<'a>);

impl FieldOffsets for RecordEnds<'_> {
    #[inline]
    fn next_end(&mut self) -> Option<usize> {
        self.0.next()
    }
}

struct RecordOutput<F>(F);

impl<F: FnMut(usize, usize)> RecordRanges for RecordOutput<F> {
    #[inline]
    fn emit(&mut self, begin: usize, end: usize) {
        (self.0)(begin, end);
    }
}

/// Builds records in source order, preserving ANSI state across record boundaries.
pub struct ItemBuilder {
    ansi: bool,
    delimiter: Delimiter,
    with_nth: Option<NthTransform>,
    keep_original: bool,
    index: i32,
    state: Option<AnsiState>,
    previous_state: Option<AnsiState>,
    ansi_bytes: Vec<u8>,
    ansi_offsets: Vec<AnsiOffset>,
    field_tokens: Vec<Token>,
    field_bytes: Vec<u8>,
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
            ansi_bytes: Vec::new(),
            ansi_offsets: Vec::new(),
            field_tokens: Vec::new(),
            field_bytes: Vec::new(),
        }
    }

    fn process<'a>(&'a mut self, bytes: &'a [u8]) -> (&'a [u8], bool, Option<Arc<[AnsiOffset]>>) {
        if !self.ansi {
            return (bytes, false, None);
        }
        self.previous_state = self.state.take();
        let (text, rewritten, mut state) = extract_record_color(
            bytes,
            self.previous_state.as_ref(),
            &mut self.ansi_bytes,
            &mut self.ansi_offsets,
        );
        let offsets = &mut self.ansi_offsets;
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
        // Move the spans into a single Arc allocation, keeping the Vec's capacity.
        let colors = (!offsets.is_empty()).then(|| offsets.drain(..).collect());
        (text, rewritten, colors)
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
        let (mut text, colors) = if let Some(transform) = &self.with_nth {
            let tokens = &mut self.field_tokens;
            match &orig_text {
                Some(record) => tokenize_record_into(tokens, record, &self.delimiter),
                None => tokenize_decoded_into(tokens, bytes, &self.delimiter),
            }
            if self.ansi && tokens.len() > 1 {
                let mut state = self.previous_state.clone();
                for token in tokens.iter_mut() {
                    let next = extract_color(&token.text.to_bytes(), state.as_ref(), None).2;
                    let mut prefix = String::from("\x1b[m");
                    if let Some(s) = state {
                        use std::fmt::Write;
                        write!(&mut prefix, "{s}").unwrap();
                    }
                    state = next;
                    token.text.prepend(&prefix);
                }
            }
            let mut transformed = std::mem::take(&mut self.field_bytes);
            transformed.clear();
            transform(tokens, self.index, &mut transformed);
            tokens.clear();
            let (text, _, colors) = self.process(&transformed);
            let mut text = to_chars(text);
            self.field_bytes = transformed;
            let end = colors
                .as_deref()
                .unwrap_or_default()
                .iter()
                .filter(|a| a.color.bg.0 >= 0)
                .map(|a| a.offset[1] as usize)
                .max()
                .unwrap_or(0);
            text.trim_trailing_whitespaces(end);
            (text, colors)
        } else {
            let (text, rewritten, colors) = self.process(bytes);
            // When ANSI left the record unchanged, reuse the input block.
            let text = match (rewritten, arena_view) {
                (false, Some(view)) => view(),
                _ => to_chars(text),
            };
            (text, colors)
        };
        self.set_index(&mut text);
        Item {
            text,
            orig_text,
            colors,
        }
    }

    fn set_index(&mut self, text: &mut Chars) {
        text.index = self.index;
        self.index = self.index.wrapping_add(1);
    }

    pub(crate) fn push_block(&mut self, list: &mut ChunkList<()>, bytes: &[u8], delim: u8) {
        self.build_block(bytes, delim, |item| list.push_built_item(item));
    }

    pub(crate) fn is_plain(&self) -> bool {
        !self.ansi && !self.keep_original
    }

    pub(crate) fn build_block(&mut self, bytes: &[u8], delim: u8, mut push: impl FnMut(Item)) {
        let arena = TextArena::new(bytes);
        let mut ends = RecordEnds(memchr::memchr_iter(delim, bytes));
        if self.is_plain() {
            dispatch_records(
                &mut RecordOutput(|start, end| {
                    let mut text = arena.view(start..end);
                    self.set_index(&mut text);
                    push(Item {
                        text,
                        orig_text: None,
                        colors: None,
                    });
                }),
                &mut ends,
            );
        } else {
            dispatch_records(
                &mut RecordOutput(|start, end| {
                    let original = self.keep_original.then(|| arena.raw(start..end));
                    let item = self.build_with_original(
                        &bytes[start..end],
                        original,
                        Some(|| arena.view(start..end)),
                    );
                    push(item);
                }),
                &mut ends,
            );
        }
    }
}

#[cfg(test)]
#[path = "filter_tests.rs"]
mod tests;

fn output_item(item: &Item, opts: &OutputOptions, printer: &mut Printer) {
    if item.orig_text.is_none()
        && opts.accept.is_none()
        && let Some(runes) = item.text.runes()
    {
        return printer.print_runes(runes);
    }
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
        let transformed = apply_nth(transform, &tokens, item.index());
        printer.print(strip_last_delimiter(&transformed, &opts.delimiter));
    } else {
        printer.print(&original);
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
    let mut printer = match opts.output.take() {
        Some(output) => Printer::records(output),
        None => opts.printer,
    };
    if opts.print_query {
        printer.print(query.as_bytes());
        printer.flush();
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
        let state = Mutex::new((builder, make_slab(SLAB16_SIZE, SLAB32_SIZE), printer, false));
        // Print the matches of each read together, before waiting for the next.
        // The directory walker may call the record callback concurrently.
        let filter = |build: &mut dyn FnMut(&mut ItemBuilder, &mut dyn FnMut(Item))| {
            let (builder, slab, printer, found) = &mut *state.lock().unwrap();
            build(builder, &mut |item| {
                if (item.index() as usize) >= header && pattern.matches_item(&item, slab) {
                    output_item(&item, &output, printer);
                    if !*found {
                        // Do not hold back the first match for the rest of the read.
                        printer.flush();
                        *found = true;
                    }
                }
            });
            printer.flush();
            false
        };
        let reader = Reader::with_batch(
            |bytes: &[u8]| filter(&mut |builder, push| push(builder.build(bytes))),
            events,
            executor,
            opts.read_zero,
            false,
            Some(|bytes: &[u8], delim| {
                filter(&mut |builder, push| builder.build_block(bytes, delim, push))
            }),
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
            output_item(item.item, &output, &mut printer);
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
