//! Compact, owned input text indexed by Unicode scalar value.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::fmt;
use std::ops::Range;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

use crate::kernels::{
    FOLD, KNOWN, RuneView, bitmap_contains, cache_trim, copy_byte_runes, copy_char_runes,
    decode_runes, decoded_byte_prefix, discard_trim, leading_bytes, leading_runes, num_byte_lines,
    num_rune_lines, prefix_slice, prepend_bytes, prepend_runes, raw_span_end, runes_are_ascii,
    shared_trim_end, split_lines, suffix_bytes, suffix_runes, trailing_bytes, trailing_runes,
    trim_right_end, trimmed_bytes, trimmed_runes, view_get, view_len, widen_runes, width_prefix,
    wrap_lines,
};

#[derive(Clone, Debug)]
enum Text {
    Bytes(Box<[u8]>),
    SharedAscii(ByteSpan),
    Runes(Box<[char]>),
    Invalid(Box<InvalidText>),
}

#[derive(Clone, Debug)]
struct InvalidText {
    bytes: Box<[u8]>,
    runes: Box<[char]>,
}

/// Builds owned records from a borrowed batch, sharing a copy of the backing
/// bytes between its ASCII records. Non-ASCII records still decode separately.
pub struct TextArena<'a> {
    input: &'a [u8],
    ascii: bool,
    backing: OnceCell<Arc<Vec<u8>>>,
}

impl<'a> TextArena<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            ascii: input.is_ascii(),
            backing: OnceCell::new(),
        }
    }

    /// Panics if the range is outside this arena.
    pub fn view(&self, range: Range<usize>) -> Chars {
        let bytes = &self.input[range.clone()];
        if !self.ascii && !bytes.is_ascii() {
            return from_non_ascii(bytes);
        }
        let Ok(end) = u32::try_from(range.end) else {
            return to_chars(bytes);
        };
        Chars::new(
            Text::SharedAscii(ByteSpan {
                arena: self.backing(),
                start: range.start as u32,
                end,
            }),
            false,
        )
    }

    /// Retain a record byte for byte, regardless of UTF-8 validity.
    pub fn raw(&self, range: Range<usize>) -> ByteSlice {
        let bytes = &self.input[range.clone()];
        if let Some(end) = raw_span_end(range.end) {
            return ByteSlice(ByteSpan {
                arena: self.backing(),
                start: range.start as u32,
                end,
            });
        }
        ByteSlice::from(bytes)
    }

    fn backing(&self) -> Arc<Vec<u8>> {
        Arc::clone(self.backing.get_or_init(|| Arc::new(self.input.to_vec())))
    }
}

/// An immutable record or a span within a shared input block.
#[derive(Clone)]
pub struct ByteSlice(ByteSpan);

impl From<&[u8]> for ByteSlice {
    fn from(bytes: &[u8]) -> Self {
        Self(ByteSpan {
            arena: Arc::new(bytes.to_vec()),
            start: 0,
            end: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        })
    }
}

impl ByteSlice {
    /// Copy only this record rather than retaining unrelated input bytes.
    pub fn detached(&self) -> Self {
        if self.len() == self.0.arena.len() {
            self.clone()
        } else {
            Self::from(&**self)
        }
    }

    /// Text that shares this record's storage. The bytes must be ASCII.
    fn view(&self, range: Range<usize>) -> Option<Chars> {
        debug_assert!(self[range.clone()].is_ascii());
        self.0.view(range)
    }

    /// Returns a function that views parts of this record, if it is ASCII.
    pub fn viewer(&self) -> Option<impl Fn(Range<usize>) -> Option<Chars> + '_> {
        self.is_ascii().then_some(|range| self.view(range))
    }
}

impl std::ops::Deref for ByteSlice {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // A sentinel allows standalone records longer than a u32 offset.
        if self.0.end == u32::MAX {
            &self.0.arena
        } else {
            self.0.bytes()
        }
    }
}

impl fmt::Debug for ByteSlice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ByteSlice").field(&&**self).finish()
    }
}

#[derive(Clone)]
struct ByteSpan {
    // A thin Arc and two u32 offsets fit in the payload of Text::Bytes.
    arena: Arc<Vec<u8>>,
    start: u32,
    end: u32,
}

impl ByteSpan {
    #[inline]
    fn bytes(&self) -> &[u8] {
        &self.arena[self.start as usize..self.end as usize]
    }

    /// The caller guarantees that the range is ASCII and within this span.
    #[inline]
    fn view(&self, range: Range<usize>) -> Option<Chars> {
        let end = raw_span_end(self.start as usize + range.end)?;
        let text = Text::SharedAscii(ByteSpan {
            arena: Arc::clone(&self.arena),
            start: self.start + range.start as u32,
            end,
        });
        Some(Chars::new(text, false))
    }
}

impl fmt::Debug for ByteSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ByteSpan").field(&self.bytes()).finish()
    }
}

/// Text is immutable through shared references; only the trim cache can change.
#[derive(Debug)]
pub struct Chars {
    text: Text,
    metadata: AtomicU32,
    pub index: i32,
}

impl Default for Chars {
    fn default() -> Self {
        to_chars([])
    }
}

impl Clone for Chars {
    fn clone(&self) -> Self {
        Self {
            text: self.text.clone(),
            metadata: AtomicU32::new(self.metadata.load(Relaxed)),
            index: self.index,
        }
    }
}

const FOLD_LO: u32 = 0x00c0;
const FOLD_HI: u32 = 0xff61;
const FOLD_BYTES: usize = ((FOLD_HI - FOLD_LO) / 8 + 1) as usize;
// A tightly grouped superset of the runes that lowercase or normalize to ASCII.
static FOLDABLE: [u8; FOLD_BYTES] = {
    let ranges = [
        (0x00c0, 0x01b6),
        (0x01cd, 0x02ae),
        (0x0363, 0x036f),
        (0x1d00, 0x1d22),
        (0x1d62, 0x1d65),
        (0x1e00, 0x1ef9),
        (0x2071, 0x2071),
        (0x2095, 0x209c),
        (0x212a, 0x212b),
        (0x2183, 0x2184),
        (0x2c62, 0x2c7f),
        (0xa78d, 0xa78d),
        (0xa7aa, 0xa7b2),
        (0xa7c5, 0xa7c5),
        (0xff01, 0xff61),
    ];
    let mut bits = [0; FOLD_BYTES];
    let mut j = 0;
    while j < ranges.len() {
        let (mut c, end) = ranges[j];
        while c <= end {
            let i = (c - FOLD_LO) as usize;
            bits[i >> 3] |= 1 << (i & 7);
            c += 1;
        }
        j += 1;
    }
    bits
};

// The decoder bypasses the bitmap in this interval. Check the actual table,
// not a second copy of its ranges.
const _: () = {
    assert!(FOLD_LO % 8 == 0);
    let mut i = ((0x3000 - FOLD_LO) / 8) as usize;
    while i < ((0xa000 - FOLD_LO) / 8) as usize {
        assert!(FOLDABLE[i] == 0);
        i += 1;
    }
};

pub fn may_fold_to_ascii(r: char) -> bool {
    bitmap_contains(&FOLDABLE, FOLD_LO, r as u32)
}

pub fn to_chars(bytes: impl AsRef<[u8]>) -> Chars {
    let bytes = bytes.as_ref();
    if bytes.is_ascii() {
        return Chars::new(Text::Bytes(bytes.into()), false);
    }
    from_non_ascii(bytes)
}

fn from_non_ascii(bytes: &[u8]) -> Chars {
    let (runes, fold, invalid) = decode_runes(bytes, &FOLDABLE, FOLD_LO);
    let runes = runes.into_boxed_slice();
    let text = if invalid {
        Text::Invalid(Box::new(InvalidText {
            bytes: bytes.into(),
            runes,
        }))
    } else {
        Text::Runes(runes)
    };
    Chars::new(text, fold)
}

/// Adopt the input without converting to byte mode, even for ASCII or empty text.
pub fn runes_to_chars(runes: impl Into<Box<[char]>>) -> Chars {
    let runes = runes.into();
    let fold = runes.iter().copied().any(may_fold_to_ascii);
    Chars::new(Text::Runes(runes), fold)
}

impl Chars {
    /// Copy decoded text, retaining byte storage for all-ASCII fields.
    pub fn from_rune_slice(runes: &[char]) -> Self {
        if runes_are_ascii(runes) {
            return Self::new(Text::Bytes(runes.iter().map(|&c| c as u8).collect()), false);
        }
        runes_to_chars(runes)
    }

    fn new(text: Text, fold: bool) -> Self {
        Self {
            text,
            metadata: AtomicU32::new(if fold { FOLD } else { 0 }),
            index: 0,
        }
    }

    // Unused by sif: fzf replaces the text of items in place on change-with-nth, while sif builds new
    // chunks, as shared ones are immutable. Kept for its Go test.
    pub fn set_text(&mut self, text: Self) {
        self.text = text.text;
        self.metadata = text.metadata;
    }

    /// Make an independent owned copy without using the cached trim length.
    pub fn uncached_copy(&self) -> Self {
        Self {
            text: self.text.clone(),
            metadata: AtomicU32::new(discard_trim(self.metadata.load(Relaxed))),
            index: self.index,
        }
    }

    /// Copy text without retaining unrelated bytes in its input block.
    pub fn detached_copy(&self) -> Self {
        if let Text::SharedAscii(bytes) = &self.text {
            let mut result = Self::new(Text::Bytes(bytes.bytes().into()), false);
            result.index = self.index;
            result
        } else {
            self.uncached_copy()
        }
    }

    pub fn is_bytes(&self) -> bool {
        matches!(self.text, Text::Bytes(_) | Text::SharedAscii(_))
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match &self.text {
            Text::Bytes(bytes) => Some(bytes),
            Text::SharedAscii(slice) => Some(slice.bytes()),
            _ => None,
        }
    }

    /// The shared ASCII buffer and record offsets, if this text is a view of a batch.
    pub fn ascii_span(&self) -> Option<(&[u8], Range<u32>)> {
        if let Text::SharedAscii(span) = &self.text {
            Some((&span.arena, span.start..span.end))
        } else {
            None
        }
    }

