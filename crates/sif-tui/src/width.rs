//! Width policy for the light renderer and the input parser's graphic predicate.

mod graphic;

use sif_util::width::{AmbiguousWidth, graphemes};
pub(crate) use sif_util::width::{decode, rune_width};

pub(crate) fn is_graphic(c: char) -> bool {
    let c = u32::from(c);
    let ranges = graphic::GRAPHIC;
    let i = ranges.partition_point(|&(_, end)| end < c);
    ranges.get(i).is_some_and(|&(start, _)| start <= c)
}

pub(crate) fn truncate(text: &[u8], limit: i32, ambiguous: AmbiguousWidth) -> (&[u8], i32) {
    let (mut end, mut width) = (0, 0);
    for (cluster, w) in graphemes(text, ambiguous) {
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
