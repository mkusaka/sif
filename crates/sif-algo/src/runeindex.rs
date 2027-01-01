//! Portable scans of immutable Rust scalar slices.

fn ascii_pair(case_sensitive: bool, b: u8) -> (char, char) {
    let upper = if !case_sensitive && b.is_ascii_lowercase() {
        b.to_ascii_uppercase()
    } else {
        b
    };
    (char::from(b), char::from(upper))
}

#[inline]
pub(crate) fn index_ascii_rune(
    s: &[char],
    case_sensitive: bool,
    b: u8,
    from: usize,
) -> Option<usize> {
    let (lower, upper) = ascii_pair(case_sensitive, b);
    s.get(from..)?
        .iter()
        .position(|&c| c == lower || c == upper)
        .map(|i| from + i)
}

#[inline]
pub(crate) fn last_index_ascii_rune(
    s: &[char],
    case_sensitive: bool,
    b: u8,
    from: usize,
) -> Option<usize> {
    let (lower, upper) = ascii_pair(case_sensitive, b);
    s.get(from..)?
        .iter()
        .rposition(|&c| c == lower || c == upper)
        .map(|i| from + i)
}

#[inline]
pub(crate) fn index_rune(s: &[char], needle: char, from: usize) -> Option<usize> {
    s.get(from..)?
        .iter()
        .position(|&c| c == needle)
        .map(|i| from + i)
}

#[inline]
pub(crate) fn last_index_rune(s: &[char], needle: char, from: usize) -> Option<usize> {
    s.get(from..)?
        .iter()
        .rposition(|&c| c == needle)
        .map(|i| from + i)
}