    /// A part of this text that shares its storage, if this is a view of a batch.
    pub fn shared_part(&self, range: Range<usize>) -> Option<Self> {
        let Text::SharedAscii(span) = &self.text else {
            return None;
        };
        assert!(range.start <= range.end && range.end <= span.bytes().len());
        span.view(range)
    }

    /// One view of consecutive texts, if they are adjacent in the same batch.
    pub fn shared_join<'a>(parts: impl IntoIterator<Item = &'a Self>) -> Option<Self> {
        let mut joined: Option<ByteSpan> = None;
        for part in parts {
            let Text::SharedAscii(span) = &part.text else {
                return None;
            };
            match &mut joined {
                None => joined = Some(span.clone()),
                Some(all) if Arc::ptr_eq(&all.arena, &span.arena) && all.end == span.start => {
                    all.end = span.end;
                }
                Some(_) => return None,
            }
        }
        joined.map(|span| Self::new(Text::SharedAscii(span), false))
    }

    /// Borrow the underlying runes without copying. Mutation would invalidate the
    /// fold flag, so callers that need writable runes must make a copy.
    ///
    /// ```compile_fail
    /// let text = sif_util::chars::to_chars("한글");
    /// text.runes().unwrap()[0] = 'é';
    /// ```
    pub fn runes(&self) -> Option<&[char]> {
        match &self.text {
            Text::Bytes(_) | Text::SharedAscii(_) => None,
            Text::Runes(runes) => Some(runes),
            Text::Invalid(invalid) => Some(&invalid.runes),
        }
    }

    pub fn may_fold_to_ascii(&self) -> bool {
        self.metadata.load(Relaxed) & FOLD != 0
    }

    #[inline]
    fn view(&self) -> RuneView<'_> {
        match &self.text {
            Text::Bytes(bytes) => RuneView::Bytes(bytes),
            Text::SharedAscii(slice) => RuneView::Bytes(slice.bytes()),
            Text::Runes(runes) => RuneView::Scalars(runes),
            Text::Invalid(invalid) => RuneView::Scalars(&invalid.runes),
        }
    }

    #[inline]
    pub fn get(&self, i: usize) -> char {
        view_get(self.view(), i)
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.text {
            Text::Bytes(bytes) => view_len(RuneView::Bytes(bytes)),
            Text::SharedAscii(slice) => (slice.end - slice.start) as usize,
            Text::Runes(runes) => view_len(RuneView::Scalars(runes)),
            Text::Invalid(invalid) => view_len(RuneView::Scalars(&invalid.runes)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn num_lines(&self, at_most: usize) -> (usize, bool) {
        if let Some(bytes) = self.bytes() {
            num_byte_lines(bytes, at_most)
        } else {
            num_rune_lines(self.runes().unwrap(), at_most)
        }
    }

    pub fn trim_length(&self) -> u16 {
        let cached = self.metadata.load(Relaxed);
        if cached & KNOWN != 0 {
            return cached as u16;
        }
        let trim = if let Some(bytes) = self.bytes() {
            trimmed_bytes(bytes)
        } else {
            trimmed_runes(self.runes().unwrap())
        };
        // Readers can race to compute the same value from the immutable text.
        self.metadata.store(cache_trim(cached, trim), Relaxed);
        trim
    }

    pub fn leading_whitespaces(&self) -> usize {
        if let Some(bytes) = self.bytes() {
            leading_bytes(bytes)
        } else {
            leading_runes(self.runes().unwrap())
        }
    }

    pub fn trailing_whitespaces(&self) -> usize {
        if let Some(bytes) = self.bytes() {
            trailing_bytes(bytes)
        } else {
            trailing_runes(self.runes().unwrap())
        }
    }

    pub fn trim_trailing_whitespaces(&mut self, max_index: usize) {
        self.slice_right(trim_right_end(
            self.len(),
            self.trailing_whitespaces(),
            max_index,
        ));
    }

    // Unused by sif, and without a caller in fzf as well. Kept as part of the ported type.
    pub fn trim_suffix(&mut self, suffix: &[char]) {
        let start = if let Some(bytes) = self.bytes() {
            suffix_bytes(bytes, suffix)
        } else {
            suffix_runes(self.runes().unwrap(), suffix)
        };
        if let Some(start) = start {
            self.slice_right(start);
        }
    }

    pub fn slice_right(&mut self, end: usize) {
        if end == self.len() {
            return;
        }
        match &mut self.text {
            Text::Bytes(bytes) => *bytes = prefix_slice(bytes, end).into(),
            Text::SharedAscii(slice) => {
                slice.end = shared_trim_end(slice.start, slice.end, end);
            }
            Text::Runes(runes) => *runes = prefix_slice(runes, end).into(),
            Text::Invalid(invalid) => {
                invalid.runes = prefix_slice(&invalid.runes, end).into();
                invalid.bytes = decoded_byte_prefix(&invalid.bytes, end).into();
            }
        }
        let metadata = self.metadata.get_mut();
        *metadata = discard_trim(*metadata);
    }

    /// Keep the decoded scalars but stop retaining the original malformed bytes.
    pub fn discard_invalid_bytes(&mut self) {
        if let Text::Invalid(invalid) = &mut self.text {
            self.text = Text::Runes(std::mem::take(&mut invalid.runes));
        }
    }

    /// Borrow ASCII, otherwise encode the displayed runes as UTF-8.
    pub fn to_str(&self) -> Cow<'_, str> {
        match &self.text {
            Text::Bytes(bytes) => Cow::Borrowed(str::from_utf8(bytes).expect("ASCII storage")),
            Text::SharedAscii(slice) => {
                Cow::Borrowed(str::from_utf8(slice.bytes()).expect("ASCII storage"))
            }
            Text::Runes(runes) => Cow::Owned(runes.iter().collect()),
            Text::Invalid(invalid) => Cow::Owned(invalid.runes.iter().collect()),
        }
    }

    /// Return the original bytes even when decoding introduced replacement runes.
    pub fn to_bytes(&self) -> Cow<'_, [u8]> {
        match &self.text {
            Text::Bytes(bytes) => Cow::Borrowed(bytes),
            Text::SharedAscii(slice) => Cow::Borrowed(slice.bytes()),
            Text::Runes(runes) => Cow::Owned(runes.iter().collect::<String>().into_bytes()),
            Text::Invalid(invalid) => Cow::Borrowed(&invalid.bytes),
        }
    }

    pub fn to_runes(&self) -> Cow<'_, [char]> {
        match self.view() {
            RuneView::Bytes(bytes) => Cow::Owned(widen_runes(bytes)),
            RuneView::Scalars(runes) => Cow::Borrowed(runes),
        }
    }

    pub fn copy_runes(&self, dest: &mut [char], from: usize) {
        if let Some(bytes) = self.bytes() {
            copy_byte_runes(bytes, dest, from);
        } else if let Some(runes) = self.runes() {
            copy_char_runes(runes, dest, from);
        }
    }

    pub fn prepend(&mut self, prefix: &str) {
        if prefix.is_empty() {
            return;
        }
        if let Some(bytes) = self.bytes() {
            self.text = if prefix.is_ascii() {
                Text::Bytes(prepend_bytes(prefix.as_bytes(), bytes).into_boxed_slice())
            } else {
                Text::Runes(prepend_runes(prefix, RuneView::Bytes(bytes)).into_boxed_slice())
            };
        } else {
            match &mut self.text {
                Text::Runes(runes) => {
                    *runes = prepend_runes(prefix, RuneView::Scalars(runes)).into_boxed_slice();
                }
                Text::Invalid(invalid) => {
                    invalid.bytes =
                        prepend_bytes(prefix.as_bytes(), &invalid.bytes).into_boxed_slice();
                    invalid.runes =
                        prepend_runes(prefix, RuneView::Scalars(&invalid.runes)).into_boxed_slice();
                }
                Text::Bytes(_) | Text::SharedAscii(_) => unreachable!("handled byte storage"),
            }
        }
        *self.metadata.get_mut() =
            if self.may_fold_to_ascii() || prefix.chars().any(may_fold_to_ascii) {
                FOLD
            } else {
                0
            };
    }

    pub fn lines(
        &self,
        multi_line: bool,
        max_lines: usize,
        wrap_cols: i32,
        wrap_sign_width: i32,
        tabstop: i32,
        wrap_word: bool,
    ) -> (Vec<Vec<char>>, bool) {
        if !multi_line && wrap_cols == 0 {
            return (vec![self.to_runes().into_owned()], false);
        }
        let text = self.to_runes();
        let (lines, overflow) = if multi_line {
            split_lines(&text, max_lines)
        } else {
            (vec![&text[..]], false)
        };
        if wrap_cols == 0 {
            return (lines.into_iter().map(<[char]>::to_vec).collect(), overflow);
        }

        let (wrapped, clipped) = wrap_lines(
            &lines,
            max_lines,
            wrap_cols,
            wrap_sign_width,
            wrap_word,
            |content, cols| width_overflow(content, tabstop, cols),
        );
        (wrapped, overflow || clipped)
    }
}

impl fmt::Display for Chars {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use fmt::Write;
        if let Some(bytes) = self.bytes() {
            return f.write_str(str::from_utf8(bytes).expect("ASCII storage"));
        }
        for &c in self.runes().unwrap() {
            f.write_char(c)?;
        }
        Ok(())
    }
}

