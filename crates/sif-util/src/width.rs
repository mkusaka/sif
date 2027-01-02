//! Unicode 15.0 grapheme segmentation and monospace widths from uniseg v0.4.7.
//!
//! The grapheme rules, width policy and generated property data are derived from
//! github.com/rivo/uniseg (MIT), copyright (c) 2019 Oliver Kuederle.
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.

mod tables;

pub(crate) use crate::kernels::Cluster;
#[cfg(test)]
use crate::kernels::width_run;
use crate::kernels::{
    byte_cluster, classify, cluster_start, decode_scalar, rune_cluster_tail, sum_cluster_widths,
    width_prefix,
};

/// The width assigned to East Asian Ambiguous characters. Set `Wide` for fzf's
/// `--ambidouble`. Other widths and segmentation do not depend on this choice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum AmbiguousWidth {
    #[default]
    Narrow = 1,
    Wide = 2,
}

#[cfg(test)]
#[test]
fn packed_width_run_boundaries() {
    let runs = tables::RUNS;
    assert_eq!(runs[0] >> 7, 128);
    for (i, pair) in runs.windows(2).enumerate() {
        let (start, next) = (pair[0] >> 7, pair[1] >> 7);
        assert!(start < next);
        assert_eq!(width_run(runs, start), i);
        assert_eq!(width_run(runs, next - 1), i);
    }
    assert_eq!(width_run(runs, 0x10ffff), runs.len() - 1);
}

#[cfg(test)]
#[test]
fn byte_and_scalar_clusters_pair_controls_and_indicators_and_keep_wide_marks() {
    // GB3, GB12/13, the two wide dashes, and a chain of spacing marks.
    let text = "\r\n🇦🇧🇨\u{2e3a}\u{2e3b}a\u{0903}\u{0903}\u{0903}";
    let expected = [(2, 0), (2, 2), (1, 2), (1, 3), (1, 4), (4, 4)];
    let runes: Vec<_> = text.chars().collect();
    let mut rest = runes.as_slice();
    let mut cluster = Cluster::new(rest[0], AmbiguousWidth::Narrow);
    for ((bytes, w), (len, width)) in
        graphemes(text.as_bytes(), AmbiguousWidth::Narrow).zip(expected)
    {
        let (end, cells, next) = cluster.tail(&rest[1..], AmbiguousWidth::Narrow);
        assert_eq!((end + 1, cells), (len, width));
        assert_eq!(str::from_utf8(bytes).unwrap().chars().count(), len);
        assert_eq!(w, width);
        cluster = next;
        rest = &rest[end + 1..];
    }
    assert!(rest.is_empty());
    assert_eq!(string_width(text, AmbiguousWidth::Narrow), 15);
    assert_eq!(crate::util::string_width(text), 17);
    assert_eq!(rune_width('·', AmbiguousWidth::Wide), 2);
}

/// Width of an isolated scalar, ignoring its grapheme context.
pub fn rune_width(ch: char, ambiguous: AmbiguousWidth) -> i32 {
    classify(tables::RUNS, ch, ambiguous as i32).1
}

/// Decode one scalar, consuming exactly one byte on error (like Go's
/// `utf8.DecodeRune`). Empty input returns the replacement character and zero.
#[inline]
pub fn decode(input: &[u8]) -> (char, usize) {
    decode_scalar(input)
}

impl Cluster {
    #[inline]
    pub(crate) fn new(ch: char, ambiguous: AmbiguousWidth) -> Self {
        cluster_start(tables::RUNS, ch, ambiguous as i32)
    }

    /// Complete this cluster and retain the lookahead for the next call.
    #[inline]
    pub(crate) fn tail(self, input: &[char], ambiguous: AmbiguousWidth) -> (usize, i32, Self) {
        rune_cluster_tail(tables::RUNS, input, self, ambiguous as i32)
    }
}

/// Extract one grapheme cluster: `(cluster, rest, monospace_width)`. Call again
/// with `rest` for the next cluster. Wrapping needs no word/line-break state:
/// fzf wraps only at grapheme boundaries. Invalid bytes remain in the slices.
pub fn step(input: &[u8], ambiguous: AmbiguousWidth) -> Option<(&[u8], &[u8], i32)> {
    let (end, width) = byte_cluster(tables::RUNS, input, ambiguous as i32)?;
    let (cluster, rest) = input.split_at(end);
    Some((cluster, rest, width))
}

/// Iterate over raw grapheme slices and their uniseg widths.
pub fn graphemes(input: &[u8], ambiguous: AmbiguousWidth) -> impl Iterator<Item = (&[u8], i32)> {
    let mut rest = input;
    std::iter::from_fn(move || {
        let (cluster, next, width) = step(rest, ambiguous)?;
        rest = next;
        Some((cluster, width))
    })
}

/// Return the longest fitting cluster-aligned byte prefix. Each CR or LF
/// occupies one column, including both bytes in a CRLF cluster.
#[inline]
pub fn truncate_bytes(input: &[u8], limit: i32, ambiguous: AmbiguousWidth) -> (&[u8], i32) {
    let (end, width, _) = width_prefix(input, limit, (), |text, _, ()| {
        let (cluster, rest, w) = step(text, ambiguous)?;
        let width = w + cluster
            .iter()
            .filter(|&&b| matches!(b, b'\r' | b'\n'))
            .count() as i32;
        Some((rest, width, ()))
    });
    (&input[..end], width)
}

/// Raw uniseg width (CR, LF and tab take zero columns).
pub fn string_width(input: impl AsRef<[u8]>, ambiguous: AmbiguousWidth) -> i32 {
    string_width_mode(input.as_ref(), ambiguous, false)
}

#[inline]
pub(crate) fn string_width_mode(input: &[u8], ambiguous: AmbiguousWidth, newlines: bool) -> i32 {
    sum_cluster_widths(tables::RUNS, input, ambiguous as i32, newlines)
}
