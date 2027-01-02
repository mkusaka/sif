mod lowercase;

use crate::{
    kernels::{self, repeat_division, tab_width},
    width::{AmbiguousWidth, Cluster, decode, graphemes},
};

/// Width with CR and LF each taking one column.
pub fn string_width(input: impl AsRef<[u8]>) -> i32 {
    string_width_with(input, AmbiguousWidth::Narrow)
}

pub fn string_width_with(input: impl AsRef<[u8]>, ambiguous: AmbiguousWidth) -> i32 {
    let input = input.as_ref();
    if input.is_ascii() {
        return input
            .iter()
            .filter(|&&b| !b.is_ascii_control() || matches!(b, b'\r' | b'\n'))
            .count() as i32;
    }
    graphemes(input, ambiguous)
        .map(|(cluster, width)| newline_width(cluster, width))
        .sum()
}

fn newline_width(cluster: &[u8], width: i32) -> i32 {
    match cluster {
        b"\r\n" => 2,
        b"\r" | b"\n" => 1,
        _ => width,
    }
}

/// Width including tabs, and the scalar index of the first cluster over the
/// limit, if any. The returned width includes that overflowing cluster.
pub fn runes_width(
    runes: &[char],
    prefix_width: i32,
    tabstop: i32,
    limit: i32,
) -> (i32, Option<usize>) {
    runes_width_with(runes, prefix_width, tabstop, limit, AmbiguousWidth::Narrow)
}

pub fn runes_width_with(
    runes: &[char],
    prefix_width: i32,
    tabstop: i32,
    limit: i32,
    ambiguous: AmbiguousWidth,
) -> (i32, Option<usize>) {
    let Some(&first) = runes.first() else {
        return (0, None);
    };
    let mut cluster = Cluster::new(first, ambiguous);
    let mut start = 0;
    let mut width = 0;
    for (end, &ch) in runes.iter().enumerate().skip(1) {
        if let Some(w) = cluster.push(ch, ambiguous) {
            width += match &runes[start..end] {
                ['\t'] => tab_width(width, prefix_width, tabstop),
                ['\r', '\n'] => 2,
                ['\r' | '\n'] => 1,
                _ => w,
            };
            if width > limit {
                return (width, Some(start));
            }
            start = end;
        }
    }
    width += match &runes[start..] {
        ['\t'] => tab_width(width, prefix_width, tabstop),
        ['\r', '\n'] => 2,
        ['\r' | '\n'] => 1,
        _ => cluster.width,
    };
    (width, (width > limit).then_some(start))
}

/// Like [`runes_width`], but on UTF-8 bytes. Invalid UTF-8 counts as one
/// replacement scalar per invalid byte.
pub fn strings_width(
    input: impl AsRef<[u8]>,
    prefix_width: i32,
    tabstop: i32,
    limit: i32,
) -> (i32, Option<usize>) {
    strings_width_with(input, prefix_width, tabstop, limit, AmbiguousWidth::Narrow)
}

pub fn strings_width_with(
    input: impl AsRef<[u8]>,
    prefix_width: i32,
    tabstop: i32,
    limit: i32,
    ambiguous: AmbiguousWidth,
) -> (i32, Option<usize>) {
    let mut width = 0;
    let mut idx = 0;
    for (cluster, w) in graphemes(input.as_ref(), ambiguous) {
        width += if cluster == b"\t" {
            tab_width(width, prefix_width, tabstop)
        } else {
            newline_width(cluster, w)
        };
        if width > limit {
            return (width, Some(idx));
        }
        idx += scalars(cluster).count();
    }
    (width, None)
}

fn scalars(mut input: &[u8]) -> impl Iterator<Item = char> + '_ {
    std::iter::from_fn(move || {
        if input.is_empty() {
            return None;
        }
        let (ch, len) = decode(input);
        input = &input[len..];
        Some(ch)
    })
}

/// Truncate at a grapheme boundary and return the selected scalars and width.
pub fn truncate(input: impl AsRef<[u8]>, limit: i32) -> (Vec<char>, i32) {
    truncate_with(input, limit, AmbiguousWidth::Narrow)
}

pub fn truncate_with(
    input: impl AsRef<[u8]>,
    limit: i32,
    ambiguous: AmbiguousWidth,
) -> (Vec<char>, i32) {
    let input = input.as_ref();
    let mut width = 0;
    let mut end = 0;
    for (cluster, w) in graphemes(input, ambiguous) {
        let w = newline_width(cluster, w);
        if width + w > limit {
            break;
        }
        width += w;
        end += cluster.len();
    }
    (scalars(&input[..end]).collect(), width)
}

/// Ordering operations for [`constrain`]. Float implementations propagate
/// NaNs and distinguish signed zero, like Go's built-in min and max.
pub trait ConstrainValue: Sized {
    fn min_value(self, other: Self) -> Self;
    fn max_value(self, other: Self) -> Self;

    #[doc(hidden)]
    #[inline]
    fn constrained(self, minimum: Self, maximum: Self) -> Self {
        self.min_value(maximum).max_value(minimum)
    }
}

macro_rules! integer_values {
    ($($t:ty => $kernel:ident),* $(,)?) => {$ (
        impl ConstrainValue for $t {
            fn min_value(self, other: Self) -> Self { Ord::min(self, other) }
            fn max_value(self, other: Self) -> Self { Ord::max(self, other) }
            #[inline]
            fn constrained(self, minimum: Self, maximum: Self) -> Self {
                kernels::$kernel(self, minimum, maximum)
            }
        }
    )* };
}
integer_values!(
    i8 => constrain_i8, i16 => constrain_i16, i32 => constrain_i32,
    i64 => constrain_i64, i128 => constrain_i128, isize => constrain_isize,
    u8 => constrain_u8, u16 => constrain_u16, u32 => constrain_u32,
    u64 => constrain_u64, u128 => constrain_u128, usize => constrain_usize,
);