fn width_overflow(text: &[char], tabstop: i32, limit: i32) -> Option<usize> {
    let (prop, cells) = grapheme_info(*text.first()?);
    let initial = (TRANSITIONS[0][prop] & 15, prop, cells);
    let (end, _, overflow) = width_prefix(
        text,
        limit,
        initial,
        |text, width, (mut state, first_prop, mut cell)| {
            let mut i = 1;
            let mut next = (first_prop, cell);
            while let Some(&c) = text.get(i) {
                let (prop, w) = grapheme_info(c);
                let step = TRANSITIONS[state as usize][prop];
                state = step & 15;
                if step & 16 != 0 {
                    next = (prop, w);
                    break;
                }
                if first_prop == PICTOGRAPHIC {
                    match c {
                        '\u{fe0e}' => cell = 1,
                        '\u{fe0f}' => cell = 2,
                        _ => {}
                    }
                } else if first_prop != REGIONAL && first_prop != HANGUL_L {
                    cell += w;
                }
                cell += i32::from(c == '\r' || c == '\n');
                i += 1;
            }
            let first = text[0];
            let advance = if first == '\t' {
                tabstop - width % tabstop
            } else {
                cell + i32::from(first == '\r' || first == '\n')
            };
            Some((&text[i..], advance, (state, next.0, next.1)))
        },
    );
    overflow.map(|_| end)
}

// Grapheme boundaries and cell widths follow the Unicode 15.0 tables and
// grapheme state machine in uniseg 0.4.7 (https://www.unicode.org/license.html).
// MIT License
//
// Copyright (c) 2019 Oliver Kuederle
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.
const PICTOGRAPHIC: usize = 13;
const REGIONAL: usize = 14;
const HANGUL_L: usize = 4;

fn grapheme_info(c: char) -> (usize, i32) {
    let cp = c as u32;
    if (' '..='~').contains(&c) {
        return (0, 1);
    }
    if (0xac00..=0xd7a3).contains(&cp) {
        return (
            if (cp - 0xac00).is_multiple_of(28) {
                7
            } else {
                8
            },
            2,
        );
    }
    let i = GRAPHEME_INFO.partition_point(|&(lo, _, _)| lo <= cp);
    if let Some(&(_, hi, value)) = i.checked_sub(1).and_then(|i| GRAPHEME_INFO.get(i))
        && cp <= hi
    {
        return (usize::from(value >> 3), i32::from(value & 7));
    }
    (0, 1)
}

// Indexed by parser state and grapheme property. Bit 4 marks a boundary.
const TRANSITIONS: [[u8; 15]; 11] = [
    [16, 18, 17, 18, 19, 20, 21, 20, 21, 0, 0, 0, 22, 23, 25],
    [16, 18, 17, 2, 19, 20, 21, 20, 21, 16, 16, 16, 22, 23, 25],
    [16, 18, 17, 18, 19, 20, 21, 20, 21, 16, 16, 16, 22, 23, 25],
    [16, 18, 17, 18, 3, 4, 21, 4, 5, 0, 0, 0, 22, 23, 25],
    [16, 18, 17, 18, 19, 4, 5, 20, 21, 0, 0, 0, 22, 23, 25],
    [16, 18, 17, 18, 19, 20, 5, 20, 21, 0, 0, 0, 22, 23, 25],
    [0, 18, 17, 18, 3, 4, 5, 4, 5, 0, 0, 0, 6, 7, 9],
    [16, 18, 17, 18, 19, 20, 21, 20, 21, 7, 8, 0, 22, 23, 25],
    [16, 18, 17, 18, 19, 20, 21, 20, 21, 0, 0, 0, 22, 7, 25],
    [16, 18, 17, 18, 19, 20, 21, 20, 21, 0, 0, 0, 22, 23, 10],
    [16, 18, 17, 18, 19, 20, 21, 20, 21, 0, 0, 0, 22, 23, 25],
];

