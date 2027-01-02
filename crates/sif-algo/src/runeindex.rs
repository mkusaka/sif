//! Portable scans of immutable Rust scalar slices.

pub(crate) use crate::kernels::text::{
    index_ascii_rune, index_rune, last_index_ascii_rune, last_index_rune,
};
