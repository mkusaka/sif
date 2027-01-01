//! Search for either byte, with memchr's architecture-specific acceleration.

#[inline]
pub fn index_byte_two(s: &[u8], b1: u8, b2: u8) -> Option<usize> {
    memchr::memchr2(b1, b2, s)
}

#[inline]
pub fn last_index_byte_two(s: &[u8], b1: u8, b2: u8) -> Option<usize> {
    memchr::memrchr2(b1, b2, s)
}

#[cfg(test)]
#[path = "indexbyte2_tests.rs"]
mod tests;
