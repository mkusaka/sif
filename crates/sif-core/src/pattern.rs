#[cfg(test)]
#[path = "pattern_tests.rs"]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sif_algo::{self as algo, Algo, Scheme};
use sif_util::{
    chars::{Chars, to_chars},
    slab::Slab,
};
use unicode_normalization::UnicodeNormalization;

use crate::{
    cache::{ChunkBitmap, ChunkCache},
    chunklist::Chunk,
    item::Item,
    kernels::{bitmap_test, bitmap_write},
    merger::Revision,
    options::{Case, Criterion, FuzzyAlgo},
    result::{Bounds, Offset, RankedItem},
    tokenizer::{Delimiter, Range, Token, strip_last_delimiter, tokenize, transform},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermType {
    Fuzzy,
    Exact,
    ExactBoundary,
    Prefix,
    Suffix,
    Equal,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Term {
    pub typ: TermType,
    pub inv: bool,
    pub text: Vec<char>,
    pub alt: Vec<char>,
    pub case_sensitive: bool,
    pub normalize: bool,
}

pub type TermSet = Vec<Term>;

fn nfc_query(text: &str) -> (String, bool) {
    let nfc: String = text.nfc().collect();
    if nfc == text || text.nfd().eq(text.chars()) {
        (nfc, true)
    } else {
        (text.into(), false)
    }
}

fn nfd_alt(text: &str, enabled: bool) -> Vec<char> {
    if enabled && !text.nfd().eq(text.chars()) {
        text.nfd().collect()
    } else {
        Vec::new()
    }
}

fn make_term(text: &str, case: Case, normalize: bool, alt: bool) -> Term {
    let lower: String = text.chars().map(algo::to_lower).collect();
    let case_sensitive = case == Case::Respect || case == Case::Smart && text != lower;
    let normalize = normalize && lower.chars().all(|c| algo::normalize_rune(c) == c);
    let text = if case_sensitive { text } else { &lower };
    Term {
        typ: TermType::Fuzzy,
        inv: false,
        text: text.chars().collect(),
        alt: nfd_alt(text, alt),
        case_sensitive,
        normalize,
    }
}

pub fn parse_terms(fuzzy: bool, case: Case, normalize: bool, query: &str) -> Vec<TermSet> {
    use TermType::*;
    let (query, alt) = if normalize {
        nfc_query(query)
    } else {
        (query.into(), false)
    };
    let query = query.replace("\\ ", "\t");
    let mut sets = Vec::new();
    let mut set = Vec::new();
    let mut switch_set = false;
    let mut after_bar = false;
    for token in query.split(' ').filter(|s| !s.is_empty()) {
        let token = token.replace('\t', " ");
        // Case and normalization are determined before removing term operators.
        let lower: String = token.chars().map(algo::to_lower).collect();
        let case_sensitive = case == Case::Respect || case == Case::Smart && token != lower;
        let normalize = normalize && lower.chars().all(|c| algo::normalize_rune(c) == c);
        let mut text = if case_sensitive {
            token.as_str()
        } else {
            lower.as_str()
        };
        let mut typ = if fuzzy { Fuzzy } else { Exact };
        if !set.is_empty() && !after_bar && text == "|" {
            switch_set = false;
            after_bar = true;
            continue;
        }
        after_bar = false;
        let inv = text.starts_with('!');
        if inv {
            text = &text[1..];
            typ = Exact;
        }
        if text != "$" && text.ends_with('$') {
            text = &text[..text.len() - 1];
            typ = Suffix;
        }
        if text.len() > 2 && text.starts_with('\'') && text.ends_with('\'') {
            text = &text[1..text.len() - 1];
            typ = ExactBoundary;
        } else if let Some(rest) = text.strip_prefix('\'') {
            text = rest;
            typ = if fuzzy && !inv { Exact } else { Fuzzy };
        } else if let Some(rest) = text.strip_prefix('^') {
            text = rest;
            typ = if typ == Suffix { Equal } else { Prefix };
        }
        if !text.is_empty() {
            if switch_set {
                sets.push(std::mem::take(&mut set));
            }
            let chars = if normalize {
                text.chars().map(algo::normalize_rune).collect()
            } else {
                text.chars().collect()
            };
            set.push(Term {
                typ,
                inv,
                text: chars,
                alt: nfd_alt(text, alt),
                case_sensitive,
                normalize,
            });
            switch_set = true;
        }
    }
    if !set.is_empty() {
        sets.push(set);
    }
    sets
}

#[derive(Debug, Clone)]
pub struct PatternOptions {
    pub fuzzy: bool,
    pub fuzzy_algo: FuzzyAlgo,
    pub extended: bool,
    pub case: Case,
    pub normalize: bool,
    pub forward: bool,
    pub with_pos: bool,
    pub cacheable: bool,
    pub nth: Vec<Range>,
    pub delimiter: Delimiter,
    pub revision: Revision,
    pub criteria: Vec<Criterion>,
    pub scheme: Scheme,
    pub denylist: HashSet<i32>,
    pub start_index: usize,
}

impl Default for PatternOptions {
    fn default() -> Self {
        Self {
            fuzzy: true,
            fuzzy_algo: FuzzyAlgo::V2,
            extended: true,
            case: Case::Smart,
            normalize: true,
            forward: true,
            with_pos: false,
            cacheable: true,
            nth: Vec::new(),
            delimiter: Delimiter::Awk,
            revision: Revision::default(),
            criteria: vec![Criterion::Score, Criterion::Length],
            scheme: Scheme::new("default").unwrap(),
            denylist: HashSet::new(),
            start_index: 0,
        }
    }
}

impl PatternOptions {
    pub fn set_criteria(&mut self, criteria: Vec<Criterion>) {
        self.forward = true;
        self.with_pos = false;
        for c in criteria.iter().skip(1).rev() {
            match c {
                Criterion::Chunk => self.with_pos = true,
                Criterion::End => self.forward = false,
                Criterion::Begin => self.forward = true,
                Criterion::Pathname => {
                    self.with_pos = true;
                    self.forward = false;
                }
                _ => (),
            }
        }
        self.criteria = criteria;
    }
}

#[derive(Debug)]
pub struct Pattern {
    pub options: PatternOptions,
    pub cache: Arc<ChunkCache>,
    text: String,
    basic: Option<Term>,
    term_sets: Vec<TermSet>,
    sortable: bool,
    cacheable: bool,
    cache_key: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ItemMatch {
    pub points: [u16; 4],
    pub offsets: Vec<Offset>,
    pub positions: Option<Vec<usize>>,
}

fn trim_query(query: &str) -> &str {
    let mut text = query.trim_start_matches(' ');
    while text.ends_with(' ') && !text.ends_with("\\ ") {
        text = &text[..text.len() - 1];
    }
    text
}

/// Scope a pattern cache to one set of options, revision, and exclusions.
#[derive(Default)]
pub struct PatternCache(HashMap<String, Arc<Pattern>>);

impl PatternCache {
    pub fn build(
        &mut self,
        query: &str,
        options: &PatternOptions,
        cache: &Arc<ChunkCache>,
    ) -> Arc<Pattern> {
        let key = if options.extended {
            trim_query(query)
        } else {
            query
        };
        if let Some(pattern) = self.0.get(key) {
            return Arc::clone(pattern);
        }
        let pattern = Arc::new(Pattern::new(query, options.clone(), Arc::clone(cache)));
        self.0.insert(pattern.as_str().into(), Arc::clone(&pattern));
        pattern
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

// Skip whole runs of records that cannot contain the query's first byte. Searching
// the arena instead of a single slice at a time avoids restarting memchr for
// every record. The rest of the query must fit before that record's delimiter.
fn ascii_batch_candidates(chunk: &Chunk, term: &Term) -> Option<ChunkBitmap> {
    let (&head, tail) = term.text.split_first()?;
    if !term.text.iter().all(char::is_ascii) {
        return None;
    }
    let runs = chunk.ascii_runs();
    if runs.is_empty() {
        return None;
    }
    let query = |c: char| {
        let byte = c as u8;
        let other = if term.case_sensitive {
            byte
        } else {
            byte.to_ascii_uppercase()
        };
        (byte, other)
    };
    let (a, b) = query(head);
    let repeated = tail.iter().all(|&c| c == head);
    let mut candidates = [u64::MAX; crate::chunklist::CHUNK_SIZE.div_ceil(64)];
    let mut filtered = false;
    for run in runs {
        let (arena, _) = chunk.items()[run.first_item].text.ascii_span().unwrap();
        let base = run.bounds.start;
        let bytes = &arena[run.bounds.clone()];
        // Dense queries would redo most forward scans in the scorer. Check a
        // small prefix only; a run that is skipped still goes through scoring.
        if !repeated || tail.is_empty() {
            let sample = &bytes[..bytes.len().min(256)];
            if sample.len() < 128 || memchr::memchr2_iter(a, b, sample).nth(3).is_some() {
                continue;
            }
        }
        filtered = true;
        let mut hits = memchr::memchr2_iter(a, b, bytes);
        let mut hit = hits.next();
        let mut start = 0;
        for (index, &end) in (run.first_item..).zip(&run.ends) {
            let end = end as usize - base;
            while hit.is_some_and(|hit| hit < start) {
                hit = hits.next();
            }
            let passes = if repeated {
                hit.is_some_and(|hit| hit < end)
                    && tail.iter().all(|_| {
                        hit = hits.next();
                        hit.is_some_and(|hit| hit < end)
                    })
            } else {
                hit.is_some_and(|hit| {
                    hit < end && {
                        let mut rest = &bytes[hit + 1..end];
                        tail.iter().all(|&c| {
                            let (a, b) = query(c);
                            if let Some(next) = memchr::memchr2(a, b, rest) {
                                rest = &rest[next + 1..];
                                true
                            } else {
                                false
                            }
                        })
                    }
                })
            };
            if !passes {
                bitmap_write(&mut candidates, index, false);
            }
            start = end + 1;
        }
    }
    filtered.then_some(candidates)
}

impl Pattern {
    pub fn new(query: &str, options: PatternOptions, cache: Arc<ChunkCache>) -> Self {
        let (text, basic, term_sets, sortable, cacheable, cache_key) = if options.extended {
            let query = trim_query(query);
            let sets = parse_terms(options.fuzzy, options.case, options.normalize, query);
            let sortable = sets.iter().flatten().any(|t| !t.inv);
            let expected = if options.fuzzy {
                TermType::Fuzzy
            } else {
                TermType::Exact
            };
            let cacheable = options.cacheable
                && sets
                    .iter()
                    .all(|s| matches!(&s[..], [t] if !t.inv && t.typ == expected));
            let key = sets
                .iter()
                .filter_map(|s| match &s[..] {
                    [t] if !t.inv && (options.fuzzy || t.typ == TermType::Exact) => {
                        Some(t.text.iter().collect::<String>())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\t");
            (query.into(), None, sets, sortable, cacheable, key)
        } else {
            let (query, alt) = if options.normalize {
                nfc_query(query)
            } else {
                (query.into(), false)
            };
            let mut term = make_term(&query, options.case, options.normalize, alt);
            if !options.fuzzy {
                term.typ = TermType::Exact;
            }
            let text: String = term.text.iter().collect();
            (
                text.clone(),
                Some(term),
                Vec::new(),
                true,
                options.cacheable,
                text,
            )
        };
        Self {
            options,
            cache,
            text,
            basic,
            term_sets,
            sortable,
            cacheable,
            cache_key,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
    pub fn cache_key(&self) -> &str {
        &self.cache_key
    }
    pub fn sortable(&self) -> bool {
        self.sortable
    }
    pub fn cacheable(&self) -> bool {
        self.cacheable
    }
    pub fn term_sets(&self) -> &[TermSet] {
        &self.term_sets
    }

    pub fn is_empty(&self) -> bool {
        self.options.denylist.is_empty()
            && self
                .basic
                .as_ref()
                .map_or(self.term_sets.is_empty(), |t| t.text.is_empty())
    }

    pub fn transform_input(&self, item: &Item) -> Vec<Token> {
        let text = item.text.to_str();
        let tokens = tokenize(text.as_bytes(), &self.options.delimiter);
        let mut selected = transform(&tokens, &self.options.nth);
        if !self.options.delimiter.is_awk()
            && let Some(last) = selected.last_mut()
        {
            let bytes = last.text.to_bytes();
            let stripped = strip_last_delimiter(&bytes, &self.options.delimiter);
            if stripped.len() != bytes.len() {
                last.text = Arc::new(to_chars(stripped));
            }
        }
        selected
    }

    fn algo(&self, typ: TermType) -> Algo {
        match typ {
            TermType::Fuzzy => match self.options.fuzzy_algo {
                FuzzyAlgo::V1 => algo::fuzzy_match_v1,
                FuzzyAlgo::V2 => algo::fuzzy_match_v2,
            },
            TermType::Exact => algo::exact_match_naive,
            TermType::ExactBoundary => algo::exact_match_boundary,
            TermType::Prefix => algo::prefix_match,
            TermType::Suffix => algo::suffix_match,
            TermType::Equal => algo::equal_match,
        }
    }

    fn find_term(
        &self,
        term: &Term,
        item: &Item,
        tokens: Option<&[Token]>,
        with_pos: bool,
        slab: &mut Slab,
    ) -> Option<(Offset, i32, Option<Vec<usize>>)> {
        let algo = self.algo(term.typ);
        let mut run = |input: &Chars, query: &[char], prefix: i32| {
            let (found, mut positions) = algo(
                &self.options.scheme,
                term.case_sensitive,
                term.normalize,
                self.options.forward,
                input,
                query,
                with_pos,
                slab,
            )?;
            if prefix != 0
                && let Some(pos) = &mut positions
            {
                for i in pos {
                    *i += prefix as usize;
                }
            }
            Some((
                [found.start as i32 + prefix, found.end as i32 + prefix],
                found.score,
                positions,
            ))
        };
        let mut search = |query: &[char]| match tokens {
            Some(tokens) => tokens
                .iter()
                .find_map(|t| run(&t.text, query, t.prefix_length)),
            None => run(&item.text, query, 0),
        };
        search(&term.text).or_else(|| (!term.alt.is_empty()).then(|| search(&term.alt)).flatten())
    }

    fn visit_matches(
        &self,
        item: &Item,
        tokens: Option<&[Token]>,
        with_pos: bool,
        slab: &mut Slab,
        mut visit: impl FnMut(Offset, Option<Vec<usize>>),
    ) -> Option<i32> {
        if let Some(term) = &self.basic {
            let (off, score, pos) = self.find_term(term, item, tokens, with_pos, slab)?;
            visit(off, pos);
            return Some(score);
        }
        let mut score = 0;
        for set in &self.term_sets {
            let mut matched = None;
            for t in set {
                match self.find_term(t, item, tokens, with_pos, slab) {
                    Some(found) if !t.inv => {
                        matched = Some(found);
                        break;
                    }
                    None if t.inv => matched = Some(([0, 0], 0, None)),
                    _ => (),
                }
            }
            let (off, points, pos) = matched?;
            visit(off, pos);
            score += points;
        }
        Some(score)
    }

    pub fn match_item(&self, item: &Item, with_pos: bool, slab: &mut Slab) -> Option<ItemMatch> {
        let tokens = (!self.options.nth.is_empty()).then(|| self.transform_input(item));
        let mut offsets = Vec::new();
        let mut positions = (with_pos && self.options.extended).then(Vec::new);
        let score = self.visit_matches(item, tokens.as_deref(), with_pos, slab, |off, pos| {
            offsets.push(off);
            if let Some(all) = &mut positions {
                if let Some(pos) = pos {
                    all.extend(pos);
                } else {
                    all.extend((off[0] as usize)..(off[1] as usize));
                }
            } else {
                positions = pos;
            }
        })?;
        let points = crate::result::build_points(item, &mut offsets, score, &self.options.criteria);
        Some(ItemMatch {
            points,
            offsets,
            positions,
        })
    }

    pub fn matches_item(&self, item: &Item, slab: &mut Slab) -> bool {
        let tokens = (!self.options.nth.is_empty()).then(|| self.transform_input(item));
        self.visit_matches(item, tokens.as_deref(), false, slab, |_, _| {})
            .is_some()
    }

    pub fn match_chunk(
        &self,
        chunk: &Arc<Chunk>,
        chunk_index: u32,
        slab: &mut Slab,
        out: &mut Vec<RankedItem>,
        cancelled: impl Fn() -> bool,
    ) {
        let key = self.cache_key();
        let cached = self
            .cacheable
            .then(|| self.cache.lookup(chunk, key))
            .flatten()
            .or_else(|| self.cache.search(chunk, key));
        #[cfg(feature = "profiling")]
        if cached.is_some_and(|bits| bits.iter().all(|&word| word == 0)) {
            slab.scan_counters.chunks_skipped_by_cache += 1;
        } else {
            slab.scan_counters.chunks_scanned += 1;
        }
        let mut bitmap = ChunkBitmap::default();
        let start = out.len();
        let tokens =
            (!self.options.nth.is_empty()).then(|| chunk.token_slots(self.options.revision));
        let direct = if tokens.is_none() && self.options.denylist.is_empty() {
            match &self.term_sets[..] {
                [set] => match &set[..] {
                    [t] if !t.inv && t.typ == TermType::Fuzzy && t.alt.is_empty() => Some(t),
                    _ => None,
                },
                _ => None,
            }
        } else {
            None
        };
        let cached = cached.or_else(|| {
            let term = direct?;
            let candidates = ascii_batch_candidates(chunk, term);
            #[cfg(feature = "profiling")]
            if let Some(words) = candidates {
                // The bitmap leaves unused and unfiltered bits set.
                slab.scan_counters.prefilter_rejected += words
                    .iter()
                    .map(|bits| bits.count_zeros() as usize)
                    .sum::<usize>();
            }
            candidates
        });
        for (i, item) in chunk.items().iter().enumerate() {
            if i % 64 == 0 && cancelled() {
                return;
            }
            if i64::from(item.index()) < self.options.start_index as i64 {
                continue;
            }
            if cached.as_ref().is_some_and(|b| !bitmap_test(b, i)) {
                continue;
            }
            if self.options.denylist.contains(&item.index()) {
                bitmap_write(&mut bitmap, i, true);
                continue;
            }
            let (bounds, score) = if let Some(t) = direct {
                let Some((found, _)) = self.algo(t.typ)(
                    &self.options.scheme,
                    t.case_sensitive,
                    t.normalize,
                    self.options.forward,
                    &item.text,
                    &t.text,
                    self.options.with_pos,
                    slab,
                ) else {
                    continue;
                };
                (Bounds::direct(found.start, found.end), found.score)
            } else {
                let mut bounds = Bounds::default();
                let Some(score) = self.visit_matches(
                    item,
                    tokens
                        .as_ref()
                        .map(|ts| ts[i].get_or_init(|| self.transform_input(item)).as_slice()),
                    self.options.with_pos,
                    slab,
                    |off, _| bounds.add(off),
                ) else {
                    continue;
                };
                (bounds, score)
            };
            bitmap_write(&mut bitmap, i, true);
            out.push(RankedItem {
                chunk: chunk_index,
                item: i as u32,
                points: bounds.points(item, score, &self.options.criteria),
            });
        }
        #[cfg(feature = "profiling")]
        {
            slab.scan_counters.candidates_scored += out.len() - start;
        }
        if self.cacheable && !cancelled() {
            self.cache.add(chunk, key, bitmap, out.len() - start);
        }
    }
}
