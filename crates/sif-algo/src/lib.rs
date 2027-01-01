//! Native fuzzy and exact matching algorithms.

pub mod algo;
pub mod indexbyte2;
mod kernels;
pub mod normalize;
mod runeindex;
mod unicode;

pub use algo::*;
pub use normalize::{normalize_rune, normalize_runes};
pub use unicode::to_lower;
