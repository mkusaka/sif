//! Width policy for the light renderer and the input parser's graphic predicate.

mod graphic;

pub(crate) use sif_util::width::{decode, rune_width, truncate_bytes as truncate};

pub(crate) fn is_graphic(c: char) -> bool {
    crate::kernels::graphic_member(graphic::GRAPHIC, u32::from(c))
}

