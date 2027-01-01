//! Width policy for the light renderer and the input parser's graphic predicate.

mod graphic;

pub(crate) use sif_util::width::decode;
use sif_util::width::{self, AmbiguousWidth};

pub(crate) fn is_graphic(c: char) -> bool {
    let c = u32::from(c);
    let ranges = graphic::GRAPHIC;
    let i = ranges.partition_point(|&(_, end)| end < c);
    ranges.get(i).is_some_and(|&(start, _)| start <= c)
}

pub(crate) fn rune_width(c: char) -> i32 {
    width::rune_width(c, AmbiguousWidth::Narrow)
}

pub(crate) fn graphemes(bytes: &[u8]) -> impl Iterator<Item = (&[u8], i32)> {
    width::graphemes(bytes, AmbiguousWidth::Narrow)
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
