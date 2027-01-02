#[cfg(test)]
mod tests;

use regex::bytes::Regex;
use sif_util::chars::{ByteSlice, Chars, runes_to_chars, to_chars};

use crate::kernels::{
    FieldBytes, FieldOffsets, FieldOutput, FieldRange, append_tokens, append_transformed,
    field_parts, format_range_list, normalize_range, parse_range_bytes, rune_field_spans,
    split_awk, split_offsets,
};

pub use crate::kernels::Range;

impl Range {
    pub fn new(begin: i64, end: i64) -> Self {
        normalize_range(begin, end)
    }

    pub fn is_full(self) -> bool {
        self.begin == 0 && self.end == 0
    }
}

pub fn ranges_to_string(ranges: &[Range]) -> String {
    format_range_list(ranges)
}

pub fn parse_range(expression: &str) -> Option<Range> {
    parse_range_bytes(expression.as_bytes())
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
    pub text: Chars,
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
    tokenize_impl(text, delimiter, false, |_| None)
}

/// Tokenize decoded text. Fields of a record in a shared batch are views of it.
pub(crate) fn tokenize_chars(text: &Chars, delimiter: &Delimiter) -> Vec<Token> {
    let encoded;
    let bytes = if let Some(bytes) = text.bytes() {
        bytes
    } else {
        encoded = text.to_str();
        encoded.as_bytes()
    };
    tokenize_impl(bytes, delimiter, false, |range| text.shared_part(range))
}

/// Select contiguous rune spans before copying them to the matcher's storage.
/// A multi-rune literal still uses linear-time memmem on the encoded record,
/// but its field boundaries map back to the existing decoded text.
pub(crate) fn select_rune_fields(
    runes: &[char],
    delimiter: &Delimiter,
    ranges: &[Range],
) -> Option<Vec<Token>> {
    let (fields, separator) = match delimiter {
        Delimiter::Awk => (rune_field_spans::<true>(runes, ' '), ""),
        Delimiter::Literal(bytes) => {
            let separator = std::str::from_utf8(bytes).ok()?;
            let mut chars = separator.chars();
            let fields = match (chars.next(), chars.next()) {
                (None, _) => (0..runes.len()).map(|i| (i, i + 1)).collect(),
                (Some(sep), None) => rune_field_spans::<false>(runes, sep),
                _ => {
                    let encoded: String = runes.iter().collect();
                    let ends = memchr::memmem::find_iter(encoded.as_bytes(), bytes)
                        .map(|i| i + bytes.len());
                    let mut output = RuneOffsets {
                        input: &encoded,
                        fields: Vec::new(),
                        at: 0,
                    };
                    split_offsets(&mut output, &mut MatchEnds(ends), encoded.as_bytes(), true);
                    output.fields
                }
            };
            (fields, separator)
        }
        Delimiter::Regex(_) => return None,
    };
    Some(
        ranges
            .iter()
            .enumerate()
            .map(|(i, range)| {
                let (parts, prefix_index) = field_parts(&fields, range.begin, range.end);
                let mut text = match (parts.first(), parts.last()) {
                    (Some(&(start, _)), Some(&(_, end))) => &runes[start..end],
                    _ => &[],
                };
                if i + 1 == ranges.len() && !separator.is_empty() {
                    let mut suffix = text.iter().rev().copied();
                    if separator.chars().rev().all(|c| suffix.next() == Some(c)) {
                        text = &text[..suffix.len()];
                    }
                }
                Token {
                    text: Chars::from_rune_slice(text),
                    prefix_length: fields.get(prefix_index as usize).map_or(0, |f| f.0 as i32),
                }
            })
            .collect(),
    )
}

struct RuneOffsets<'a> {
    input: &'a str,
    fields: Vec<(usize, usize)>,
    at: usize,
}

impl FieldOutput for RuneOffsets<'_> {
    #[inline]
    fn push_field(&mut self, _: &[u8], begin: usize, end: usize, _: i32) -> usize {
        // A nonempty, valid UTF-8 needle matches only on scalar boundaries.
        let len = self.input[begin..end].chars().count();
        self.fields.push((self.at, self.at + len));
        self.at += len;
        len
    }
}

/// Match Go's transformation-facing rune strings without changing the raw
/// tokenizer API. Decode before joining fields so two invalid fragments
/// cannot combine into a valid rune when a field is omitted or reordered.
pub(crate) fn tokenize_decoded_fields(text: &[u8], delimiter: &Delimiter) -> Vec<Token> {
    tokenize_impl(text, delimiter, std::str::from_utf8(text).is_err(), |_| {
        None
    })
}

/// The same for a retained record, whose fields can share its storage.
pub(crate) fn tokenize_record(record: &ByteSlice, delimiter: &Delimiter) -> Vec<Token> {
    match record.viewer() {
        Some(view) => tokenize_impl(record, delimiter, false, view),
        None => tokenize_decoded_fields(record, delimiter),
    }
}

struct TokenOutput<V> {
    tokens: Vec<Token>,
    decode_fields: bool,
    /// A view of the given range of the input, if its storage can be shared.
    view: V,
}

impl<V: Fn(std::ops::Range<usize>) -> Option<Chars>> FieldOutput for TokenOutput<V> {
    #[inline]
    fn push_field(&mut self, part: &[u8], begin: usize, end: usize, prefix_length: i32) -> usize {
        let text = (self.view)(begin..end).unwrap_or_else(|| {
            let text = to_chars(part);
            if self.decode_fields && std::str::from_utf8(part).is_err() {
                runes_to_chars(text.to_runes().into_owned())
            } else {
                text
            }
        });
        let len = text.len();
        self.tokens.push(Token {
            prefix_length,
            text,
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

fn tokenize_impl(
    text: &[u8],
    delimiter: &Delimiter,
    decode_fields: bool,
    view: impl Fn(std::ops::Range<usize>) -> Option<Chars>,
) -> Vec<Token> {
    let mut output = TokenOutput {
        tokens: Vec::new(),
        decode_fields,
        view,
    };
    match delimiter {
        Delimiter::Awk => split_awk(&mut output, text),
        Delimiter::Literal(sep) if sep.is_empty() => {
            let mut prefix = 0i32;
            let mut start = 0;
            let mut push = |part: &[u8]| {
                let end = start + part.len();
                let len = output.push_field(part, start, end, prefix);
                prefix = prefix.wrapping_add(len as i32);
                start = end;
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
    append_tokens(&mut out, tokens);
    out
}

impl FieldBytes for Token {
    #[inline]
    fn append_bytes(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.text.to_bytes());
    }
}

impl FieldRange for Range {
    #[inline]
    fn bounds(&self) -> (i64, i64) {
        (self.begin, self.end)
    }
}

/// Append the text of `join_tokens(&transform(tokens, ranges))` without
/// building the intermediate fields.
pub fn append_fields(out: &mut Vec<u8>, tokens: &[Token], ranges: &[Range]) {
    append_transformed(out, tokens, ranges);
}

pub fn transform(tokens: &[Token], with_nth: &[Range]) -> Vec<Token> {
    with_nth
        .iter()
        .map(|r| {
            let (parts, prefix_index) = field_parts(tokens, r.begin, r.end);
            let text = match parts {
                [part] if !r.is_full() => part.text.clone(),
                _ => Chars::shared_join(parts.iter().map(|part| &part.text))
                    .unwrap_or_else(|| to_chars(join_tokens(parts))),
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