macro_rules! ordered_values {
    ($($t:ty),* $(,)?) => {$ (
        impl ConstrainValue for $t {
            fn min_value(self, other: Self) -> Self { Ord::min(self, other) }
            fn max_value(self, other: Self) -> Self { Ord::max(self, other) }
        }
    )* };
}
ordered_values!(char, &str, String, std::time::Duration);

macro_rules! float_values {
    ($($t:ty),* $(,)?) => {$ (
        impl ConstrainValue for $t {
            fn min_value(self, other: Self) -> Self {
                if self.is_nan() || (!other.is_nan() && self.total_cmp(&other).is_le()) { self } else { other }
            }
            fn max_value(self, other: Self) -> Self {
                if self.is_nan() || (!other.is_nan() && self.total_cmp(&other).is_ge()) { self } else { other }
            }
        }
    )* };
}
float_values!(f32, f64);

pub fn constrain<T: ConstrainValue>(val: T, minimum: T, maximum: T) -> T {
    val.constrained(minimum, maximum)
}

pub fn as_uint16(val: i32) -> u16 {
    crate::kernels::score_as_u16(val)
}

pub fn is_tty(file: &impl std::io::IsTerminal) -> bool {
    file.is_terminal()
}

/// Repeat a string of the supplied display width without splitting the final
/// grapheme cluster. As in Go, `length` must not be zero.
pub fn repeat_to_fill(input: &str, length: i32, limit: i32) -> String {
    repeat_to_fill_with(input, length, limit, AmbiguousWidth::Narrow)
}

pub fn repeat_to_fill_with(
    input: &str,
    length: i32,
    limit: i32,
    ambiguous: AmbiguousWidth,
) -> String {
    let (times, mut rest) = repeat_division(length, limit);
    let times = usize::try_from(times).expect("negative repeat count");
    let mut output = input.repeat(times);
    if rest > 0 {
        let mut end = 0;
        for (cluster, width) in graphemes(input.as_bytes(), ambiguous) {
            if i64::from(width) > rest {
                break;
            }
            rest -= i64::from(width);
            end += cluster.len();
            if rest == 0 {
                break;
            }
        }
        output.push_str(&input[..end]);
    }
    output
}

pub fn to_kebab_case(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for (index, ch) in input.char_indices() {
        if index > 0 && ch.is_ascii_uppercase() {
            output.push('-');
        }
        // Go uses simple lowercase, not contextual or multi-scalar mapping.
        output.push(simple_lowercase(ch));
    }
    output
}

fn simple_lowercase(ch: char) -> char {
    if ch.is_ascii() {
        return ch.to_ascii_lowercase();
    }
    let cp = u32::from(ch);
    let ranges = lowercase::RANGES;
    if let Some(index) = kernels::lowercase_range(ranges, cp) {
        let (start, _, stride, delta) = ranges[index];
        if (cp - start).is_multiple_of(stride) {
            return char::from_u32((cp as i32 + delta) as u32).unwrap();
        }
    }
    ch
}

#[cfg(test)]
#[test]
fn lowercase_range_boundaries() {
    let ranges = lowercase::RANGES;
    assert_eq!(kernels::lowercase_range(&[], 0), None);
    let mut next = 0;
    for (i, &(start, end, _, _)) in ranges.iter().enumerate() {
        assert!(next <= start && start <= end);
        if next < start {
            assert_eq!(kernels::lowercase_range(ranges, next), None);
            assert_eq!(kernels::lowercase_range(ranges, start - 1), None);
        }
        assert_eq!(kernels::lowercase_range(ranges, start), Some(i));
        assert_eq!(kernels::lowercase_range(ranges, end), Some(i));
        next = end + 1;
    }
    assert_eq!(kernels::lowercase_range(ranges, next), None);
}

#[cfg(test)]
#[test]
fn tab_and_repeat_arithmetic_boundaries() {
    assert_eq!(tab_width(1, 7, 8), 8);
    assert_eq!(tab_width(0, 7, 8), 1);
    assert_eq!(tab_width(0, i32::MAX, i32::MAX), i32::MAX);
    assert_eq!(repeat_division(-1, i32::MIN), (1i64 << 31, 0));
    assert_eq!(repeat_division(7, -19), (-2, -5));
    assert_eq!(repeat_division(-7, 19), (-2, 5));
    assert_eq!(repeat_division(-7, -19), (2, -5));
    assert_eq!(repeat_division(7, 19), (2, 5));
}

#[cfg(test)]
#[test]
fn simple_lowercase_table_matches_go_15() {
    // Regenerate with: go run verification/go-unicode/main.go
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for ch in (0..=0x10ffff).filter_map(char::from_u32) {
        hash = (hash ^ u64::from(simple_lowercase(ch))).wrapping_mul(0x0100_0000_01b3);
    }
    assert_eq!(hash, 0x6cb4_860d_cb97_926d);
}

/// Compare dotted decimal fields as Go `int`s. Invalid/missing fields are zero.
pub fn compare_versions(v1: &str, v2: &str) -> i32 {
    let mut a = v1.split('.');
    let mut b = v2.split('.');
    let number = |part: Option<&str>| part.and_then(|s| s.parse::<isize>().ok()).unwrap_or(0);
    loop {
        let (x, y) = (a.next(), b.next());
        if x.is_none() && y.is_none() {
            return 0;
        }
        match number(x).cmp(&number(y)) {
            std::cmp::Ordering::Less => return -1,
            std::cmp::Ordering::Greater => return 1,
            std::cmp::Ordering::Equal => (),
        }
    }
}