// Generated ranges; low three bits are cell width, upper bits are grapheme property.
const GRAPHEME_INFO: &[(u32, u32, u8)] = &[
    (0x0, 0x9, 8),
    (0xa, 0xa, 24),
    (0xb, 0xc, 8),
    (0xd, 0xd, 16),
    (0xe, 0x1f, 8),
    (0x7f, 0x9f, 8),
    (0xa9, 0xa9, 105),
    (0xad, 0xad, 8),
    (0xae, 0xae, 105),
    (0x300, 0x36f, 72),
    (0x483, 0x489, 72),
    (0x591, 0x5bd, 72),
    (0x5bf, 0x5bf, 72),
    (0x5c1, 0x5c2, 72),
    (0x5c4, 0x5c5, 72),
    (0x5c7, 0x5c7, 72),
    (0x600, 0x605, 97),
    (0x610, 0x61a, 72),
    (0x61c, 0x61c, 8),
    (0x64b, 0x65f, 72),
    (0x670, 0x670, 72),
    (0x6d6, 0x6dc, 72),
    (0x6dd, 0x6dd, 97),
    (0x6df, 0x6e4, 72),
    (0x6e7, 0x6e8, 72),
    (0x6ea, 0x6ed, 72),
    (0x70f, 0x70f, 97),
    (0x711, 0x711, 72),
    (0x730, 0x74a, 72),
    (0x7a6, 0x7b0, 72),
    (0x7eb, 0x7f3, 72),
    (0x7fd, 0x7fd, 72),
    (0x816, 0x819, 72),
    (0x81b, 0x823, 72),
    (0x825, 0x827, 72),
    (0x829, 0x82d, 72),
    (0x859, 0x85b, 72),
    (0x890, 0x891, 97),
    (0x898, 0x89f, 72),
    (0x8ca, 0x8e1, 72),
    (0x8e2, 0x8e2, 97),
    (0x8e3, 0x902, 72),
    (0x903, 0x903, 89),
    (0x93a, 0x93a, 72),
    (0x93b, 0x93b, 89),
    (0x93c, 0x93c, 72),
    (0x93e, 0x940, 89),
    (0x941, 0x948, 72),
    (0x949, 0x94c, 89),
    (0x94d, 0x94d, 72),
    (0x94e, 0x94f, 89),
    (0x951, 0x957, 72),
    (0x962, 0x963, 72),
    (0x981, 0x981, 72),
    (0x982, 0x983, 89),
    (0x9bc, 0x9bc, 72),
    (0x9be, 0x9be, 72),
    (0x9bf, 0x9c0, 89),
    (0x9c1, 0x9c4, 72),
    (0x9c7, 0x9c8, 89),
    (0x9cb, 0x9cc, 89),
    (0x9cd, 0x9cd, 72),
    (0x9d7, 0x9d7, 72),
    (0x9e2, 0x9e3, 72),
    (0x9fe, 0x9fe, 72),
    (0xa01, 0xa02, 72),
    (0xa03, 0xa03, 89),
    (0xa3c, 0xa3c, 72),
    (0xa3e, 0xa40, 89),
    (0xa41, 0xa42, 72),
    (0xa47, 0xa48, 72),
    (0xa4b, 0xa4d, 72),
    (0xa51, 0xa51, 72),
    (0xa70, 0xa71, 72),
    (0xa75, 0xa75, 72),
    (0xa81, 0xa82, 72),
    (0xa83, 0xa83, 89),
    (0xabc, 0xabc, 72),
    (0xabe, 0xac0, 89),
    (0xac1, 0xac5, 72),
    (0xac7, 0xac8, 72),
    (0xac9, 0xac9, 89),
    (0xacb, 0xacc, 89),
    (0xacd, 0xacd, 72),
    (0xae2, 0xae3, 72),
    (0xafa, 0xaff, 72),
    (0xb01, 0xb01, 72),
    (0xb02, 0xb03, 89),
    (0xb3c, 0xb3c, 72),
    (0xb3e, 0xb3f, 72),
    (0xb40, 0xb40, 89),
    (0xb41, 0xb44, 72),
    (0xb47, 0xb48, 89),
    (0xb4b, 0xb4c, 89),
    (0xb4d, 0xb4d, 72),
    (0xb55, 0xb57, 72),
    (0xb62, 0xb63, 72),
    (0xb82, 0xb82, 72),
    (0xbbe, 0xbbe, 72),
    (0xbbf, 0xbbf, 89),
    (0xbc0, 0xbc0, 72),
    (0xbc1, 0xbc2, 89),
    (0xbc6, 0xbc8, 89),
    (0xbca, 0xbcc, 89),
    (0xbcd, 0xbcd, 72),
    (0xbd7, 0xbd7, 72),
    (0xc00, 0xc00, 72),
    (0xc01, 0xc03, 89),
    (0xc04, 0xc04, 72),
    (0xc3c, 0xc3c, 72),
    (0xc3e, 0xc40, 72),
    (0xc41, 0xc44, 89),
    (0xc46, 0xc48, 72),
    (0xc4a, 0xc4d, 72),
    (0xc55, 0xc56, 72),
    (0xc62, 0xc63, 72),
    (0xc81, 0xc81, 72),
    (0xc82, 0xc83, 89),
    (0xcbc, 0xcbc, 72),
    (0xcbe, 0xcbe, 89),
    (0xcbf, 0xcbf, 72),
    (0xcc0, 0xcc1, 89),
    (0xcc2, 0xcc2, 72),
    (0xcc3, 0xcc4, 89),
    (0xcc6, 0xcc6, 72),
    (0xcc7, 0xcc8, 89),
    (0xcca, 0xccb, 89),
    (0xccc, 0xccd, 72),
    (0xcd5, 0xcd6, 72),
    (0xce2, 0xce3, 72),
    (0xcf3, 0xcf3, 89),
    (0xd00, 0xd01, 72),
    (0xd02, 0xd03, 89),
    (0xd3b, 0xd3c, 72),
    (0xd3e, 0xd3e, 72),
    (0xd3f, 0xd40, 89),
    (0xd41, 0xd44, 72),
    (0xd46, 0xd48, 89),
    (0xd4a, 0xd4c, 89),
    (0xd4d, 0xd4d, 72),
    (0xd4e, 0xd4e, 97),
    (0xd57, 0xd57, 72),
    (0xd62, 0xd63, 72),
    (0xd81, 0xd81, 72),
    (0xd82, 0xd83, 89),
    (0xdca, 0xdca, 72),
    (0xdcf, 0xdcf, 72),
    (0xdd0, 0xdd1, 89),
    (0xdd2, 0xdd4, 72),
    (0xdd6, 0xdd6, 72),
    (0xdd8, 0xdde, 89),
    (0xddf, 0xddf, 72),
    (0xdf2, 0xdf3, 89),
    (0xe31, 0xe31, 72),
    (0xe33, 0xe33, 89),
    (0xe34, 0xe3a, 72),
    (0xe47, 0xe4e, 72),
    (0xeb1, 0xeb1, 72),
    (0xeb3, 0xeb3, 89),
    (0xeb4, 0xebc, 72),
    (0xec8, 0xece, 72),
    (0xf18, 0xf19, 72),
    (0xf35, 0xf35, 72),
    (0xf37, 0xf37, 72),
    (0xf39, 0xf39, 72),
    (0xf3e, 0xf3f, 89),
    (0xf71, 0xf7e, 72),
    (0xf7f, 0xf7f, 89),
    (0xf80, 0xf84, 72),
    (0xf86, 0xf87, 72),
    (0xf8d, 0xf97, 72),
    (0xf99, 0xfbc, 72),
    (0xfc6, 0xfc6, 72),
    (0x102d, 0x1030, 72),
    (0x1031, 0x1031, 89),
    (0x1032, 0x1037, 72),
    (0x1039, 0x103a, 72),
    (0x103b, 0x103c, 89),
    (0x103d, 0x103e, 72),
    (0x1056, 0x1057, 89),
    (0x1058, 0x1059, 72),
    (0x105e, 0x1060, 72),
    (0x1071, 0x1074, 72),
    (0x1082, 0x1082, 72),
    (0x1084, 0x1084, 89),
    (0x1085, 0x1086, 72),
    (0x108d, 0x108d, 72),
    (0x109d, 0x109d, 72),
    (0x1100, 0x115f, 34),
    (0x1160, 0x11a7, 41),
    (0x11a8, 0x11ff, 49),
    (0x135d, 0x135f, 72),
    (0x1712, 0x1714, 72),
    (0x1715, 0x1715, 89),
    (0x1732, 0x1733, 72),
    (0x1734, 0x1734, 89),
    (0x1752, 0x1753, 72),
    (0x1772, 0x1773, 72),
    (0x17b4, 0x17b5, 72),
    (0x17b6, 0x17b6, 89),
    (0x17b7, 0x17bd, 72),
    (0x17be, 0x17c5, 89),
    (0x17c6, 0x17c6, 72),
    (0x17c7, 0x17c8, 89),
    (0x17c9, 0x17d3, 72),
    (0x17dd, 0x17dd, 72),
    (0x180b, 0x180d, 72),
    (0x180e, 0x180e, 8),
    (0x180f, 0x180f, 72),
    (0x1885, 0x1886, 72),
    (0x18a9, 0x18a9, 72),
    (0x1920, 0x1922, 72),
    (0x1923, 0x1926, 89),
    (0x1927, 0x1928, 72),
    (0x1929, 0x192b, 89),
    (0x1930, 0x1931, 89),
    (0x1932, 0x1932, 72),
    (0x1933, 0x1938, 89),
    (0x1939, 0x193b, 72),
    (0x1a17, 0x1a18, 72),
    (0x1a19, 0x1a1a, 89),
    (0x1a1b, 0x1a1b, 72),
    (0x1a55, 0x1a55, 89),
    (0x1a56, 0x1a56, 72),
    (0x1a57, 0x1a57, 89),
    (0x1a58, 0x1a5e, 72),
    (0x1a60, 0x1a60, 72),
    (0x1a62, 0x1a62, 72),
    (0x1a65, 0x1a6c, 72),
    (0x1a6d, 0x1a72, 89),
    (0x1a73, 0x1a7c, 72),
    (0x1a7f, 0x1a7f, 72),
    (0x1ab0, 0x1ace, 72),
    (0x1b00, 0x1b03, 72),
    (0x1b04, 0x1b04, 89),
    (0x1b34, 0x1b3a, 72),
    (0x1b3b, 0x1b3b, 89),
    (0x1b3c, 0x1b3c, 72),
    (0x1b3d, 0x1b41, 89),
    (0x1b42, 0x1b42, 72),
    (0x1b43, 0x1b44, 89),
    (0x1b6b, 0x1b73, 72),
    (0x1b80, 0x1b81, 72),
    (0x1b82, 0x1b82, 89),
    (0x1ba1, 0x1ba1, 89),
    (0x1ba2, 0x1ba5, 72),
    (0x1ba6, 0x1ba7, 89),
    (0x1ba8, 0x1ba9, 72),
    (0x1baa, 0x1baa, 89),
    (0x1bab, 0x1bad, 72),
    (0x1be6, 0x1be6, 72),
    (0x1be7, 0x1be7, 89),
    (0x1be8, 0x1be9, 72),
    (0x1bea, 0x1bec, 89),
    (0x1bed, 0x1bed, 72),
    (0x1bee, 0x1bee, 89),
    (0x1bef, 0x1bf1, 72),
    (0x1bf2, 0x1bf3, 89),
    (0x1c24, 0x1c2b, 89),
    (0x1c2c, 0x1c33, 72),
    (0x1c34, 0x1c35, 89),
    (0x1c36, 0x1c37, 72),
    (0x1cd0, 0x1cd2, 72),
    (0x1cd4, 0x1ce0, 72),
    (0x1ce1, 0x1ce1, 89),
    (0x1ce2, 0x1ce8, 72),
    (0x1ced, 0x1ced, 72),
    (0x1cf4, 0x1cf4, 72),
    (0x1cf7, 0x1cf7, 89),
    (0x1cf8, 0x1cf9, 72),
    (0x1dc0, 0x1dff, 72),
    (0x200b, 0x200b, 8),
    (0x200c, 0x200c, 72),
    (0x200d, 0x200d, 80),
    (0x200e, 0x200f, 8),
    (0x2028, 0x202e, 8),
    (0x203c, 0x203c, 105),
    (0x2049, 0x2049, 105),
    (0x2060, 0x206f, 8),
    (0x20d0, 0x20f0, 72),
    (0x2122, 0x2122, 105),
    (0x2139, 0x2139, 105),
    (0x2194, 0x2199, 105),
    (0x21a9, 0x21aa, 105),
    (0x231a, 0x231b, 106),
    (0x2328, 0x2328, 105),
    (0x2329, 0x232a, 2),
    (0x2388, 0x2388, 105),
    (0x23cf, 0x23cf, 105),
    (0x23e9, 0x23ec, 106),
    (0x23ed, 0x23ef, 105),
    (0x23f0, 0x23f0, 106),
    (0x23f1, 0x23f2, 105),
    (0x23f3, 0x23f3, 106),
    (0x23f8, 0x23fa, 105),
    (0x24c2, 0x24c2, 105),
    (0x25aa, 0x25ab, 105),
    (0x25b6, 0x25b6, 105),
    (0x25c0, 0x25c0, 105),
    (0x25fb, 0x25fc, 105),
    (0x25fd, 0x25fe, 106),
    (0x2600, 0x2605, 105),
    (0x2607, 0x2612, 105),
    (0x2614, 0x2615, 106),
    (0x2616, 0x2647, 105),
    (0x2648, 0x2653, 106),
    (0x2654, 0x267e, 105),
    (0x267f, 0x267f, 106),
    (0x2680, 0x2685, 105),
    (0x2690, 0x2692, 105),
    (0x2693, 0x2693, 106),
    (0x2694, 0x26a0, 105),
    (0x26a1, 0x26a1, 106),
    (0x26a2, 0x26a9, 105),
    (0x26aa, 0x26ab, 106),
    (0x26ac, 0x26bc, 105),
    (0x26bd, 0x26be, 106),
    (0x26bf, 0x26c3, 105),
    (0x26c4, 0x26c5, 106),
    (0x26c6, 0x26cd, 105),
    (0x26ce, 0x26ce, 106),
    (0x26cf, 0x26d3, 105),
    (0x26d4, 0x26d4, 106),
    (0x26d5, 0x26e9, 105),
    (0x26ea, 0x26ea, 106),
    (0x26eb, 0x26f1, 105),
    (0x26f2, 0x26f3, 106),
    (0x26f4, 0x26f4, 105),
    (0x26f5, 0x26f5, 106),
    (0x26f6, 0x26f9, 105),
    (0x26fa, 0x26fa, 106),
    (0x26fb, 0x26fc, 105),
    (0x26fd, 0x26fd, 106),
    (0x26fe, 0x2704, 105),
    (0x2705, 0x2705, 106),
    (0x2708, 0x2709, 105),
    (0x270a, 0x270b, 106),
    (0x270c, 0x2712, 105),
    (0x2714, 0x2714, 105),
    (0x2716, 0x2716, 105),
    (0x271d, 0x271d, 105),
    (0x2721, 0x2721, 105),
    (0x2728, 0x2728, 106),
    (0x2733, 0x2734, 105),
    (0x2744, 0x2744, 105),
    (0x2747, 0x2747, 105),
    (0x274c, 0x274c, 106),
    (0x274e, 0x274e, 106),
    (0x2753, 0x2755, 106),
    (0x2757, 0x2757, 106),
    (0x2763, 0x2767, 105),
    (0x2795, 0x2797, 106),
    (0x27a1, 0x27a1, 105),
    (0x27b0, 0x27b0, 106),
    (0x27bf, 0x27bf, 106),
    (0x2934, 0x2935, 105),
    (0x2b05, 0x2b07, 105),
    (0x2b1b, 0x2b1c, 106),
    (0x2b50, 0x2b50, 106),
    (0x2b55, 0x2b55, 106),
    (0x2cef, 0x2cf1, 72),
    (0x2d7f, 0x2d7f, 72),
    (0x2de0, 0x2dff, 72),
    (0x2e3a, 0x2e3a, 3),
    (0x2e3b, 0x2e3b, 4),
    (0x2e80, 0x2e99, 2),
    (0x2e9b, 0x2ef3, 2),
    (0x2f00, 0x2fd5, 2),
    (0x2ff0, 0x2ffb, 2),
    (0x3000, 0x3029, 2),
    (0x302a, 0x302f, 72),
    (0x3030, 0x3030, 105),
    (0x3031, 0x303c, 2),
    (0x303d, 0x303d, 105),
    (0x303e, 0x303e, 2),
    (0x3041, 0x3096, 2),
    (0x3099, 0x309a, 72),
    (0x309b, 0x30ff, 2),
    (0x3105, 0x312f, 2),
    (0x3131, 0x318e, 2),
    (0x3190, 0x31e3, 2),
    (0x31f0, 0x321e, 2),
    (0x3220, 0x3247, 2),
    (0x3250, 0x3296, 2),
    (0x3297, 0x3297, 105),
    (0x3298, 0x3298, 2),
    (0x3299, 0x3299, 105),
    (0x329a, 0x4dbf, 2),
    (0x4e00, 0xa48c, 2),
    (0xa490, 0xa4c6, 2),
    (0xa66f, 0xa672, 72),
    (0xa674, 0xa67d, 72),
    (0xa69e, 0xa69f, 72),
    (0xa6f0, 0xa6f1, 72),
    (0xa802, 0xa802, 72),
    (0xa806, 0xa806, 72),
    (0xa80b, 0xa80b, 72),
    (0xa823, 0xa824, 89),
    (0xa825, 0xa826, 72),
    (0xa827, 0xa827, 89),
    (0xa82c, 0xa82c, 72),
    (0xa880, 0xa881, 89),
    (0xa8b4, 0xa8c3, 89),
    (0xa8c4, 0xa8c5, 72),
    (0xa8e0, 0xa8f1, 72),
    (0xa8ff, 0xa8ff, 72),
    (0xa926, 0xa92d, 72),
    (0xa947, 0xa951, 72),
    (0xa952, 0xa953, 89),
    (0xa960, 0xa97c, 34),
    (0xa980, 0xa982, 72),
    (0xa983, 0xa983, 89),
    (0xa9b3, 0xa9b3, 72),
    (0xa9b4, 0xa9b5, 89),
    (0xa9b6, 0xa9b9, 72),
    (0xa9ba, 0xa9bb, 89),
    (0xa9bc, 0xa9bd, 72),
    (0xa9be, 0xa9c0, 89),
    (0xa9e5, 0xa9e5, 72),
    (0xaa29, 0xaa2e, 72),
    (0xaa2f, 0xaa30, 89),
    (0xaa31, 0xaa32, 72),
    (0xaa33, 0xaa34, 89),
    (0xaa35, 0xaa36, 72),
    (0xaa43, 0xaa43, 72),
    (0xaa4c, 0xaa4c, 72),
    (0xaa4d, 0xaa4d, 89),
    (0xaa7c, 0xaa7c, 72),
    (0xaab0, 0xaab0, 72),
    (0xaab2, 0xaab4, 72),
    (0xaab7, 0xaab8, 72),
    (0xaabe, 0xaabf, 72),
    (0xaac1, 0xaac1, 72),
    (0xaaeb, 0xaaeb, 89),
    (0xaaec, 0xaaed, 72),
    (0xaaee, 0xaaef, 89),
    (0xaaf5, 0xaaf5, 89),
    (0xaaf6, 0xaaf6, 72),
    (0xabe3, 0xabe4, 89),
    (0xabe5, 0xabe5, 72),
    (0xabe6, 0xabe7, 89),
    (0xabe8, 0xabe8, 72),
    (0xabe9, 0xabea, 89),
    (0xabec, 0xabec, 89),
    (0xabed, 0xabed, 72),
    (0xd7b0, 0xd7c6, 41),
    (0xd7cb, 0xd7fb, 49),
    (0xf900, 0xfaff, 2),
    (0xfb1e, 0xfb1e, 72),
    (0xfe00, 0xfe0f, 72),
    (0xfe10, 0xfe19, 2),
    (0xfe20, 0xfe2f, 72),
    (0xfe30, 0xfe52, 2),
    (0xfe54, 0xfe66, 2),
    (0xfe68, 0xfe6b, 2),
    (0xfeff, 0xfeff, 8),
    (0xff01, 0xff60, 2),
    (0xff9e, 0xff9f, 72),
    (0xffe0, 0xffe6, 2),
    (0xfff0, 0xfffb, 8),
    (0x101fd, 0x101fd, 72),
    (0x102e0, 0x102e0, 72),
    (0x10376, 0x1037a, 72),
    (0x10a01, 0x10a03, 72),
    (0x10a05, 0x10a06, 72),
    (0x10a0c, 0x10a0f, 72),
    (0x10a38, 0x10a3a, 72),
    (0x10a3f, 0x10a3f, 72),
    (0x10ae5, 0x10ae6, 72),
    (0x10d24, 0x10d27, 72),
    (0x10eab, 0x10eac, 72),
    (0x10efd, 0x10eff, 72),
    (0x10f46, 0x10f50, 72),
    (0x10f82, 0x10f85, 72),
    (0x11000, 0x11000, 89),
    (0x11001, 0x11001, 72),
    (0x11002, 0x11002, 89),
    (0x11038, 0x11046, 72),
    (0x11070, 0x11070, 72),
    (0x11073, 0x11074, 72),
    (0x1107f, 0x11081, 72),
    (0x11082, 0x11082, 89),
    (0x110b0, 0x110b2, 89),
    (0x110b3, 0x110b6, 72),
    (0x110b7, 0x110b8, 89),
    (0x110b9, 0x110ba, 72),
    (0x110bd, 0x110bd, 97),
    (0x110c2, 0x110c2, 72),
    (0x110cd, 0x110cd, 97),
    (0x11100, 0x11102, 72),
    (0x11127, 0x1112b, 72),
    (0x1112c, 0x1112c, 89),
    (0x1112d, 0x11134, 72),
    (0x11145, 0x11146, 89),
    (0x11173, 0x11173, 72),
    (0x11180, 0x11181, 72),
    (0x11182, 0x11182, 89),
    (0x111b3, 0x111b5, 89),
    (0x111b6, 0x111be, 72),
    (0x111bf, 0x111c0, 89),
    (0x111c2, 0x111c3, 97),
    (0x111c9, 0x111cc, 72),
    (0x111ce, 0x111ce, 89),
    (0x111cf, 0x111cf, 72),
    (0x1122c, 0x1122e, 89),
    (0x1122f, 0x11231, 72),
    (0x11232, 0x11233, 89),
    (0x11234, 0x11234, 72),
    (0x11235, 0x11235, 89),
    (0x11236, 0x11237, 72),
    (0x1123e, 0x1123e, 72),
    (0x11241, 0x11241, 72),
    (0x112df, 0x112df, 72),
    (0x112e0, 0x112e2, 89),
    (0x112e3, 0x112ea, 72),
    (0x11300, 0x11301, 72),
    (0x11302, 0x11303, 89),
    (0x1133b, 0x1133c, 72),
    (0x1133e, 0x1133e, 72),
    (0x1133f, 0x1133f, 89),
    (0x11340, 0x11340, 72),
    (0x11341, 0x11344, 89),
    (0x11347, 0x11348, 89),
    (0x1134b, 0x1134d, 89),
    (0x11357, 0x11357, 72),
    (0x11362, 0x11363, 89),
    (0x11366, 0x1136c, 72),
    (0x11370, 0x11374, 72),
    (0x11435, 0x11437, 89),
    (0x11438, 0x1143f, 72),
    (0x11440, 0x11441, 89),
    (0x11442, 0x11444, 72),
    (0x11445, 0x11445, 89),
    (0x11446, 0x11446, 72),
    (0x1145e, 0x1145e, 72),
    (0x114b0, 0x114b0, 72),
    (0x114b1, 0x114b2, 89),
    (0x114b3, 0x114b8, 72),
    (0x114b9, 0x114b9, 89),
    (0x114ba, 0x114ba, 72),
    (0x114bb, 0x114bc, 89),
    (0x114bd, 0x114bd, 72),
    (0x114be, 0x114be, 89),
    (0x114bf, 0x114c0, 72),
    (0x114c1, 0x114c1, 89),
    (0x114c2, 0x114c3, 72),
    (0x115af, 0x115af, 72),
    (0x115b0, 0x115b1, 89),
    (0x115b2, 0x115b5, 72),
    (0x115b8, 0x115bb, 89),
    (0x115bc, 0x115bd, 72),
    (0x115be, 0x115be, 89),
    (0x115bf, 0x115c0, 72),
    (0x115dc, 0x115dd, 72),
    (0x11630, 0x11632, 89),
    (0x11633, 0x1163a, 72),
    (0x1163b, 0x1163c, 89),
    (0x1163d, 0x1163d, 72),
    (0x1163e, 0x1163e, 89),
    (0x1163f, 0x11640, 72),
    (0x116ab, 0x116ab, 72),
    (0x116ac, 0x116ac, 89),
    (0x116ad, 0x116ad, 72),
    (0x116ae, 0x116af, 89),
    (0x116b0, 0x116b5, 72),
    (0x116b6, 0x116b6, 89),
    (0x116b7, 0x116b7, 72),
    (0x1171d, 0x1171f, 72),
    (0x11722, 0x11725, 72),
    (0x11726, 0x11726, 89),
    (0x11727, 0x1172b, 72),
    (0x1182c, 0x1182e, 89),
    (0x1182f, 0x11837, 72),
    (0x11838, 0x11838, 89),
    (0x11839, 0x1183a, 72),
    (0x11930, 0x11930, 72),
    (0x11931, 0x11935, 89),
    (0x11937, 0x11938, 89),
    (0x1193b, 0x1193c, 72),
    (0x1193d, 0x1193d, 89),
    (0x1193e, 0x1193e, 72),
    (0x1193f, 0x1193f, 97),
    (0x11940, 0x11940, 89),
    (0x11941, 0x11941, 97),
    (0x11942, 0x11942, 89),
    (0x11943, 0x11943, 72),
    (0x119d1, 0x119d3, 89),
    (0x119d4, 0x119d7, 72),
    (0x119da, 0x119db, 72),
    (0x119dc, 0x119df, 89),
    (0x119e0, 0x119e0, 72),
    (0x119e4, 0x119e4, 89),
    (0x11a01, 0x11a0a, 72),
    (0x11a33, 0x11a38, 72),
    (0x11a39, 0x11a39, 89),
    (0x11a3a, 0x11a3a, 97),
    (0x11a3b, 0x11a3e, 72),
    (0x11a47, 0x11a47, 72),
    (0x11a51, 0x11a56, 72),
    (0x11a57, 0x11a58, 89),
    (0x11a59, 0x11a5b, 72),
    (0x11a84, 0x11a89, 97),
    (0x11a8a, 0x11a96, 72),
    (0x11a97, 0x11a97, 89),
    (0x11a98, 0x11a99, 72),
    (0x11c2f, 0x11c2f, 89),
    (0x11c30, 0x11c36, 72),
    (0x11c38, 0x11c3d, 72),
    (0x11c3e, 0x11c3e, 89),
    (0x11c3f, 0x11c3f, 72),
    (0x11c92, 0x11ca7, 72),
    (0x11ca9, 0x11ca9, 89),
    (0x11caa, 0x11cb0, 72),
    (0x11cb1, 0x11cb1, 89),
    (0x11cb2, 0x11cb3, 72),
    (0x11cb4, 0x11cb4, 89),
    (0x11cb5, 0x11cb6, 72),
    (0x11d31, 0x11d36, 72),
    (0x11d3a, 0x11d3a, 72),
    (0x11d3c, 0x11d3d, 72),
    (0x11d3f, 0x11d45, 72),
    (0x11d46, 0x11d46, 97),
    (0x11d47, 0x11d47, 72),
    (0x11d8a, 0x11d8e, 89),
    (0x11d90, 0x11d91, 72),
    (0x11d93, 0x11d94, 89),
    (0x11d95, 0x11d95, 72),
    (0x11d96, 0x11d96, 89),
    (0x11d97, 0x11d97, 72),
    (0x11ef3, 0x11ef4, 72),
    (0x11ef5, 0x11ef6, 89),
    (0x11f00, 0x11f01, 72),
    (0x11f02, 0x11f02, 97),
    (0x11f03, 0x11f03, 89),
    (0x11f34, 0x11f35, 89),
    (0x11f36, 0x11f3a, 72),
    (0x11f3e, 0x11f3f, 89),
    (0x11f40, 0x11f40, 72),
    (0x11f41, 0x11f41, 89),
    (0x11f42, 0x11f42, 72),
    (0x13430, 0x1343f, 8),
    (0x13440, 0x13440, 72),
    (0x13447, 0x13455, 72),
    (0x16af0, 0x16af4, 72),
    (0x16b30, 0x16b36, 72),
    (0x16f4f, 0x16f4f, 72),
    (0x16f51, 0x16f87, 89),
    (0x16f8f, 0x16f92, 72),
    (0x16fe0, 0x16fe3, 2),
    (0x16fe4, 0x16fe4, 72),
    (0x16ff0, 0x16ff1, 90),
    (0x17000, 0x187f7, 2),
    (0x18800, 0x18cd5, 2),
    (0x18d00, 0x18d08, 2),
    (0x1aff0, 0x1aff3, 2),
    (0x1aff5, 0x1affb, 2),
    (0x1affd, 0x1affe, 2),
    (0x1b000, 0x1b122, 2),
    (0x1b132, 0x1b132, 2),
    (0x1b150, 0x1b152, 2),
    (0x1b155, 0x1b155, 2),
    (0x1b164, 0x1b167, 2),
    (0x1b170, 0x1b2fb, 2),
    (0x1bc9d, 0x1bc9e, 72),
    (0x1bca0, 0x1bca3, 8),
    (0x1cf00, 0x1cf2d, 72),
    (0x1cf30, 0x1cf46, 72),
    (0x1d165, 0x1d165, 72),
    (0x1d166, 0x1d166, 89),
    (0x1d167, 0x1d169, 72),
    (0x1d16d, 0x1d16d, 89),
    (0x1d16e, 0x1d172, 72),
    (0x1d173, 0x1d17a, 8),
    (0x1d17b, 0x1d182, 72),
    (0x1d185, 0x1d18b, 72),
    (0x1d1aa, 0x1d1ad, 72),
    (0x1d242, 0x1d244, 72),
    (0x1da00, 0x1da36, 72),
    (0x1da3b, 0x1da6c, 72),
    (0x1da75, 0x1da75, 72),
    (0x1da84, 0x1da84, 72),
    (0x1da9b, 0x1da9f, 72),
    (0x1daa1, 0x1daaf, 72),
    (0x1e000, 0x1e006, 72),
    (0x1e008, 0x1e018, 72),
    (0x1e01b, 0x1e021, 72),
    (0x1e023, 0x1e024, 72),
    (0x1e026, 0x1e02a, 72),
    (0x1e08f, 0x1e08f, 72),
    (0x1e130, 0x1e136, 72),
    (0x1e2ae, 0x1e2ae, 72),
    (0x1e2ec, 0x1e2ef, 72),
    (0x1e4ec, 0x1e4ef, 72),
    (0x1e8d0, 0x1e8d6, 72),
    (0x1e944, 0x1e94a, 72),
    (0x1f000, 0x1f003, 105),
    (0x1f004, 0x1f004, 106),
    (0x1f005, 0x1f0ce, 105),
    (0x1f0cf, 0x1f0cf, 106),
    (0x1f0d0, 0x1f0ff, 105),
    (0x1f10d, 0x1f10f, 105),
    (0x1f12f, 0x1f12f, 105),
    (0x1f16c, 0x1f171, 105),
    (0x1f17e, 0x1f17f, 105),
    (0x1f18e, 0x1f18e, 106),
    (0x1f191, 0x1f19a, 106),
    (0x1f1ad, 0x1f1e5, 105),
    (0x1f1e6, 0x1f1ff, 114),
    (0x1f200, 0x1f200, 2),
    (0x1f201, 0x1f201, 106),
    (0x1f202, 0x1f20f, 105),
    (0x1f210, 0x1f219, 2),
    (0x1f21a, 0x1f21a, 106),
    (0x1f21b, 0x1f22e, 2),
    (0x1f22f, 0x1f22f, 106),
    (0x1f230, 0x1f231, 2),
    (0x1f232, 0x1f236, 106),
    (0x1f237, 0x1f237, 105),
    (0x1f238, 0x1f23a, 106),
    (0x1f23b, 0x1f23b, 2),
    (0x1f23c, 0x1f23f, 105),
    (0x1f240, 0x1f248, 2),
    (0x1f249, 0x1f24f, 105),
    (0x1f250, 0x1f251, 106),
    (0x1f252, 0x1f2ff, 105),
    (0x1f300, 0x1f320, 106),
    (0x1f321, 0x1f32c, 105),
    (0x1f32d, 0x1f335, 106),
    (0x1f336, 0x1f336, 105),
    (0x1f337, 0x1f37c, 106),
    (0x1f37d, 0x1f37d, 105),
    (0x1f37e, 0x1f393, 106),
    (0x1f394, 0x1f39f, 105),
    (0x1f3a0, 0x1f3ca, 106),
    (0x1f3cb, 0x1f3ce, 105),
    (0x1f3cf, 0x1f3d3, 106),
    (0x1f3d4, 0x1f3df, 105),
    (0x1f3e0, 0x1f3f0, 106),
    (0x1f3f1, 0x1f3f3, 105),
    (0x1f3f4, 0x1f3f4, 106),
    (0x1f3f5, 0x1f3f7, 105),
    (0x1f3f8, 0x1f3fa, 106),
    (0x1f3fb, 0x1f3ff, 72),
    (0x1f400, 0x1f43e, 106),
    (0x1f43f, 0x1f43f, 105),
    (0x1f440, 0x1f440, 106),
    (0x1f441, 0x1f441, 105),
    (0x1f442, 0x1f4fc, 106),
    (0x1f4fd, 0x1f4fe, 105),
    (0x1f4ff, 0x1f53d, 106),
    (0x1f546, 0x1f54a, 105),
    (0x1f54b, 0x1f54e, 106),
    (0x1f54f, 0x1f54f, 105),
    (0x1f550, 0x1f567, 106),
    (0x1f568, 0x1f579, 105),
    (0x1f57a, 0x1f57a, 106),
    (0x1f57b, 0x1f594, 105),
    (0x1f595, 0x1f596, 106),
    (0x1f597, 0x1f5a3, 105),
    (0x1f5a4, 0x1f5a4, 106),
    (0x1f5a5, 0x1f5fa, 105),
    (0x1f5fb, 0x1f64f, 106),
    (0x1f680, 0x1f6c5, 106),
    (0x1f6c6, 0x1f6cb, 105),
    (0x1f6cc, 0x1f6cc, 106),
    (0x1f6cd, 0x1f6cf, 105),
    (0x1f6d0, 0x1f6d2, 106),
    (0x1f6d3, 0x1f6d4, 105),
    (0x1f6d5, 0x1f6d7, 106),
    (0x1f6d8, 0x1f6db, 105),
    (0x1f6dc, 0x1f6df, 106),
    (0x1f6e0, 0x1f6ea, 105),
    (0x1f6eb, 0x1f6ec, 106),
    (0x1f6ed, 0x1f6f3, 105),
    (0x1f6f4, 0x1f6fc, 106),
    (0x1f6fd, 0x1f6ff, 105),
    (0x1f774, 0x1f77f, 105),
    (0x1f7d5, 0x1f7df, 105),
    (0x1f7e0, 0x1f7eb, 106),
    (0x1f7ec, 0x1f7ef, 105),
    (0x1f7f0, 0x1f7f0, 106),
    (0x1f7f1, 0x1f7ff, 105),
    (0x1f80c, 0x1f80f, 105),
    (0x1f848, 0x1f84f, 105),
    (0x1f85a, 0x1f85f, 105),
    (0x1f888, 0x1f88f, 105),
    (0x1f8ae, 0x1f8ff, 105),
    (0x1f90c, 0x1f93a, 106),
    (0x1f93c, 0x1f945, 106),
    (0x1f947, 0x1f9ff, 106),
    (0x1fa00, 0x1fa6f, 105),
    (0x1fa70, 0x1fa7c, 106),
    (0x1fa7d, 0x1fa7f, 105),
    (0x1fa80, 0x1fa88, 106),
    (0x1fa89, 0x1fa8f, 105),
    (0x1fa90, 0x1fabd, 106),
    (0x1fabe, 0x1fabe, 105),
    (0x1fabf, 0x1fac5, 106),
    (0x1fac6, 0x1facd, 105),
    (0x1face, 0x1fadb, 106),
    (0x1fadc, 0x1fadf, 105),
    (0x1fae0, 0x1fae8, 106),
    (0x1fae9, 0x1faef, 105),
    (0x1faf0, 0x1faf8, 106),
    (0x1faf9, 0x1faff, 105),
    (0x1fc00, 0x1fffd, 105),
    (0x20000, 0x2fffd, 2),
    (0x30000, 0x3fffd, 2),
    (0xe0000, 0xe001f, 8),
    (0xe0020, 0xe007f, 72),
    (0xe0080, 0xe00ff, 8),
    (0xe0100, 0xe01ef, 72),
    (0xe01f0, 0xe0fff, 8),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernels::count_runes;

    fn random(seed: u64) -> impl FnMut(usize) -> usize {
        let mut state = seed;
        move |n| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        }
    }

    fn reference_decode(mut bytes: &[u8]) -> Vec<char> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            let next = (1..=bytes.len().min(4)).find_map(|n| {
                str::from_utf8(&bytes[..n])
                    .ok()
                    .map(|s| (n, s.chars().next().unwrap()))
            });
            let (n, c) = next.unwrap_or((1, '�'));
            out.push(c);
            bytes = &bytes[n..];
        }
        out
    }

    #[test]
    fn storage_views_prepend_and_cut_keep_the_same_rune_prefix() {
        let batch = TextArena::new(b"beforeabcafter");
        let mut values = [
            (to_chars(b"abc"), b"abc".as_slice()),
            (batch.view(6..9), b"abc".as_slice()),
            (to_chars("aÉc"), "aÉc".as_bytes()),
            (to_chars(b"a\xf0\x9fc"), b"a\xf0\x9fc".as_slice()),
        ];
        for (text, raw) in &mut values {
            let expected = reference_decode(raw);
            assert_eq!(text.to_runes().as_ref(), expected);
            assert_eq!(text.len(), expected.len());
            for (i, ch) in expected.iter().enumerate() {
                assert_eq!(text.get(i), *ch);
            }
            text.prepend("ç");
            let mut bytes = "ç".as_bytes().to_vec();
            bytes.extend_from_slice(raw);
            assert_eq!(text.to_bytes().as_ref(), bytes);
            text.slice_right(3);
            assert_eq!(text.to_runes().as_ref(), &reference_decode(&bytes)[..3]);
            let kept = if raw.starts_with(b"a\xf0") {
                4
            } else {
                bytes.len() - 1
            };
            assert_eq!(text.to_bytes().as_ref(), &bytes[..kept]);
        }
    }

    #[test]
    fn test_set_text_preserves_index() {
        let mut chars = to_chars("old");
        chars.index = 42;
        chars.trim_length();
        // A concurrent reader and the mutator cannot overlap in safe Rust.
        let index = std::thread::scope(|scope| scope.spawn(|| chars.index).join().unwrap());
        chars.set_text(to_chars(" café "));
        assert_eq!((index, chars.index), (42, 42));
        assert_eq!(chars.to_str(), " café ");
        assert_eq!(chars.trim_length(), 4);
        assert!(chars.may_fold_to_ascii());
    }

    #[test]
    fn uncached_copy_keeps_the_fold_hint_but_not_the_trim_cache() {
        let mut text = to_chars(" é ");
        text.index = 3;
        assert_eq!(text.trim_length(), 1);
        assert_ne!(text.metadata.load(Relaxed) & KNOWN, 0);
        let copy = text.uncached_copy();
        assert_eq!(copy.metadata.load(Relaxed), FOLD);
        assert_eq!(copy.index, 3);
        assert_eq!(copy.to_bytes(), text.to_bytes());
        assert_eq!(copy.trim_length(), 1);
        assert_eq!(copy.metadata.load(Relaxed), text.metadata.load(Relaxed));
    }

    #[test]
    fn ascii_arena_views_outlive_the_arena_and_trim_independently() {
        let (mut shared, other, mut empty) = {
            let arena = TextArena::new(b"x\0 cat \0tail\xff");
            let invalid = arena.view(8..13);
            assert!(!invalid.is_bytes());
            assert_eq!(invalid.to_bytes().as_ref(), b"tail\xff");
            assert!(
                arena.backing.get().is_none(),
                "no copy until the first ASCII view"
            );
            (arena.view(2..7), arena.view(8..12), arena.view(0..0))
        };
        let retained = shared.clone();
        assert!(shared.is_bytes());
        assert_eq!(shared.trim_length(), 3);
        assert_eq!(shared.get(1), 'c');
        shared.trim_trailing_whitespaces(0);
        assert_eq!(shared.to_bytes().as_ref(), b" cat");
        shared.prepend("é");
        assert_eq!(shared.to_str(), "é cat");
        assert_eq!(shared.trim_length(), 5);
        assert!(shared.may_fold_to_ascii());
        assert_eq!(retained.uncached_copy().to_str(), " cat ");
        assert_eq!(other.to_str(), "tail");
        empty.prepend("ascii");
        assert_eq!(empty.bytes(), Some(b"ascii".as_slice()));
    }

    #[test]
    fn test_count_runes() {
        for s in [
            "",
            "a",
            "abc",
            "한글",
            "🎉🎉",
            "\tabc한글  ",
            &"漢字".repeat(50),
            &("a".repeat(33) + "é"),
        ] {
            assert_eq!(count_runes(s.as_bytes()), s.chars().count(), "{s:?}");
        }
    }

    #[test]
    fn test_count_runes_random() {
        let mut rng = random(1);
        for _ in 0..20_000 {
            let s: String = (0..rng(20))
                .map(|_| {
                    loop {
                        if let Some(c) = char::from_u32(rng(0x110000) as u32) {
                            break c;
                        }
                    }
                })
                .collect();
            assert_eq!(count_runes(s.as_bytes()), s.chars().count(), "{s:?}");
        }
        for _ in 0..20_000 {
            let b: Vec<_> = (0..rng(40)).map(|_| rng(256) as u8).collect();
            assert!(count_runes(&b) <= reference_decode(&b).len(), "{b:x?}");
        }
    }

    #[test]
    fn test_to_chars_integrity() {
        let mut rng = random(2);
        let check = |bytes: &[u8], exact: bool| {
            let chars = to_chars(bytes);
            let expected = reference_decode(bytes);
            assert_eq!(chars.len(), expected.len(), "{bytes:x?}");
            for (i, c) in expected.iter().copied().enumerate() {
                assert_eq!(chars.get(i), c, "{bytes:x?} at {i}");
            }
            if exact {
                // Boxed slices have no spare capacity; their allocation is exactly their slice size.
                assert_eq!(
                    std::mem::size_of_val(chars.runes().unwrap()),
                    expected.len() * size_of::<char>()
                );
            }
            assert_eq!(chars.to_bytes(), bytes);
        };
        for _ in 0..5000 {
            let mut s = String::from("ascii");
            s.extend((0..=rng(10)).map(|_| {
                loop {
                    if let Some(c) = char::from_u32(0x80 + rng(0x10ff7f) as u32) {
                        break c;
                    }
                }
            }));
            check(s.as_bytes(), true);
        }
        for _ in 0..5000 {
            let mut bytes: Vec<_> = (0..=rng(40)).map(|_| rng(256) as u8).collect();
            let i = rng(bytes.len());
            bytes[i] |= 0x80;
            check(&bytes, false);
        }
    }

    // The pre-optimization loop is an oracle for the fold and invalid flags,
    // as well as the scalars and malformed-byte advancement.
    fn previous_decode(bytes: &[u8]) -> (Vec<char>, bool, bool) {
        use crate::kernels::{append_widened, ascii_prefix, decode_scalar};
        let mut out = Vec::with_capacity(count_runes(bytes));
        let (mut fold, mut invalid) = (false, false);
        let mut rest = bytes;
        while let Some(&first) = rest.first() {
            if first.is_ascii() {
                let (ascii, tail) = rest.split_at(ascii_prefix(rest));
                append_widened(&mut out, ascii);
                rest = tail;
            } else {
                let (ch, n) = decode_scalar(rest);
                fold |= may_fold_to_ascii(ch);
                invalid |= ch == '\u{fffd}' && n == 1;
                out.push(ch);
                rest = &rest[n..];
            }
        }
        (out, fold, invalid)
    }

    #[test]
    fn decoding_and_fold_hint_match_the_previous_loop() {
        let alphabet = [
            b' ', b'a', 0x80, 0x83, 0x9f, 0xa0, 0xbf, 0xc3, 0xe2, 0xe3, 0xe9, 0xea, 0xed, 0xef,
            0xff,
        ];
        let check = |bytes: &[u8]| {
            assert_eq!(
                decode_runes(bytes, &FOLDABLE, FOLD_LO),
                previous_decode(bytes),
                "{bytes:x?}"
            )
        };
        for len in 0..=4 {
            for mut code in 0..alphabet.len().pow(len) {
                let mut bytes = [0; 4];
                for b in &mut bytes[..len as usize] {
                    *b = alphabet[code % alphabet.len()];
                    code /= alphabet.len();
                }
                check(&bytes[..len as usize]);
            }
        }
        for text in [
            "é東京\u{fffd}",
            "東京Ａａ",
            "かなéASCII",
            "abc\u{2fff}\u{3000}\u{9fff}\u{a000}",
        ] {
            check(text.repeat(17).as_bytes());
        }
    }

    #[test]
    fn test_to_chars_ascii() {
        let chars = to_chars("foobar");
        assert!(chars.is_bytes());
        assert_eq!(chars.to_str(), "foobar");
    }

    #[test]
    fn test_chars_length() {
        let chars = to_chars("\tabc한글  ");
        assert!(!chars.is_bytes());
        assert_eq!(chars.len(), 8);
        assert_eq!(chars.trim_length(), 5);
    }

    #[test]
    fn test_chars_to_string() {
        let text = "\tabc한글  ";
        assert_eq!(to_chars(text).to_str(), text);
    }

    #[test]
    fn leading_and_trailing_whitespace_is_counted_in_runes() {
        for (text, leading, trailing) in [
            ("", 0, 0),
            ("ab", 0, 0),
            ("  a \t ", 2, 3),
            ("\u{3000} \té ", 3, 1),
            (" \u{3000}", 2, 2),
        ] {
            let text = to_chars(text);
            assert_eq!(
                (text.leading_whitespaces(), text.trailing_whitespaces()),
                (leading, trailing),
                "{text:?}"
            );
        }
    }

    #[test]
    fn shared_parts_join_only_when_adjacent_in_one_batch() {
        let block = b"abcdef".to_vec();
        let (arena, other) = (TextArena::new(&block), TextArena::new(&block));
        let text = arena.view(1..6);
        let part = |range| text.shared_part(range).unwrap();
        assert_eq!(part(1..3).to_str(), "cd");
        assert_eq!(part(1..3).ascii_span().unwrap().1, 2..4);
        let (a, b, c) = (part(0..2), part(2..3), part(3..5));
        let joined = Chars::shared_join([&a, &b, &c]).unwrap();
        assert_eq!(joined.ascii_span().unwrap().1, 1..6);
        assert_eq!(Chars::shared_join([&b]).unwrap().to_str(), "d");
        assert!(Chars::shared_join([&a, &c]).is_none());
        assert!(Chars::shared_join([&b, &a]).is_none());
        assert!(Chars::shared_join([&a, &other.view(3..4)]).is_none());
        assert!(Chars::shared_join([&a, &to_chars("d")]).is_none());
        assert!(Chars::shared_join([]).is_none());
        let record = arena.raw(1..6);
        let viewed = record.viewer().unwrap()(1..3).unwrap();
        assert_eq!(viewed.to_str(), "cd");
        assert_eq!(viewed.ascii_span().unwrap().1, 2..4);
        assert!(ByteSlice::from("é".as_bytes()).viewer().is_none());
        assert!(to_chars("abc").shared_part(0..1).is_none());
    }

    #[test]
    fn test_trim_length() {
        for s in [
            "hello",
            "hello ",
            "hello  ",
            " hello",
            "  hello",
            " hello ",
            "  hello  ",
            "h   o",
            "  h   o  ",
        ] {
            assert_eq!(to_chars(s).trim_length(), 5, "{s:?}");
        }
        assert_eq!(to_chars("         ").trim_length(), 0);
    }

    #[test]
    fn test_chars_lines() {
        let chars = to_chars("abcdef\n가나다\n\tdef");
        for (multi, max, cols, sign, tab, n, expected_overflow) in [
            (true, 1, 0, 0, 8, 1, true),
            (true, 2, 0, 0, 8, 2, true),
            (true, 3, 0, 0, 8, 3, false),
            (true, 4, 2, 0, 8, 4, true),
            (true, 5, 2, 0, 8, 5, true),
            (true, 6, 2, 0, 8, 6, true),
            (true, 7, 2, 0, 8, 7, true),
            (true, 8, 2, 0, 8, 8, true),
            (true, 9, 2, 0, 8, 9, false),
            (true, 9, 2, 0, 1, 8, false),
            (true, 100, 3, 1, 1, 8, false),
            (true, 100, 3, 2, 1, 10, false),
            (false, 100, 3, 2, 1, 13, false),
        ] {
            let (lines, overflow) = chars.lines(multi, max, cols, sign, tab, false);
            assert_eq!((lines.len(), overflow), (n, expected_overflow));
        }
    }

    #[test]
    fn test_chars_lines_wrap_word() {
        let (lines, overflow) = to_chars("hello world foo bar").lines(false, 100, 12, 0, 8, true);
        assert_eq!(lines.len(), 2);
        assert!(!overflow);
        assert_eq!(lines[0].iter().collect::<String>(), "hello world ");
        assert_eq!(lines[1].iter().collect::<String>(), "foo bar");
        let (lines, _) = to_chars("abcdefghijklmnop").lines(false, 100, 10, 0, 8, true);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].iter().collect::<String>(), "abcdefghij");
        let (lines, _) = to_chars("hello world").lines(false, 100, 8, 0, 8, false);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].iter().collect::<String>(), "hello wo");
    }

    #[test]
    fn test_chars_size() {
        assert_eq!(size_of::<Chars>(), 3 * size_of::<usize>() + 8);
    }

    #[test]
    fn test_may_fold_flag() {
        for (s, fold) in [
            ("한글/src", false),
            ("漢字", false),
            ("мир", false),
            ("🎉", false),
            ("café", true),
            ("Müller", true),
            ("Å", true),
            ("ｆｕｌｌ", true),
        ] {
            assert_eq!(to_chars(s).may_fold_to_ascii(), fold, "{s:?}");
            assert_eq!(
                runes_to_chars(s.chars().collect::<Vec<_>>()).may_fold_to_ascii(),
                fold,
                "{s:?}"
            );
        }
        let mut chars = to_chars("한글");
        assert!(!chars.may_fold_to_ascii());
        chars.prepend("é");
        assert!(chars.may_fold_to_ascii());
    }

    #[test]
    fn detached_records_keep_only_their_own_bytes() {
        let input = b"first\n\xfflast";
        let arena = TextArena::new(input);
        let record = arena.raw(6..input.len());
        assert_eq!(&*record, b"\xfflast");
        assert_eq!(format!("{record:?}"), "ByteSlice([255, 108, 97, 115, 116])");
        let detached = record.detached();
        assert_eq!(&*detached, &*record);
        assert_eq!(detached.0.arena.as_slice(), b"\xfflast");
        assert!(Arc::ptr_eq(&detached.0.arena, &detached.detached().0.arena));
        assert_eq!(&*arena.raw(6..6), b"");
        assert_eq!(arena.raw(0..5).detached().0.arena.as_slice(), b"first");
    }

    #[test]
    fn raw_span_offsets_reserve_the_owned_record_sentinel() {
        assert_eq!(raw_span_end(u32::MAX as usize - 1), Some(u32::MAX - 1));
        assert_eq!(raw_span_end(u32::MAX as usize), None);
        // Exercise the encoding without allocating an oversized record.
        let owned = ByteSlice(ByteSpan {
            arena: Arc::new(vec![255, 0]),
            start: 0,
            end: u32::MAX,
        });
        assert_eq!(&*owned, b"\xff\0");
    }

    #[test]
    fn detached_ascii_view_keeps_index_and_releases_arena() {
        let arena = TextArena::new(b"first\n last \n");
        let mut view = arena.view(6..12);
        view.index = 42;
        assert_eq!(
            view.ascii_span(),
            Some((b"first\n last \n".as_slice(), 6..12))
        );
        assert_eq!(view.trim_length(), 4);
        let detached = view.detached_copy();
        assert_eq!(detached.ascii_span(), None);
        assert_eq!(detached.bytes(), Some(b" last ".as_slice()));
        assert_eq!(detached.index, 42);
        assert_eq!(detached.trim_length(), 4);
        if let Text::SharedAscii(span) = &view.text {
            assert_eq!(format!("{span:?}"), "ByteSpan([32, 108, 97, 115, 116, 32])");
        } else {
            panic!("expected a shared span");
        }
    }

    #[test]
    fn test_rune_slices_alias_the_text() {
        let chars = to_chars("한글abc");
        let runes = chars.runes().expect("rune mode");
        assert_eq!(runes.as_ptr(), chars.to_runes().as_ptr());
        assert!(!chars.may_fold_to_ascii());
        // Safe Rust requires making a copy before mutation, so it cannot reach Chars.
        let mut copy = chars.to_runes().into_owned();
        copy[0] = 'e';
        assert!(!chars.may_fold_to_ascii());
        assert_eq!(copy.iter().collect::<String>(), "e글abc");
        assert_eq!(chars.to_str(), "한글abc");
    }

    #[test]
    fn wrapped_lines_count_variation_selectors_and_both_crlf_cells() {
        // Go's Chars.Lines counts emoji presentation as two cells, text as one,
        // and each raw control as one cell even when CRLF forms one grapheme.
        for (text, cols, expected) in [
            ("⌚\u{fe0e}x", 2, &["⌚\u{fe0e}x"][..]),
            ("♥\u{fe0f}x", 2, &["♥\u{fe0f}", "x"][..]),
            ("ab\r\nx", 3, &["ab", "\r\nx"][..]),
            ("ab\r\nx", 4, &["ab\r\n", "x"][..]),
        ] {
            let (lines, overflow) = to_chars(text).lines(false, 10, cols, 0, 8, false);
            assert!(!overflow);
            assert_eq!(
                lines
                    .iter()
                    .map(|line| line.iter().collect::<String>())
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn overwide_cluster_wraps_one_scalar_at_a_time_without_losing_any() {
        let text = "👩\u{200d}🔬";
        let (lines, clipped) = to_chars(text).lines(false, 10, 1, 0, 8, false);
        assert!(!clipped);
        assert_eq!(lines[0], ['👩']);
        assert_eq!(lines.concat().into_iter().collect::<String>(), text);
    }

    #[test]
    fn hangul_grapheme_property_distinguishes_trailing_consonants() {
        // LV and LVT have different continuation rules in the grapheme state machine.
        assert_eq!(grapheme_info('가'), (7, 2));
        assert_eq!(grapheme_info('각'), (8, 2));
        assert_eq!(grapheme_info('개'), (7, 2));
        assert_eq!(grapheme_info('객'), (8, 2));
    }

    #[test]
    fn test_chars_lines_graphemes() {
        let (lines, overflow) = to_chars("e\u{301}👍🏽👩‍👩‍👧🇰🇷x").lines(false, 100, 2, 0, 8, false);
        assert!(!overflow);
        assert_eq!(
            lines
                .iter()
                .map(|line| line.iter().collect::<String>())
                .collect::<Vec<_>>(),
            ["e\u{301}", "👍🏽", "👩‍👩‍👧", "🇰🇷", "x"]
        );
    }
}
