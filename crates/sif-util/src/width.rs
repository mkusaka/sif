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

use crate::kernels::{decode_scalar, width_prefix, width_run};

/// The width assigned to East Asian Ambiguous characters. Set `Wide` for fzf's
/// `--ambidouble`. Other widths and segmentation do not depend on this choice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum AmbiguousWidth {
    #[default]
    Narrow = 1,
    Wide = 2,
}

#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
enum Prop {
    Any,
    Prepend,
    Cr,
    Lf,
    Control,
    Extend,
    RegionalIndicator,
    SpacingMark,
    L,
    V,
    T,
    Lv,
    Lvt,
    Zwj,
    ExtendedPictographic,
}

impl Prop {
    const ALL: [Self; 15] = {
        use Prop::*;
        [
            Any,
            Prepend,
            Cr,
            Lf,
            Control,
            Extend,
            RegionalIndicator,
            SpacingMark,
            L,
            V,
            T,
            Lv,
            Lvt,
            Zwj,
            ExtendedPictographic,
        ]
    };

    fn for_char(c: char, ambiguous: AmbiguousWidth) -> (Self, i32) {
        let cp = u32::from(c);
        if cp < 128 {
            return match c {
                '\r' => (Self::Cr, 0),
                '\n' => (Self::Lf, 0),
                '\0'..='\x1f' | '\x7f' => (Self::Control, 0),
                _ => (Self::Any, 1),
            };
        }
        if (0xac00..=0xd7a3).contains(&cp) {
            let prop = if (cp - 0xac00).is_multiple_of(28) {
                Self::Lv
            } else {
                Self::Lvt
            };
            return (prop, 2);
        }
        let run = width_run(tables::RUNS, cp);
        let packed = tables::RUNS[run] as u8 & 0x7f;
        let width = packed & 7;
        let width = if width == 5 { ambiguous as u8 } else { width };
        (Self::ALL[usize::from(packed >> 3)], i32::from(width))
    }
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

/// Width of an isolated scalar, ignoring its grapheme context.
pub fn rune_width(ch: char, ambiguous: AmbiguousWidth) -> i32 {
    Prop::for_char(ch, ambiguous).1
}

/// Decode one scalar, consuming exactly one byte on error (like Go's
/// `utf8.DecodeRune`). Empty input returns the replacement character and zero.
#[inline]
pub fn decode(input: &[u8]) -> (char, usize) {
    decode_scalar(input)
}

#[derive(Clone, Copy)]
enum State {
    Any,
    Cr,
    ControlLf,
    L,
    LvV,
    LvtT,
    Prepend,
    Pictographic,
    PictographicZwj,
    RiOdd,
    RiEven,
}

impl State {
    fn initial(prop: Prop) -> Self {
        use State::*;
        match prop {
            Prop::Cr => Cr,
            Prop::Control | Prop::Lf => ControlLf,
            Prop::L => L,
            Prop::Lv | Prop::V => LvV,
            Prop::Lvt | Prop::T => LvtT,
            Prop::Prepend => Prepend,
            Prop::ExtendedPictographic => Pictographic,
            Prop::RegionalIndicator => RiOdd,
            _ => Any,
        }
    }

    /// Returns the next state within this cluster; `None` is a boundary.
    fn extend(self, prop: Prop) -> Option<Self> {
        use State::*;
        Some(match (self, prop) {
            (Cr, Prop::Lf) => ControlLf, // GB3
            (Cr | ControlLf, _) | (_, Prop::Cr | Prop::Lf | Prop::Control) => return None, // GB4/5
            (L, Prop::L) => L,           // GB6
            (L, Prop::V | Prop::Lv) | (LvV, Prop::V) => LvV, // GB6/7
            (L, Prop::Lvt) | (LvV | LvtT, Prop::T) => LvtT, // GB6/7/8
            (Pictographic, Prop::Extend) => Pictographic, // GB11
            (Pictographic, Prop::Zwj) => PictographicZwj, // GB11
            (_, Prop::Extend | Prop::Zwj | Prop::SpacingMark) => Any, // GB9/9a
            (Prepend, p) => Self::initial(p), // GB9b
            (PictographicZwj, Prop::ExtendedPictographic) => Pictographic, // GB11
            (RiOdd, Prop::RegionalIndicator) => RiEven, // GB12/13
            _ => return None,            // GB999
        })
    }
}

/// Shared cluster state for bytes and already-decoded scalars.
pub(crate) struct Cluster {
    first: Prop,
    state: State,
    pub(crate) width: i32,
}

impl Cluster {
    pub(crate) fn new(ch: char, ambiguous: AmbiguousWidth) -> Self {
        let (first, width) = Prop::for_char(ch, ambiguous);
        Self {
            first,
            state: State::initial(first),
            width,
        }
    }

    /// Update this cluster, or replace it with the start of the next cluster.
    /// Returns the completed cluster's width on a boundary.
    pub(crate) fn push(&mut self, ch: char, ambiguous: AmbiguousWidth) -> Option<i32> {
        let (prop, width) = Prop::for_char(ch, ambiguous);
        let Some(state) = self.state.extend(prop) else {
            let completed = self.width;
            *self = Self {
                first: prop,
                state: State::initial(prop),
                width,
            };
            return Some(completed);
        };
        self.state = state;
        match self.first {
            Prop::ExtendedPictographic => match ch {
                '\u{fe0e}' => self.width = 1,
                '\u{fe0f}' => self.width = 2,
                _ => (),
            },
            Prop::RegionalIndicator | Prop::L => (),
            _ => self.width += width,
        }
        None
    }
}

/// Extract one grapheme cluster: `(cluster, rest, monospace_width)`. Call again
/// with `rest` for the next cluster. Wrapping needs no word/line-break state:
/// fzf wraps only at grapheme boundaries. Invalid bytes remain in the slices.
pub fn step(input: &[u8], ambiguous: AmbiguousWidth) -> Option<(&[u8], &[u8], i32)> {
    let (&first, rest) = input.split_first()?;
    if first.is_ascii() && rest.first().is_none_or(u8::is_ascii) {
        if first == b'\r' && rest.first() == Some(&b'\n') {
            return Some((&input[..2], &input[2..], 0));
        }
        return Some((&input[..1], rest, i32::from(!first.is_ascii_control())));
    }
    let (ch, mut end) = decode(input);
    let mut cluster = Cluster::new(ch, ambiguous);
    while end < input.len() {
        let (ch, len) = decode(&input[end..]);
        if let Some(width) = cluster.push(ch, ambiguous) {
            return Some((&input[..end], &input[end..], width));
        }
        end += len;
    }
    Some((input, &[], cluster.width))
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
    let (end, width, _) = width_prefix(input, limit, (), |text, start, _, ()| {
        let (cluster, _, w) = step(&text[start..], ambiguous).expect("nonempty suffix");
        let width = w + cluster
            .iter()
            .filter(|&&b| matches!(b, b'\r' | b'\n'))
            .count() as i32;
        (cluster.len(), width, ())
    });
    (&input[..end], width)
}

/// Raw uniseg width (CR, LF and tab take zero columns).
pub fn string_width(input: impl AsRef<[u8]>, ambiguous: AmbiguousWidth) -> i32 {
    let input = input.as_ref();
    if input.is_ascii() {
        return input.iter().filter(|b| !b.is_ascii_control()).count() as i32;
    }
    graphemes(input, ambiguous).map(|(_, width)| width).sum()
}
