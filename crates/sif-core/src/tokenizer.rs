#[cfg(test)]
mod tests;

use std::sync::Arc;

use regex::bytes::Regex;
use sif_util::chars::{Chars, runes_to_chars, to_chars};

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

fn tokenize_impl(text: &[u8], delimiter: &Delimiter, decode_fields: bool) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut prefix_length = 0;
    let mut push = |part: &[u8], prefix: &mut i32| {
        let text = to_chars(part);
        let text = if decode_fields && std::str::from_utf8(part).is_err() {
            runes_to_chars(text.to_runes().into_owned())
        } else {
            text
        };
        let text = Arc::new(text);
        let prefix_length = *prefix;
        *prefix = prefix.wrapping_add(text.len() as i32);
        tokens.push(Token {
            prefix_length,
            text,
        });
    };
    match delimiter {
        Delimiter::Awk => {
            let white = |b| matches!(b, b' ' | b'\t' | b'\n');
            let mut start = text.iter().take_while(|&&b| white(b)).count();
            prefix_length = start as i32;
            let mut was_white = false;
            for (i, &b) in text.iter().enumerate().skip(start) {
                let is_white = white(b);
                if was_white && !is_white {
                    push(&text[start..i], &mut prefix_length);
                    start = i;
                }
                was_white = is_white;
            }
            if start < text.len() {
                push(&text[start..], &mut prefix_length);
            }
        }
        Delimiter::Literal(sep) if sep.is_empty() => {
            for chunk in text.utf8_chunks() {
                for c in chunk.valid().chars() {
                    let mut buf = [0; 4];
                    push(c.encode_utf8(&mut buf).as_bytes(), &mut prefix_length);
                }
                for byte in chunk.invalid() {
                    push(std::slice::from_ref(byte), &mut prefix_length);
                }
            }
        }
        Delimiter::Literal(sep) => {
            let mut start = 0;
            for i in memchr::memmem::find_iter(text, sep) {
                let end = i + sep.len();
                push(&text[start..end], &mut prefix_length);
                start = end;
            }
            push(&text[start..], &mut prefix_length);
        }
        Delimiter::Regex(regex) => {
            let mut start = 0;
            for (_, end) in regex_matches(regex, text) {
                push(&text[start..end], &mut prefix_length);
                start = end;
            }
            if start < text.len() {
                push(&text[start..], &mut prefix_length);
            }
        }
    }
    tokens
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

pub fn transform(tokens: &[Token], with_nth: &[Range]) -> Vec<Token> {
    let n = tokens.len() as i64;
    // All calls to ordinal are for explicit (nonzero) ordinals.
    let ordinal = |i| if i < 0 { i + n + 1 } else { i };
    with_nth
        .iter()
        .map(|r| {
            let (start, end, prefix_index) = if r.is_full() {
                (1, n, 0)
            } else if r.begin == r.end {
                let i = ordinal(r.begin);
                (i, i, if (1..=n).contains(&i) { i - 1 } else { 0 })
            } else {
                let start = if r.begin == 0 { 1 } else { ordinal(r.begin) };
                let end = if r.end == 0 { n } else { ordinal(r.end) };
                (start, end, start.saturating_sub(1).max(0))
            };
            let begin = start.max(1) - 1;
            let end = end.min(n);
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
