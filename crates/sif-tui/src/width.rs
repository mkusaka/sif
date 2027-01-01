//! Width adapter. Keep the layout code independent of the uniseg implementation.
//! Switch `rune_width`, `graphemes`, and `truncate` to `sif_util::width` when it
//! is integrated. `decode` and `is_graphic` also support the byte input parser.

mod tables;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Property {
    Any,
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
    Prepend,
}

use Property::*;

fn property(c: char) -> Property {
    let c = c as u32;
    if (32..127).contains(&c) {
        return Any;
    }
    if (0xac00..=0xd7a3).contains(&c) {
        return if (c - 0xac00).is_multiple_of(28) {
            Lv
        } else {
            Lvt
        };
    }
    let i = tables::GRAPHEME.partition_point(|&(_, end, _)| end < c);
    tables::GRAPHEME
        .get(i)
        .filter(|&&(start, _, _)| start <= c)
        .map_or(Any, |&(_, _, p)| p)
}

fn in_ranges(c: char, rs: &[(u32, u32)]) -> bool {
    let c = c as u32;
    let i = rs.partition_point(|&(_, end)| end < c);
    rs.get(i).is_some_and(|&(start, _)| start <= c)
}

pub(crate) fn is_graphic(c: char) -> bool {
    in_ranges(c, tables::GRAPHIC)
}

pub(crate) fn rune_width(c: char) -> i32 {
    char_width(c, property(c))
}

fn char_width(c: char, prop: Property) -> i32 {
    match prop {
        Control | Cr | Lf | Extend | Zwj => 0,
        RegionalIndicator => 2,
        ExtendedPictographic => 1 + i32::from(in_ranges(c, tables::EMOJI)),
        _ => match c {
            '\u{2e3a}' => 3,
            '\u{2e3b}' => 4,
            _ if c.is_ascii() => 1,
            _ => 1 + i32::from(in_ranges(c, tables::WIDE)),
        },
    }
}

/// Decode one Go rune, consuming exactly one byte on malformed UTF-8.
pub(crate) fn decode(bytes: &[u8]) -> (char, usize) {
    let Some(&b) = bytes.first() else {
        return ('\u{fffd}', 0);
    };
    let n = match b {
        0..=0x7f => return (char::from(b), 1),
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return ('\u{fffd}', 1),
    };
    if let Some(c) = bytes
        .get(..n)
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|s| s.chars().next())
    {
        (c, n)
    } else {
        ('\u{fffd}', 1)
    }
}

pub(crate) fn graphemes(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], i32)> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let (c, mut n) = decode(bytes);
        let first = property(c);
        let mut prev = first;
        let mut ep_extend = first == ExtendedPictographic;
        let mut ep_zwj = false;
        let mut ri_odd = first == RegionalIndicator;
        let mut width = char_width(c, first);
        while n < bytes.len() {
            let (c, len) = decode(&bytes[n..]);
            let next = property(c);
            let joins = match (prev, next) {
                (Cr, Lf) => true,
                (Cr | Lf | Control, _) | (_, Cr | Lf | Control) => false,
                (L, L | V | Lv | Lvt) | (Lv | V, V | T) | (Lvt | T, T) => true,
                (_, Extend | Zwj | SpacingMark) | (Prepend, _) => true,
                (_, ExtendedPictographic) if ep_zwj => true,
                (RegionalIndicator, RegionalIndicator) => ri_odd,
                _ => false,
            };
            if !joins {
                break;
            }
            ep_zwj = ep_extend && next == Zwj;
            ep_extend = next == ExtendedPictographic || (ep_extend && next == Extend);
            ri_odd = next == RegionalIndicator && !ri_odd;
            prev = next;
            if first == ExtendedPictographic {
                match c {
                    '\u{fe0e}' => width = 1,
                    '\u{fe0f}' => width = 2,
                    _ => {}
                }
            } else if !matches!(first, RegionalIndicator | L) {
                width += char_width(c, next);
            }
            n += len;
        }
        let (cluster, rest) = bytes.split_at(n);
        bytes = rest;
        Some((cluster, width))
    })
}

pub(crate) fn truncate(text: &[u8], limit: i32) -> (&[u8], i32) {
    let (mut end, mut width) = (0, 0);
    for (cluster, w) in graphemes(text) {
        let w = w + cluster
            .iter()
            .filter(|&&b| matches!(b, b'\r' | b'\n'))
            .count() as i32;
        if width + w > limit {
            break;
        }
        width += w;
        end += cluster.len();
    }
    (&text[..end], width)
}
