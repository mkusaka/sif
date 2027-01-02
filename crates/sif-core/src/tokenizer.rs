#[cfg(test)]
mod tests;

use std::sync::Arc;

use regex::bytes::Regex;
use sif_util::chars::{Chars, runes_to_chars, to_chars};

use crate::kernels::{FieldOffsets, FieldOutput, split_awk, split_offsets};

/// One-based, inclusive field bounds; zero denotes an open bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Range {
    pub begin: i64,
    pub end: i64,
}

impl Range {
    pub fn new(mut begin: i64, mut end: i64) -> Self {
        if begin == 1 && end != 1 {
            begin = 0;
        }
        if end == -1 {
            end = 0;
        }
        Self { begin, end }
    }

    pub fn is_full(self) -> bool {
        self.begin == 0 && self.end == 0
    }
}

pub fn ranges_to_string(ranges: &[Range]) -> String {
    ranges
        .iter()
        .map(|r| {
            let bound = |n: i64| if n == 0 { String::new() } else { n.to_string() };
            if r.begin == -1 || (r.begin == r.end && r.begin != 0) {
                r.begin.to_string()
            } else {
                format!("{}..{}", bound(r.begin), bound(r.end))
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse_range(expression: &str) -> Option<Range> {
    let number = |s: &str| s.parse::<i64>().ok().filter(|&i| i != 0);
    if let Some((begin, end)) = expression.split_once("..") {
        let begin = if begin.is_empty() { 0 } else { number(begin)? };
        let end = if end.is_empty() { 0 } else { number(end)? };
        if begin < 0 && end > 0 {
            return None;
        }
        Some(Range::new(begin, end))
    } else {
        let n = number(expression)?;
        Some(Range::new(n, n))
    }
}

#[derive(Clone, Debug, Default)]
pub enum Delimiter {
    #[default]
    Awk,
    Literal(Vec<u8>),
    Regex(Regex),
}

impl Delimiter {
    pub fn is_awk(&self) -> bool {
        matches!(self, Self::Awk)
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub text: Arc<Chars>,
    pub prefix_length: i32,
}

fn regex_matches<'a>(re: &'a Regex, raw: &'a [u8]) -> impl Iterator<Item = (usize, usize)> + 'a {
    // Go's regexp engine sees each invalid byte as U+FFFD. Match against
    // that rune view, but split the original byte slices at the matched bounds.
    let mut decoded = Vec::new();
    let mut origins = Vec::new();
    if std::str::from_utf8(raw).is_err() {
        let mut offset = 0;
        for chunk in raw.utf8_chunks() {
            let valid = chunk.valid().as_bytes();
            decoded.extend_from_slice(valid);
            origins.extend(offset..offset + valid.len());
            offset += valid.len();
            for _ in chunk.invalid() {
                decoded.extend_from_slice("\u{fffd}".as_bytes());
                origins.extend([offset; 3]);
                offset += 1;
            }
        }
        origins.push(raw.len());
    }
    // Go advances by a decoded rune after a zero-width match, including
    // when the match is adjacent to a previous, non-empty match.
    let mut at = 0;
    let mut previous_end = None;
    std::iter::from_fn(move || {
        let text = if origins.is_empty() { raw } else { &decoded };
        while at <= text.len() {
            let m = re.find_at(text, at)?;
            if m.is_empty() {
                let valid = text[m.end()..text.len().min(m.end() + 4)]
                    .utf8_chunks()
                    .next()
                    .and_then(|c| c.valid().chars().next());
                at = m.end() + valid.map_or(1, char::len_utf8);
                if previous_end == Some(m.end()) {
                    continue;
                }
            } else {
                at = m.end();
            }
            previous_end = Some(m.end());
            return Some(if origins.is_empty() {
                (m.start(), m.end())
            } else {
                (origins[m.start()], origins[m.end()])
            });
        }
        None
    })
}

pub fn tokenize(text: &[u8], delimiter: &Delimiter) -> Vec<Token> {
    tokenize_impl(text, delimiter, false)
}

/// Match Go's transformation-facing rune strings without changing the raw
/// tokenizer API. Decode before joining fields so two invalid fragments
/// cannot combine into a valid rune when a field is omitted or reordered.
pub(crate) fn tokenize_decoded_fields(text: &[u8], delimiter: &Delimiter) -> Vec<Token> {
    tokenize_impl(text, delimiter, std::str::from_utf8(text).is_err())
}

struct TokenOutput {
    tokens: Vec<Token>,
    decode_fields: bool,
}

impl FieldOutput for TokenOutput {
    #[inline]
    fn push_field(&mut self, part: &[u8], _begin: usize, _end: usize, prefix_length: i32) -> usize {
        let text = to_chars(part);
        let text = if self.decode_fields && std::str::from_utf8(part).is_err() {
            runes_to_chars(text.to_runes().into_owned())
        } else {
            text
        };
        let len = text.len();
        self.tokens.push(Token {
            prefix_length,
            text: Arc::new(text),
        });
        len
    }
}

struct MatchEnds<I>(I);

impl<I: Iterator<Item = usize>> FieldOffsets for MatchEnds<I> {
    #[inline]
    fn next_end(&mut self) -> Option<usize> {
        self.0.next()
    }
}

fn tokenize_impl(text: &[u8], delimiter: &Delimiter, decode_fields: bool) -> Vec<Token> {
    let mut output = TokenOutput {
        tokens: Vec::new(),
        decode_fields,
    };
    match delimiter {
        Delimiter::Awk => split_awk(&mut output, text),
        Delimiter::Literal(sep) if sep.is_empty() => {
            let mut prefix = 0i32;
            let mut push = |part: &[u8]| {
                let len = output.push_field(part, 0, part.len(), prefix);
                prefix = prefix.wrapping_add(len as i32);
            };
            for chunk in text.utf8_chunks() {
                for c in chunk.valid().chars() {
                    let mut buf = [0; 4];
                    push(c.encode_utf8(&mut buf).as_bytes());
                }
                for byte in chunk.invalid() {
                    push(std::slice::from_ref(byte));
                }
            }
        }
        Delimiter::Literal(sep) => {
            let ends = memchr::memmem::find_iter(text, sep).map(|i| i + sep.len());
            split_offsets(&mut output, &mut MatchEnds(ends), text, true);
        }
        Delimiter::Regex(regex) => {
            let ends = regex_matches(regex, text).map(|(_, end)| end);
            split_offsets(&mut output, &mut MatchEnds(ends), text, false);
        }
    }
    output.tokens
}

pub fn get_last_delimiter<'a>(text: &'a [u8], delimiter: &Delimiter) -> &'a [u8] {
    match delimiter {
        Delimiter::Literal(sep) if text.ends_with(sep) => &text[text.len() - sep.len()..],
        Delimiter::Regex(re) => regex_matches(re, text)
            .last()
            .filter(|&(_, end)| end == text.len())
            .map_or(&[], |(start, _)| &text[start..]),
        _ => &[],
    }
}

pub fn strip_last_delimiter<'a>(text: &'a [u8], delimiter: &Delimiter) -> &'a [u8] {
    if delimiter.is_awk() {
        // Whitespace never contains an invalid byte.
        let mut start = 0;
        let mut end = 0;
        for chunk in text.utf8_chunks() {
            let valid = chunk.valid();
            let trimmed = valid.trim_end_matches(char::is_whitespace);
            if !trimmed.is_empty() {
                end = start + trimmed.len();
            }
            start += valid.len() + chunk.invalid().len();
            if !chunk.invalid().is_empty() {
                end = start;
            }
        }
        &text[..end]
    } else {
        &text[..text.len() - get_last_delimiter(text, delimiter).len()]
    }
}

pub fn join_tokens(tokens: &[Token]) -> Vec<u8> {
    let mut out = Vec::new();
    for token in tokens {
        out.extend_from_slice(&token.text.to_bytes());
    }
    out
}

/// Append the text of `join_tokens(&transform(tokens, ranges))` without
/// building the intermediate fields.
pub fn append_fields(out: &mut Vec<u8>, tokens: &[Token], ranges: &[Range]) {
    let n = tokens.len() as i64;
    for range in ranges {
        let (begin, end, _) = crate::kernels::field_bounds(range.begin, range.end, n);
        if begin < end {
            for token in &tokens[begin as usize..end as usize] {
                out.extend_from_slice(&token.text.to_bytes());
            }
        }
    }
}

pub fn transform(tokens: &[Token], with_nth: &[Range]) -> Vec<Token> {
    let n = tokens.len() as i64;
    with_nth
        .iter()
        .map(|r| {
            let (begin, end, prefix_index) = crate::kernels::field_bounds(r.begin, r.end, n);
            let parts = if begin < end {
                &tokens[begin as usize..end as usize]
            } else {
                &[]
            };
            let text = match parts {
                [part] if !r.is_full() => Arc::clone(&part.text),
                _ => Arc::new(to_chars(join_tokens(parts))),
            };
            Token {
                text,
                prefix_length: tokens
                    .get(prefix_index as usize)
                    .map_or(0, |t| t.prefix_length),
            }
        })
        .collect()
}
