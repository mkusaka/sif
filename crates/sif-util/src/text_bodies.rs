use super::continuation_bits;

verified_kernel! {
    #[inline]
    fn count_runes(bytes: &[u8]) -> [count: usize]
    requires []
    ensures [
        count == crate::lemmas_ptext::start_count(bytes@, bytes.len() as int),
        vstd::utf8::valid_utf8(bytes@) ==> count == vstd::utf8::decode_utf8(bytes@).len(),
    ] {
        let (chunks, remainder) = bytes.as_chunks::<8>();
        let mut count = 0;
        verified_for!(chunk in chunks.iter(), seen, invariant [
            seen.seq().len() == chunks.len(),
            8 * chunks.len() + remainder.len() == bytes.len(),
            forall|j: int| 0 <= j < chunks.len() ==> *(#[trigger] seen.seq()[j]) == chunks@[j],
            forall|j: int| 0 <= j < chunks.len() ==> (#[trigger] chunks@[j])@ == bytes@.subrange(8*j, 8*j + 8),
            count <= 8 * seen.index@,
            count == crate::lemmas_ptext::start_count(bytes@, 8 * seen.index@),
        ] {
            let word = u64::from_le_bytes(*chunk);
            let mask = continuation_bits(word);
            let trailing = mask.count_ones() as usize;
            kernel_proof! {
                use crate::lemmas_ptext::{chunk_count, popcount_chunk};
                assert(*chunk == chunks@[seen.index@]);
                popcount_chunk(chunk@, word, mask);
                chunk_count(bytes@, chunk@, 8 * seen.index@, 8);
            }
            // Invalid UTF-8 can undercount; this counts non-continuation bytes.
            count += 8 - trailing;
        });
        verified_for!(b in remainder.iter(), seen, invariant [
            seen.seq().len() == remainder.len(),
            8 * chunks.len() + remainder.len() == bytes.len(),
            remainder@ == bytes@.subrange(8 * chunks.len(), bytes.len() as int),
            forall|j: int| 0 <= j < remainder.len() ==> *(#[trigger] seen.seq()[j]) == remainder@[j],
            count <= 8 * chunks.len() + seen.index@,
            count == crate::lemmas_ptext::start_count(bytes@, 8 * chunks.len() + seen.index@),
        ] {
            kernel_proof! {
                assert(*b == bytes@[8 * chunks.len() + seen.index@]);
                assert((*b & 0xc0u8 != 0x80u8) == (*b < 0x80 || *b >= 0xc0)) by (bit_vector);
            }
            count += (b & 0xc0 != 0x80) as usize;
        });
        kernel_proof! {
            if vstd::utf8::valid_utf8(bytes@) {
                crate::lemmas_ptext::valid_rune_count(bytes@);
            }
        }
        count
    }
}

macro_rules! space_scans {
    ($leading:ident, $trailing:ident, $ty:ty $(, $cast:tt)*) => {
        verified_kernel! {
            #[inline]
            fn $leading(text: &[$ty]) -> [n: usize]
            requires []
            ensures [
                n <= text.len(),
                forall|j: int| 0 <= j < n ==> vstd::std_specs::char::is_white_space((#[trigger] text[j]) as char),
                n < text.len() ==> !vstd::std_specs::char::is_white_space(text[n as int] as char),
            ] {
                let mut n = 0;
                verified_for!(c in text.iter(), seen, invariant [
                    n == seen.index@,
                    forall|j: int| 0 <= j < n ==>
                        vstd::std_specs::char::is_white_space((#[trigger] text@[j]) as char),
                ] {
                    kernel_proof! { assert(*c == text@[n as int]); }
                    if !(*c $($cast)*).is_whitespace() {
                        return n;
                    }
                    n += 1;
                });
                n
            }
        }

        verified_kernel! {
            #[inline]
            fn $trailing(text: &[$ty]) -> [n: usize]
            requires []
            ensures [
                n <= text.len(),
                forall|j: int| text.len() - n <= j < text.len() ==>
                    vstd::std_specs::char::is_white_space((#[trigger] text[j]) as char),
                n < text.len() ==> !vstd::std_specs::char::is_white_space(text[text.len() - n - 1] as char),
            ] {
                let mut n = 0;
                verified_for!(c in text.iter().rev(), seen, invariant [
                    n == seen.index@,
                    forall|j: int| text.len() - n <= j < text.len() ==>
                        vstd::std_specs::char::is_white_space((#[trigger] text@[j]) as char),
                ] {
                    kernel_proof! { assert(*c == text@[text.len() - n - 1]); }
                    if !(*c $($cast)*).is_whitespace() {
                        return n;
                    }
                    n += 1;
                });
                n
            }
        }
    };
}
space_scans!(leading_bytes, trailing_bytes, u8, as, char);
space_scans!(leading_runes, trailing_runes, char);

macro_rules! suffix_scan {
    ($name:ident, $ty:ty $(, $cast:tt)*) => {
        verified_kernel! {
            #[inline]
            fn $name(text: &[$ty], suffix: &[char]) -> [start: Option<usize>]
            requires []
            ensures [
                start.is_some() <==> suffix.len() <= text.len() &&
                    forall|j: int| 0 <= j < suffix.len() ==>
                        (#[trigger] suffix[j]) == text[text.len() - suffix.len() + j] as char,
                start.is_some() ==> start.unwrap() as int + suffix.len() == text.len(),
            ] {
                if suffix.len() > text.len() {
                    return None;
                }
                let start = text.len() - suffix.len();
                let mut i = 0;
                verified_for!(c in suffix.iter(), seen, invariant [
                    start as int + suffix.len() == text.len(),
                    i == seen.index@,
                    forall|j: int| 0 <= j < i ==> (#[trigger] suffix@[j]) == text@[start as int + j] as char,
                ] {
                    kernel_proof! { assert(*c == suffix@[i as int]); }
                    if (text[start + i] $($cast)*) != *c {
                        return None;
                    }
                    i += 1;
                });
                Some(start)
            }
        }
    };
}
suffix_scan!(suffix_bytes, u8, as, char);
suffix_scan!(suffix_runes, char);

macro_rules! line_count {
    ($name:ident, $ty:ty, $lf:literal, $check_non_lf:literal) => {
        verified_kernel! {
            #[inline]
            fn $name(text: &[$ty], at_most: usize) -> [out: (usize, bool)]
            requires [text.len() < usize::MAX]
            ensures [
                out.1 == (at_most < 1 + crate::lemmas_ptext::lf_count(text@, text.len() as int, $lf)
                    && (at_most > 0 || if $check_non_lf { text.len() > 0 }
                        else { crate::lemmas_ptext::lf_count(text@, text.len() as int, $lf) > 0 })),
                out.0 as int == if out.1 { at_most as int }
                    else { 1 + crate::lemmas_ptext::lf_count(text@, text.len() as int, $lf) },
            ] {
                let mut lines = 1;
                verified_for!(c in text.iter(), seen, invariant [
                    text.len() < usize::MAX,
                    1 <= lines <= seen.index@ + 1,
                    lines == 1 + crate::lemmas_ptext::lf_count(text@, seen.index@, $lf),
                    at_most > 0 ==> lines <= at_most,
                    at_most == 0 ==> if $check_non_lf { seen.index@ == 0 } else { lines == 1 },
                ] {
                    kernel_proof! {
                        assert(*c == text@[seen.index@]);
                    }
                    if $check_non_lf {
                        lines += (*c == $lf) as usize;
                        if lines > at_most {
                            kernel_proof! {
                                crate::lemmas_ptext::lf_monotone(text@, seen.index@ + 1, text.len() as int, $lf);
                            }
                            return (at_most, true);
                        }
                    } else if *c == $lf {
                        lines += 1;
                        if lines > at_most {
                            kernel_proof! {
                                crate::lemmas_ptext::lf_monotone(text@, seen.index@ + 1, text.len() as int, $lf);
                            }
                            return (at_most, true);
                        }
                    }
                });
                (lines, false)
            }
        }
    };
}
line_count!(num_byte_lines, u8, b'\n', false);
line_count!(num_rune_lines, char, '\n', true);

verified_kernel! {
    // Newline belongs to the line before it. Reaching the cap omits the
    // final line, even if it would be empty.
    #[inline]
    fn split_lines(text: &[char], max_lines: usize) -> [out: (Vec<&[char]>, bool)]
    requires []
    ensures [
        out.1 == (crate::lemmas_ptext::lf_count(text@, text.len() as int, '\n') >= max_lines),
        !out.1 ==> crate::lemmas_ptext::flatten_lines(out.0@, out.0.len() as int) =~= text@,
        out.1 ==> crate::lemmas_ptext::flatten_lines(out.0@, out.0.len() as int).is_prefix_of(text@),
        out.1 ==> out.0.len() == vstd::math::min(
            crate::lemmas_ptext::lf_count(text@, text.len() as int, '\n'),
            vstd::math::max(1, max_lines as int)),
        !out.1 ==> out.0.len() == 1 + crate::lemmas_ptext::lf_count(text@, text.len() as int, '\n'),
        forall|j: int| 0 <= j < out.0.len() ==> crate::lemmas_ptext::logical_line(
            #[trigger] out.0@[j], out.1 || j + 1 < out.0.len()),
    ] {
        let mut lines = Vec::new();
        let mut start = 0;
        let mut i = 0;
        verified_for!(c in text.iter(), seen, invariant [
            i == seen.index@,
            start <= i <= text.len(),
            lines.len() == crate::lemmas_ptext::lf_count(text@, i as int, '\n'),
            max_lines > 0 ==> lines.len() < max_lines,
            max_lines == 0 ==> lines.len() == 0,
            crate::lemmas_ptext::flatten_lines(lines@, lines.len() as int) =~= text@.take(start as int),
            forall|j: int| 0 <= j < lines.len() ==> crate::lemmas_ptext::logical_line(#[trigger] lines@[j], true),
            forall|j: int| start <= j < i ==> #[trigger] text@[j] != '\n',
        ] {
            kernel_proof! { assert(*c == text@[i as int]); }
            if *c == '\n' {
                let end = i + 1;
                let line = &text[start..end];
                kernel_proof! {
                    crate::lemmas_ptext::check_logical_line(text@, line@, start as int, end as int, true);
                    assert(text@.take(start as int) + line@ =~= text@.take(end as int));
                }
                kernel_with_snapshot!(before = [lines@] {
                    lines.push(line);
                    kernel_proof! {
                        crate::lemmas_ptext::flatten_push(before, line, before.len() as int);
                    }
                });
                start = end;
                if lines.len() >= max_lines {
                    kernel_proof! {
                        use crate::lemmas_ptext::{flatten_lines, lf_count, lf_monotone};
                        assert(flatten_lines(lines@, lines.len() as int) =~= text@.take(end as int));
                        assert(lines.len() == lf_count(text@, end as int, '\n'));
                        lf_monotone(text@, end as int, text.len() as int, '\n');
                    }
                    return (lines, true);
                }
            }
            i += 1;
        });
        if lines.len() >= max_lines {
            (lines, true)
        } else {
            let line = &text[start..];
            kernel_proof! {
                crate::lemmas_ptext::check_logical_line(text@, line@, start as int, text.len() as int, false);
                assert(text@.take(start as int) + line@ =~= text@);
            }
            kernel_with_snapshot!(before = [lines@] {
                lines.push(line);
                kernel_proof! {
                    crate::lemmas_ptext::flatten_push(before, line, before.len() as int);
                }
            });
            (lines, false)
        }
    }
}

verified_kernel! {
    #[inline]
    fn decimal_field(s: &[u8]) -> [value: isize]
    requires []
    ensures [value == crate::lemmas_ptext::parsed_decimal(s@)] {
        if s.is_empty() {
            return 0;
        }
        let negative = s[0] == b'-';
        let start = (negative || s[0] == b'+') as usize;
        let digits = &s[start..];
        let mut mag = 0usize;
        let bound = isize::MAX as usize + negative as usize;
        let threshold = bound / 10;
        let terminal_digit = bound % 10;
        verified_for!(c in digits.iter(), seen, invariant [
            start == crate::lemmas_ptext::sign_length(s@),
            digits@ == s@.skip(start as int),
            negative == (s@[0] == b'-'),
            bound == isize::MAX as int + if negative { 1int } else { 0int },
            bound == 10 * threshold + terminal_digit,
            terminal_digit < 10,
            mag <= bound,
            forall|i: int| start <= i < start as int + seen.index@ ==> b'0' <= #[trigger] s@[i] <= b'9',
            mag == crate::lemmas_ptext::unsigned_decimal(s@, start as int, start as int + seen.index@),
        ] {
            let digit = c.wrapping_sub(b'0') as usize;
            kernel_proof! { assert(*c == s@[start as int + seen.index@]); }
            if digit > 9 {
                kernel_proof! {
                    let pos = start as int + seen.index@;
                    assert(!(b'0' <= s@[pos] <= b'9'));
                }
                return 0;
            }
            if mag > threshold || mag == threshold && digit > terminal_digit {
                kernel_proof! {
                    use crate::lemmas_ptext::{decimal_grows, decimal_isize, unsigned_decimal};
                    let p = start as int + seen.index@ + 1;
                    assert(unsigned_decimal(s@, start as int, p) > bound);
                    if decimal_isize(s@) {
                        decimal_grows(s@, start as int, p, s.len() as int);
                        assert(false);
                    }
                }
                return 0;
            }
            mag = mag * 10 + digit;
        });
        if mag > isize::MAX as usize {
            isize::MIN
        } else if negative {
            -(mag as isize)
        } else {
            mag as isize
        }
    }
}

verified_kernel! {
    #[inline]
    fn next_version_field(s: &[u8]) -> [out: (isize, &[u8])]
    requires []
    ensures [
        out.0 == crate::lemmas_ptext::version_key(s@, 0),
        out.1@ == crate::lemmas_ptext::after_dot(s@),
        out.1.len() <= s.len(),
        s.len() > 0 ==> out.1.len() < s.len(),
    ] {
        let mut i = 0;
        verified_for!(b in s.iter(), seen, invariant [
            i == seen.index@,
            forall|j: int| 0 <= j < i ==> #[trigger] s@[j] != b'.',
        ] {
            kernel_proof! { assert(*b == s@[i as int]); }
            if *b == b'.' {
                kernel_proof! {
                    use crate::lemmas_ptext::{dot, dot_exists, dot_unique};
                    dot_exists(s@);
                    dot_unique(s@, dot(s@), i as int);
                }
                return (decimal_field(&s[..i]), &s[i + 1..]);
            }
            i += 1;
        });
        kernel_proof! {
            use crate::lemmas_ptext::{dot, dot_exists, dot_unique};
            dot_exists(s@);
            dot_unique(s@, dot(s@), i as int);
            assert(s@.take(i as int) =~= s@);
            assert(s@.skip(i as int) =~= Seq::<u8>::empty());
        }
        (decimal_field(s), &[])
    }
}

verified_kernel! {
    #[inline]
    fn compare_version_fields(v1: &[u8], v2: &[u8]) -> [order: i32]
    requires []
    ensures [
        -1 <= order <= 1,
        order == -1 <==> crate::lemmas_ptext::version_less(v1@, v2@),
        order == 1 <==> crate::lemmas_ptext::version_less(v2@, v1@),
        order == 0 <==> forall|j: int| 0 <= j ==>
            crate::lemmas_ptext::version_key(v1@, j) == crate::lemmas_ptext::version_key(v2@, j),
    ] {
        let (mut a, mut b) = (v1, v2);
        kernel_with_snapshot!([processed] = [0int] {
            kernel_while!([!a.is_empty() || !b.is_empty()] invariant [
                0 <= processed,
                forall|j: int| 0 <= j < processed ==> crate::lemmas_ptext::version_key(v1@, j) ==
                    crate::lemmas_ptext::version_key(v2@, j),
                forall|j: int| processed <= j ==> crate::lemmas_ptext::version_key(v1@, j) ==
                    crate::lemmas_ptext::version_key(a@, j - processed),
                forall|j: int| processed <= j ==> crate::lemmas_ptext::version_key(v2@, j) ==
                    crate::lemmas_ptext::version_key(b@, j - processed),
            ] decreases [a@.len() + b@.len()] {
                let (x, next_a) = next_version_field(a);
                let (y, next_b) = next_version_field(b);
                if x < y {
                    kernel_proof! {
                        use crate::lemmas_ptext::{version_key, version_less, version_order_antisymmetric};
                        assert(version_key(v1@, processed) < version_key(v2@, processed));
                        assert(version_less(v1@, v2@));
                        version_order_antisymmetric(v1@, v2@);
                    }
                    return -1;
                }
                if x > y {
                    kernel_proof! {
                        use crate::lemmas_ptext::{version_key, version_less, version_order_antisymmetric};
                        assert(version_key(v1@, processed) > version_key(v2@, processed));
                        assert(version_less(v2@, v1@));
                        version_order_antisymmetric(v2@, v1@);
                    }
                    return 1;
                }
                kernel_proof! {
                    use crate::lemmas_ptext::version_key;
                    assert(version_key(v1@, processed) == version_key(v2@, processed));
                    assert forall|j: int| processed + 1 <= j implies version_key(v1@, j) ==
                        version_key(next_a@, j - processed - 1) by {
                            assert(version_key(v1@, j) == version_key(a@, j - processed));
                        }
                    assert forall|j: int| processed + 1 <= j implies version_key(v2@, j) ==
                        version_key(next_b@, j - processed - 1) by {
                            assert(version_key(v2@, j) == version_key(b@, j - processed));
                        }
                    processed = processed + 1;
                }
                a = next_a;
                b = next_b;
            });
        });
        0
    }
}

verified_kernel! {
    #[inline]
    fn scalar_step(input: &[u8]) -> [n: usize]
    requires []
    ensures [
        n == crate::lemmas_ptext::scalar_step(input@),
        n <= input.len(),
        input.len() > 0 ==> n > 0,
    ] {
        if input.is_empty() {
            return 0;
        }
        let a = input[0];
        kernel_proof! { crate::lemmas_ptext::utf8_prefix(input@); }
        let len = match a {
            0..=0x7f => return 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return 1,
        };
        if input.len() < len {
            return 1;
        }
        let b = input[1];
        let lower = match a {
            0xe0 => 0xa0,
            0xf0 => 0x90,
            _ => 0x80,
        };
        let upper = match a {
            0xed => 0x9f,
            0xf4 => 0x8f,
            _ => 0xbf,
        };
        if b < lower || b > upper {
            return 1;
        }
        if len >= 3 && (input[2] < 0x80 || input[2] >= 0xc0) {
            return 1;
        }
        if len == 4 && (input[3] < 0x80 || input[3] >= 0xc0) {
            return 1;
        }
        len
    }
}

verified_kernel! {
    #[inline]
    fn decode_scalar(input: &[u8]) -> [out: (char, usize)]
    requires []
    ensures [
        out.1 == crate::lemmas_ptext::scalar_step(input@),
        out.1 <= input.len(), input.len() > 0 ==> out.1 > 0,
        vstd::utf8::valid_first_scalar(input@) ==> out.0 as u32 == vstd::utf8::decode_first_scalar(input@),
        !vstd::utf8::valid_first_scalar(input@) ==> out.0 == '\u{fffd}',
    ] {
        let size = scalar_step(input);
        if size == 0 {
            return ('\u{fffd}', 0);
        }
        let leading = input[0];
        let cp = match size {
            1 if leading < 0x80 => {
                kernel_proof! { assert(leading & 0x7fu8 == leading) by (bit_vector) requires leading < 0x80; }
                return (leading as char, 1);
            }
            1 => return ('\u{fffd}', 1),
            2 => (u32::from(leading & 0x1f) << 6) | u32::from(input[1] & 0x3f),
            3 => (u32::from(leading & 0xf) << 12) | (u32::from(input[1] & 0x3f) << 6)
                | u32::from(input[2] & 0x3f),
            _ => (u32::from(leading & 7) << 18) | (u32::from(input[1] & 0x3f) << 12)
                | (u32::from(input[2] & 0x3f) << 6) | u32::from(input[3] & 0x3f),
        };
        kernel_proof! {
            use vstd::utf8::*;
            assert(valid_first_scalar(input@));
            assert(cp == decode_first_scalar(input@));
            assert(is_scalar(cp)) by {
                let n = length_of_first_scalar(input@);
                assert(n == size);
                if n == 2 {
                    let a = input@[0];
                    let b = input@[1];
                    assert(cp <= 0x7ff) by (bit_vector)
                        requires cp == (((a & 31) as u32) << 6) | (b & 63) as u32;
                }
                if n == 3 {
                    let a = input@[0];
                    let b = input@[1];
                    let c = input@[2];
                    assert(cp <= 0xffff) by (bit_vector)
                        requires cp == (((a & 15) as u32) << 12) | (((b & 63) as u32) << 6) | (c & 63) as u32;
                }
            }
        }
        (char::from_u32(cp).expect("validated UTF-8 scalar"), size)
    }
}

verified_kernel! {
    #[inline]
    fn byte_offset(bytes: &[u8], count: usize) -> [offset: usize]
    requires []
    ensures [
        offset == crate::lemmas_ptext::go_prefix_offset(bytes@, count as int),
        offset <= bytes.len(),
        vstd::utf8::valid_utf8(bytes@) ==> vstd::utf8::is_char_boundary(bytes@, offset as int),
    ] {
        let mut offset = 0;
        let mut left = count;
        kernel_proof! { assert(bytes@.skip(0) =~= bytes@); }
        kernel_while!([left > 0 && offset < bytes.len()] invariant [
            offset <= bytes.len(),
            crate::lemmas_ptext::go_prefix_offset(bytes@, count as int) == offset as int +
                crate::lemmas_ptext::go_prefix_offset(bytes@.skip(offset as int), left as int),
        ] decreases [left] {
            let rest = &bytes[offset..];
            let step = scalar_step(rest);
            kernel_proof! { assert(rest@.skip(step as int) =~= bytes@.skip(offset as int + step)); }
            offset += step;
            left -= 1;
        });
        kernel_proof! {
            if vstd::utf8::valid_utf8(bytes@) {
                crate::lemmas_ptext::valid_prefix_boundary(bytes@, count as int);
            }
        }
        offset
    }
}

verified_kernel! {
    #[inline]
    fn width_prefix<T, S>(text: &[T], limit: i32, initial: S,
        step: impl Fn(&[T], usize, i32, S) -> (usize, i32, S)) -> [out: (usize, i32, Option<i32>)]
    ghost [cuts: Seq<int>, widths: Seq<int>, states: Seq<S>]
    requires [
        states.len() == cuts.len(), states[0] == initial,
        crate::lemmas_ptext::cluster_partition(cuts, widths, text.len() as int),
        forall|j: int| 0 <= j <= widths.len() ==> 0 <=
            #[trigger] crate::lemmas_ptext::prefix_width(widths, j) <= i32::MAX,
        forall|j: int| 0 <= j < widths.len() && (j == 0 || crate::lemmas_ptext::prefix_width(widths, j) <= limit)
            ==> step.requires((text, (#[trigger] cuts[j]) as usize,
                crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j])),
        forall|j: int, r: (usize, i32, S)| 0 <= j < widths.len() && #[trigger] step.ensures((
            text, cuts[j] as usize, crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j]), r)
            ==> r.0 as int == cuts[j + 1] - cuts[j] && r.1 == widths[j] && r.2 == states[j + 1],
    ]
    ensures [
        out.0 <= text.len(),
        exists|j: int| 0 <= j <= widths.len() && #[trigger] cuts[j] == out.0
            && crate::lemmas_ptext::prefix_width(widths, j) == out.1
            && (forall|k: int| 1 <= k <= j ==> #[trigger] crate::lemmas_ptext::prefix_width(widths, k) <= limit)
            && (out.2.is_none() <==> j == widths.len())
            && (out.2.is_some() ==> out.2.unwrap() == crate::lemmas_ptext::prefix_width(widths, j + 1) > limit),
    ] {
        let (mut end, mut width) = (0, 0);
        let mut state = initial;
        kernel_with_snapshot!([cluster] = [0int] {
            kernel_while!([end < text.len()] invariant [
                0 <= cluster <= widths.len(),
                end <= text.len(),
                end == cuts[cluster],
                states.len() == cuts.len(), state == states[cluster],
                crate::lemmas_ptext::cluster_partition(cuts, widths, text.len() as int),
                width == crate::lemmas_ptext::prefix_width(widths, cluster),
                forall|j: int| 0 <= j <= widths.len() ==> 0 <=
                    #[trigger] crate::lemmas_ptext::prefix_width(widths, j) <= i32::MAX,
                forall|j: int| 0 <= j < widths.len() && (j == 0 || crate::lemmas_ptext::prefix_width(widths, j) <= limit)
                    ==> step.requires((text, (#[trigger] cuts[j]) as usize,
                        crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j])),
                forall|j: int, r: (usize, i32, S)| 0 <= j < widths.len() && #[trigger] step.ensures((
                    text, cuts[j] as usize, crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j]), r)
                    ==> r.0 as int == cuts[j + 1] - cuts[j] && r.1 == widths[j] && r.2 == states[j + 1],
                forall|k: int| 1 <= k <= cluster ==> #[trigger] crate::lemmas_ptext::prefix_width(widths, k) <= limit,
            ] decreases [text.len() - end] {
                kernel_proof! {
                    assert(cluster < widths.len());
                    assert(cluster == 0 || crate::lemmas_ptext::prefix_width(widths, cluster) <= limit);
                    let modeled = crate::lemmas_ptext::prefix_width(widths, cluster) as i32;
                    assert(modeled == width);
                    assert(step.requires((text, cuts[cluster] as usize, modeled, states[cluster])));
                }
                let (len, w, next_state) = step(text, end, width, state);
                kernel_proof! {
                    use crate::lemmas_ptext::prefix_width;
                    let modeled = prefix_width(widths, cluster) as i32;
                    assert(step.ensures((text, cuts[cluster] as usize, modeled, states[cluster]), (len, w, next_state)));
                    assert(len as int == cuts[cluster + 1] - cuts[cluster] && w == widths[cluster]);
                    assert(next_state == states[cluster + 1]);
                    assert(width as int + w == prefix_width(widths, cluster + 1));
                    assert(0 <= width as int + w <= i32::MAX);
                }
                let next_width = width + w;
                if next_width > limit {
                    return (end, width, Some(next_width));
                }
                width = next_width;
                end += len;
                state = next_state;
                kernel_proof! { cluster = cluster + 1; }
            });
            kernel_proof! {
                use crate::lemmas_ptext::prefix_width;
                if cluster < widths.len() { assert(cuts[cluster] < cuts[cluster + 1] <= text.len()); }
                assert(cluster == widths.len());
                assert(exists|j: int| 0 <= j <= widths.len() && #[trigger] cuts[j] == end
                    && prefix_width(widths, j) == width && j == widths.len()
                    && forall|k: int| 1 <= k <= j ==> #[trigger] prefix_width(widths, k) <= limit);
            }
        });
        (end, width, None)
    }
}

verified_kernel! {
    #[inline]
    fn word_break(content: &[char]) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> hit.unwrap() < content.len() &&
            (content[hit.unwrap() as int] == ' ' || content[hit.unwrap() as int] == '\t'),
        forall|j: int| 0 <= j < content.len() && (#[trigger] content[j] == ' ' || content[j] == '\t') ==>
            hit.is_some() && j <= hit.unwrap(),
    ] {
        let mut i = content.len();
        verified_for!(c in content.iter().rev(), seen, invariant [
            i as int + seen.index@ == content.len(),
            forall|j: int| i <= j < content.len() ==> #[trigger] content@[j] != ' ' && content@[j] != '\t',
        ] {
            i -= 1;
            kernel_proof! { assert(*c == content@[i as int]); }
            if *c == ' ' || *c == '\t' {
                return Some(i);
            }
        });
        None
    }
}

verified_kernel! {
    #[inline]
    fn wrap_logical_line(line: &[char], wrapped: &mut Vec<Vec<char>>, max_lines: usize,
        wrap_cols: i32, wrap_sign_width: i32, wrap_word: bool,
        first_overflow: impl Fn(&[char], i32) -> Option<usize>) -> [clipped: bool]
    requires [
        i32::MIN <= wrap_cols as int - wrap_sign_width <= i32::MAX,
        forall|s: &[char], cols: i32| cols == wrap_cols || cols == wrap_cols as int - wrap_sign_width
            ==> #[trigger] first_overflow.requires((s, cols)),
        forall|s: &[char], cols: i32, i: usize| #[trigger] first_overflow.ensures((s, cols), Some(i))
            ==> i < s.len(),
    ]
    ensures [
        old(wrapped).len() <= final(wrapped).len(),
        final(wrapped)@.take(old(wrapped).len() as int) =~= old(wrapped)@,
        clipped ==> final(wrapped).len() >= max_lines,
        !clipped ==> final(wrapped).len() <= max_lines,
        !clipped ==> crate::lemmas_ptext::flatten_wrapped(final(wrapped)@,
            old(wrapped).len() as int, final(wrapped).len() as int) =~= line@,
        clipped ==> crate::lemmas_ptext::flatten_wrapped(final(wrapped)@,
            old(wrapped).len() as int, final(wrapped).len() as int).is_prefix_of(line@),
    ] {
        let content_len = line.len() - (line.last() == Some(&'\n')) as usize;
        let mut tail = line;
        let mut content = &line[..content_len];
        let mut cols = wrap_cols;
        kernel_with_snapshot!(before = [wrapped@] {
            kernel_while!([loop] invariant [
                i32::MIN <= wrap_cols as int - wrap_sign_width <= i32::MAX,
                content.len() <= tail.len() <= line.len(),
                tail@ =~= line@.skip(line.len() - tail.len()),
                content@ =~= tail@.take(content.len() as int),
                cols == wrap_cols || cols == wrap_cols as int - wrap_sign_width,
                before == old(wrapped)@,
                before.len() <= wrapped.len(),
                wrapped@.take(before.len() as int) =~= before,
                crate::lemmas_ptext::flatten_wrapped(wrapped@, before.len() as int, wrapped.len() as int)
                    =~= line@.take(line.len() - tail.len()),
                forall|s: &[char], cols: i32| cols == wrap_cols || cols == wrap_cols as int - wrap_sign_width
                    ==> #[trigger] first_overflow.requires((s, cols)),
                forall|s: &[char], cols: i32, i: usize| #[trigger] first_overflow.ensures((s, cols), Some(i))
                    ==> i < s.len(),
            ] decreases [tail.len()] {
                if wrapped.len() >= max_lines {
                    return true;
                }
                let Some(i) = first_overflow(content, cols) else {
                    let out = tail.to_vec();
                    kernel_with_snapshot!(prior = [wrapped@] {
                        kernel_proof! {
                            assert(out@ =~= tail@);
                            assert(line@.take(line.len() - tail.len()) + out@ =~= line@);
                            crate::lemmas_ptext::flatten_wrapped_push(prior, out, before.len() as int, prior.len() as int);
                        }
                        wrapped.push(out);
                    });
                    return false;
                };
                // Match Go: advance by one scalar if even the first cluster does not fit.
                let mut end = i.max(1);
                let word_end = if wrap_word { word_break(&content[..end]) } else { None };
                if let Some(j) = word_end {
                    end = j + 1;
                }
                let out = tail[..end].to_vec();
                kernel_with_snapshot!(prior = [wrapped@] {
                    kernel_proof! {
                        assert(out@ =~= tail@.take(end as int));
                        assert(line@.take(line.len() - tail.len()) + out@ =~=
                            line@.take(line.len() - tail.len() + end));
                        crate::lemmas_ptext::flatten_wrapped_push(prior, out, before.len() as int, prior.len() as int);
                    }
                    wrapped.push(out);
                });
                tail = &tail[end..];
                content = &content[end..];
                cols = wrap_cols - wrap_sign_width;
            })
        })
    }
}

verified_kernel! {
    #[inline]
    fn kebab_case(input: &str, lowercase: impl Fn(char) -> char) -> [out: String]
    ghost [lower: spec_fn(char) -> char]
    requires [
        forall|c: char| input@.contains(c) ==> #[trigger] lowercase.requires((c,)),
        forall|c: char, r: char| input@.contains(c) && #[trigger] lowercase.ensures((c,), r) ==> r == lower(c),
    ]
    ensures [out@ =~= crate::lemmas_ptext::kebab(input@, lower, input@.len() as int)] {
        let mut output = String::with_capacity(input.len());
        let mut first = true;
        verified_for!(c in input.chars(), seen, invariant [
            first == (seen.index@ == 0),
            output@ =~= crate::lemmas_ptext::kebab(input@, lower, seen.index@),
            forall|c: char| input@.contains(c) ==> #[trigger] lowercase.requires((c,)),
            forall|c: char, r: char| input@.contains(c) && #[trigger] lowercase.ensures((c,), r) ==> r == lower(c),
        ] {
            kernel_proof! { assert(c == input@[seen.index@]); }
            if !first && c.is_ascii_uppercase() {
                output.push('-');
            }
            output.push(lowercase(c));
            first = false;
        });
        output
    }
}

verified_kernel! {
    #[inline]
    fn bitmap_contains(bits: &[u8], base: u32, cp: u32) -> [set: bool]
    requires [base as int + bits.len() * 8 <= 0x1_0000_0000int]
    ensures [
        set == (0 <= cp as int - base < bits.len() * 8 &&
            bits@[(cp as int - base) / 8] & (1u8 << ((cp as int - base) % 8) as u8) != 0),
    ] {
        let i = cp.wrapping_sub(base) as usize;
        let j = i >> 3;
        let lane = i & 7;
        kernel_proof! {
            assert(j == i / 8usize) by (bit_vector) requires j == i >> 3usize;
            assert(lane == i % 8usize) by (bit_vector) requires lane == i & 7usize;
        }
        if let Some(b) = bits.get(j) {
            *b & (1 << lane) != 0
        } else {
            false
        }
    }
}

verified_kernel! {
    #[inline]
    fn copy_byte_runes(src: &[u8], dest: &mut [char], from: usize) -> [out: ()]
    requires [from as int + old(dest).len() <= src.len()]
    ensures [
        final(dest).len() == old(dest).len(),
        forall|i: int| 0 <= i < final(dest).len() ==> #[trigger] final(dest)@[i] == src@[from as int + i] as char,
    ] {
        let source = &src[from..][..dest.len()];
        let cells = dest.iter_mut();
        kernel_with_snapshot!(dest_refs = [vstd::std_specs::iter::IteratorSpec::remaining(&cells)] {
            verified_for!(pair in cells.zip(source.iter()), seen, invariant [
                from as int + old(dest).len() <= src.len(),
                seen.seq().len() == old(dest).len(),
                source.len() == old(dest).len(),
                source@ =~= src@.subrange(from as int, from as int + old(dest).len()),
                forall|j: int| 0 <= j < seen.seq().len() ==> (#[trigger] seen.seq()[j]).0 == dest_refs[j],
                forall|j: int| 0 <= j < seen.index@ ==> *final(#[trigger] dest_refs[j]) == source@[j] as char,
            ] {
                let (c, b) = pair;
                kernel_proof! {
                    assert(c == seen.seq()[seen.index@].0);
                    assert(*b == source@[seen.index@]);
                }
                *c = *b as char;
            });
        });
    }
}

verified_kernel! {
    #[inline]
    fn copy_char_runes(src: &[char], dest: &mut [char], from: usize) -> [out: ()]
    requires [from <= src.len()]
    ensures [
        final(dest).len() == old(dest).len(),
        forall|i: int| 0 <= i < final(dest).len() ==> #[trigger] final(dest)@[i]
            == if from as int + i < src.len() { src@[from as int + i] } else { old(dest)@[i] },
    ] {
        let source = &src[from..];
        let n = source.len().min(dest.len());
        dest[..n].copy_from_slice(&source[..n]);
    }
}
