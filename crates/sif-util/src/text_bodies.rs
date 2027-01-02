use super::{continuation_bits, trimmed_len};

verified_constants! {
    pub(crate) const FOLD: u32 = 1 << 31;
    pub(crate) const KNOWN: u32 = 1 << 16;
}

verified_kernel! {
    #[inline]
    fn cache_trim(metadata: u32, trim: u16) -> [updated: u32]
    by bit_vector
    requires []
    ensures [
        updated & FOLD == metadata & FOLD,
        updated & KNOWN == KNOWN,
        updated as u16 == metadata as u16 | trim,
        metadata as u16 != 0 || updated as u16 == trim,
    ] {
        metadata | KNOWN | trim as u32
    }
}

verified_kernel! {
    #[inline]
    fn discard_trim(metadata: u32) -> [updated: u32]
    by bit_vector
    requires []
    ensures [updated & FOLD == metadata & FOLD, updated & !FOLD == 0,] {
        metadata & FOLD
    }
}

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

macro_rules! trim_scan {
    ($name:ident, $leading:ident, $trailing:ident, $ty:ty) => {
        verified_kernel! {
            #[inline]
            fn $name(text: &[$ty]) -> [trim: u16]
            requires []
            ensures [
                trim == 0 <==> forall|i: int| 0 <= i < text.len() ==>
                    vstd::std_specs::char::is_white_space((#[trigger] text[i]) as char),
                trim > 0 ==> exists|lo: int, hi: int| 0 <= lo <= hi < text.len()
                    && !vstd::std_specs::char::is_white_space((#[trigger] text[lo]) as char)
                    && !vstd::std_specs::char::is_white_space((#[trigger] text[hi]) as char)
                    && (forall|j: int| 0 <= j < lo || hi < j < text.len() ==>
                        vstd::std_specs::char::is_white_space((#[trigger] text[j]) as char))
                    && trim == vstd::math::min(hi - lo + 1, u16::MAX as int),
            ] {
                let trailing = $trailing(text);
                let len = text.len();
                if len == trailing { return 0; }
                let leading = $leading(text);
                kernel_proof! {
                    let end = len as int - trailing;
                    assert(!vstd::std_specs::char::is_white_space(text@[end - 1] as char));
                    assert(leading < end);
                    assert(!vstd::std_specs::char::is_white_space(text@[leading as int] as char));
                }
                trimmed_len(len, leading, trailing).min(u16::MAX as usize) as u16
            }
        }
    };
}
trim_scan!(trimmed_bytes, leading_bytes, trailing_bytes, u8);
trim_scan!(trimmed_runes, leading_runes, trailing_runes, char);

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
        verified_for!(pair in text.iter().enumerate(), seen, invariant [
            start <= seen.index@ <= text.len(),
            lines.len() == crate::lemmas_ptext::lf_count(text@, seen.index@, '\n'),
            max_lines > 0 ==> lines.len() < max_lines,
            max_lines == 0 ==> lines.len() == 0,
            crate::lemmas_ptext::flatten_lines(lines@, lines.len() as int) =~= text@.take(start as int),
            forall|j: int| 0 <= j < lines.len() ==> crate::lemmas_ptext::logical_line(#[trigger] lines@[j], true),
            forall|j: int| start <= j < seen.index@ ==> #[trigger] text@[j] != '\n',
        ] {
            let (i, c) = pair;
            kernel_proof! { assert(i == seen.index@ && *c == text@[i as int]); }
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
        verified_for!(pair in s.iter().enumerate(), seen, invariant [
            forall|j: int| 0 <= j < seen.index@ ==> #[trigger] s@[j] != b'.',
        ] {
            let (i, b) = pair;
            kernel_proof! { assert(i == seen.index@ && *b == s@[i as int]); }
            if *b == b'.' {
                kernel_proof! {
                    use crate::lemmas_ptext::{dot, dot_exists, dot_unique};
                    dot_exists(s@);
                    dot_unique(s@, dot(s@), i as int);
                }
                return (decimal_field(&s[..i]), &s[i + 1..]);
            }
        });
        kernel_proof! {
            use crate::lemmas_ptext::{dot, dot_exists, dot_unique};
            dot_exists(s@);
            dot_unique(s@, dot(s@), s.len() as int);
            assert(s@.take(s.len() as int) =~= s@);
            assert(s@.skip(s.len() as int) =~= Seq::<u8>::empty());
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
    #[inline(always)]
    fn scalar_prefix(input: &[u8]) -> [out: (u32, usize)]
    requires []
    ensures [
        out.1 == crate::lemmas_ptext::scalar_step(input@),
        out.1 <= input.len(), input.len() > 0 ==> out.1 > 0,
        vstd::utf8::is_scalar(out.0),
        vstd::utf8::valid_first_scalar(input@) ==> out.0 == vstd::utf8::decode_first_scalar(input@),
        !vstd::utf8::valid_first_scalar(input@) ==> out.0 == 0xfffd,
    ] {
        if input.is_empty() {
            return (0xfffd, 0);
        }
        let a = input[0];
        kernel_proof! { crate::lemmas_ptext::utf8_prefix(input@); }
        if a < 0x80 {
            kernel_proof! { assert(a & 0x7f == a) by (bit_vector) requires a < 0x80; }
            return (u32::from(a), 1);
        }
        if matches!(a, 0xc2..=0xdf) {
            if input.len() >= 2 {
                let b = input[1];
                if matches!(b, 0x80..=0xbf) {
                    let cp = (u32::from(a & 0x1f) << 6) | u32::from(b & 0x3f);
                    kernel_proof! {
                        assert(cp <= 0x7ff) by (bit_vector)
                            requires cp == (((a & 31) as u32) << 6) | (b & 63) as u32;
                    }
                    return (cp, 2);
                }
            }
        } else if matches!(a, 0xe0..=0xef) {
            if input.len() >= 3 {
                let (b, c) = (input[1], input[2]);
                if matches!(b, 0x80..=0xbf) && matches!(c, 0x80..=0xbf)
                    && (a != 0xe0 || b >= 0xa0) && (a != 0xed || b < 0xa0)
                {
                    let cp = (u32::from(a & 0xf) << 12) | (u32::from(b & 0x3f) << 6) | u32::from(c & 0x3f);
                    kernel_proof! {
                        assert(cp <= 0xffff) by (bit_vector)
                            requires cp == (((a & 15) as u32) << 12) | (((b & 63) as u32) << 6) | (c & 63) as u32;
                    }
                    return (cp, 3);
                }
            }
        } else if matches!(a, 0xf0..=0xf4) && input.len() >= 4 {
            let (b, c, d) = (input[1], input[2], input[3]);
            if matches!(b, 0x80..=0xbf) && matches!(c, 0x80..=0xbf) && matches!(d, 0x80..=0xbf)
                && (a != 0xf0 || b >= 0x90) && (a != 0xf4 || b < 0x90)
            {
                let cp = (u32::from(a & 7) << 18) | (u32::from(b & 0x3f) << 12)
                    | (u32::from(c & 0x3f) << 6) | u32::from(d & 0x3f);
                return (cp, 4);
            }
        }
        (0xfffd, 1)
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
        let Some(&first) = input.first() else { return ('\u{fffd}', 0); };
        if first.is_ascii() {
            kernel_proof! {
                assert(first & 0x7fu8 == first) by (bit_vector) requires first < 0x80;
                crate::lemmas_ptext::utf8_prefix(input@);
            }
            return (first as char, 1);
        }
        let (cp, n) = scalar_prefix(input);
        (char::from_u32(cp).unwrap_or('\u{fffd}'), n)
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
            let step = scalar_prefix(rest).1;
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
    fn decoded_count(input: &[u8]) -> [count: usize]
    requires []
    ensures [count == crate::lemmas_ptext::decoded_count(input@), count <= input.len()] {
        let mut rest = input;
        let mut n = 0;
        kernel_while!([!rest.is_empty()] invariant [
            n as int + rest.len() <= input.len(),
            crate::lemmas_ptext::decoded_count(input@) == n + crate::lemmas_ptext::decoded_count(rest@),
        ] decreases [rest.len()] {
            rest = &rest[scalar_prefix(rest).1..];
            n += 1;
        });
        n
    }
}

verified_kernel! {
    #[inline]
    fn width_prefix<T, S>(text: &[T], limit: i32, initial: S,
        step: impl Fn(&[T], i32, S) -> Option<(&[T], i32, S)>) -> [out: (usize, i32, Option<i32>)]
    ghost [cuts: Seq<int>, widths: Seq<int>, states: Seq<S>]
    requires [
        states.len() == cuts.len(), states[0] == initial,
        crate::lemmas_ptext::cluster_partition(cuts, widths, text.len() as int),
        forall|j: int| 0 <= j <= widths.len() ==> 0 <=
            #[trigger] crate::lemmas_ptext::prefix_width(widths, j) <= i32::MAX,
        forall|j: int, suffix: &[T]| 0 <= j < widths.len()
            && suffix@ == text@.skip(cuts[j])
            && (j == 0 || crate::lemmas_ptext::prefix_width(widths, j) <= limit)
            ==> #[trigger] step.requires((suffix, crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j])),
        forall|j: int, suffix: &[T], r: Option<(&[T], i32, S)>| 0 <= j < widths.len()
            && suffix@ == text@.skip(cuts[j]) && #[trigger] step.ensures((
                suffix, crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j]), r)
            ==> r.is_some() && r.unwrap().0@ == text@.skip(cuts[j + 1])
                && r.unwrap().1 == widths[j] && r.unwrap().2 == states[j + 1],
    ]
    ensures [
        out.0 <= text.len(),
        exists|j: int| 0 <= j <= widths.len() && #[trigger] cuts[j] == out.0
            && crate::lemmas_ptext::prefix_width(widths, j) == out.1
            && (forall|k: int| 1 <= k <= j ==> #[trigger] crate::lemmas_ptext::prefix_width(widths, k) <= limit)
            && (out.2.is_none() <==> j == widths.len())
            && (out.2.is_some() ==> out.2.unwrap() == crate::lemmas_ptext::prefix_width(widths, j + 1) > limit),
    ] {
        let (mut remaining, mut width, mut state) = (text, 0, initial);
        kernel_with_snapshot!([cluster] = [0int] {
            kernel_proof! { assert(text@.skip(0) =~= text@); }
            kernel_while!([!remaining.is_empty()] invariant [
                0 <= cluster <= widths.len(),
                0 <= cuts[cluster] <= text.len(),
                remaining@ == text@.skip(cuts[cluster]),
                states.len() == cuts.len(), state == states[cluster],
                crate::lemmas_ptext::cluster_partition(cuts, widths, text.len() as int),
                width == crate::lemmas_ptext::prefix_width(widths, cluster),
                forall|j: int| 0 <= j <= widths.len() ==> 0 <=
                    #[trigger] crate::lemmas_ptext::prefix_width(widths, j) <= i32::MAX,
                forall|j: int, suffix: &[T]| 0 <= j < widths.len()
                    && suffix@ == text@.skip(cuts[j])
                    && (j == 0 || crate::lemmas_ptext::prefix_width(widths, j) <= limit)
                    ==> #[trigger] step.requires((suffix, crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j])),
                forall|j: int, suffix: &[T], r: Option<(&[T], i32, S)>| 0 <= j < widths.len()
                    && suffix@ == text@.skip(cuts[j]) && #[trigger] step.ensures((
                        suffix, crate::lemmas_ptext::prefix_width(widths, j) as i32, states[j]), r)
                    ==> r.is_some() && r.unwrap().0@ == text@.skip(cuts[j + 1])
                        && r.unwrap().1 == widths[j] && r.unwrap().2 == states[j + 1],
                forall|k: int| 1 <= k <= cluster ==> #[trigger] crate::lemmas_ptext::prefix_width(widths, k) <= limit,
            ] decreases [remaining.len()] {
                kernel_proof! {
                    use crate::lemmas_ptext::prefix_width;
                    assert(cluster < widths.len());
                    assert(cluster == 0 || prefix_width(widths, cluster) <= limit);
                    assert(step.requires((remaining, prefix_width(widths, cluster) as i32, states[cluster])));
                }
                let r = step(remaining, width, state);
                kernel_proof! {
                    use crate::lemmas_ptext::prefix_width;
                    assert(step.ensures((remaining, prefix_width(widths, cluster) as i32, states[cluster]), r));
                    assert(r.is_some());
                }
                let Some((rest, w, next_state)) = r else {
                    return (text.len() - remaining.len(), width, None);
                };
                kernel_proof! {
                    use crate::lemmas_ptext::prefix_width;
                    assert(width as int + w == prefix_width(widths, cluster + 1));
                    assert(0 <= width as int + w <= i32::MAX);
                }
                let next_width = width + w;
                if next_width > limit {
                    return (text.len() - remaining.len(), width, Some(next_width));
                }
                width = next_width;
                remaining = rest;
                state = next_state;
                kernel_proof! { cluster = cluster + 1; }
            });
            kernel_proof! {
                use crate::lemmas_ptext::prefix_width;
                if cluster < widths.len() { assert(cuts[cluster] < cuts[cluster + 1] <= text.len()); }
                assert(cluster == widths.len());
                assert(exists|j: int| 0 <= j <= widths.len() && #[trigger] cuts[j] == text.len()
                    && prefix_width(widths, j) == width && j == widths.len()
                    && forall|k: int| 1 <= k <= j ==> #[trigger] prefix_width(widths, k) <= limit);
            }
        });
        (text.len(), width, None)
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
        first_overflow: &impl Fn(&[char], i32) -> Option<usize>) -> [clipped: bool]
    requires [
        i32::MIN <= wrap_cols as int - wrap_sign_width <= i32::MAX,
        forall|s: &[char], cols: i32| cols == wrap_cols || cols == wrap_cols as int - wrap_sign_width
            ==> #[trigger] first_overflow.requires((s, cols)),
        forall|s: &[char], cols: i32, i: usize| #[trigger] first_overflow.ensures((s, cols), Some(i))
            ==> i < s.len(),
    ]
    ensures [
        old(wrapped).len() <= final(wrapped).len(),
        old(wrapped).len() <= max_lines ==> final(wrapped).len() <= max_lines,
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
                before.len() <= max_lines ==> wrapped.len() <= max_lines,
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
    fn wrap_lines(lines: &[&[char]], max_lines: usize, wrap_cols: i32, wrap_sign_width: i32,
        wrap_word: bool, first_overflow: impl Fn(&[char], i32) -> Option<usize>) -> [out: (Vec<Vec<char>>, bool)]
    requires [
        i32::MIN <= wrap_cols as int - wrap_sign_width <= i32::MAX,
        forall|s: &[char], cols: i32| cols == wrap_cols || cols == wrap_cols as int - wrap_sign_width
            ==> #[trigger] first_overflow.requires((s, cols)),
        forall|s: &[char], cols: i32, i: usize| #[trigger] first_overflow.ensures((s, cols), Some(i))
            ==> i < s.len(),
    ]
    ensures [
        out.0.len() <= max_lines,
        !out.1 ==> crate::lemmas_ptext::flatten_wrapped(out.0@, 0, out.0.len() as int)
            =~= crate::lemmas_ptext::flatten_lines(lines@, lines.len() as int),
        out.1 ==> out.0.len() == max_lines &&
            crate::lemmas_ptext::flatten_wrapped(out.0@, 0, out.0.len() as int)
                .is_prefix_of(crate::lemmas_ptext::flatten_lines(lines@, lines.len() as int)),
    ] {
        let mut wrapped = Vec::new();
        verified_for!(line in lines.iter(), seen, invariant [
            wrapped.len() <= max_lines,
            i32::MIN <= wrap_cols as int - wrap_sign_width <= i32::MAX,
            crate::lemmas_ptext::flatten_wrapped(wrapped@, 0, wrapped.len() as int)
                =~= crate::lemmas_ptext::flatten_lines(lines@, seen.index@),
            forall|s: &[char], cols: i32| cols == wrap_cols || cols == wrap_cols as int - wrap_sign_width
                ==> #[trigger] first_overflow.requires((s, cols)),
            forall|s: &[char], cols: i32, i: usize| #[trigger] first_overflow.ensures((s, cols), Some(i))
                ==> i < s.len(),
        ] {
            kernel_with_snapshot!(before = [wrapped@] {
                let clipped = wrap_logical_line(line, &mut wrapped, max_lines, wrap_cols, wrap_sign_width, wrap_word, &first_overflow);
                kernel_proof! {
                    use crate::lemmas_ptext::{flatten_lines, flatten_lines_prefix, flatten_wrapped, flatten_wrapped_split};
                    let k = seen.index@;
                    let after = wrapped@;
                    let suffix = flatten_wrapped(after, before.len() as int, after.len() as int);
                    assert(*line == lines@[k]);
                    assert(after.take(before.len() as int) =~= before);
                    flatten_wrapped_split(after, before.len() as int, after.len() as int);
                    if clipped {
                        assert(wrapped.len() == max_lines);
                        assert((flatten_lines(lines@, k) + suffix).is_prefix_of(flatten_lines(lines@, k + 1)));
                        flatten_lines_prefix(lines@, k + 1, lines.len() as int);
                    } else {
                        assert(flatten_wrapped(after, 0, after.len() as int) =~= flatten_lines(lines@, k + 1));
                    }
                }
                if clipped { return (wrapped, true); }
            });
        });
        (wrapped, false)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn utf8_steps(bytes: &[u8]) -> Vec<(char, usize)> {
        let mut expected = Vec::new();
        for chunk in bytes.utf8_chunks() {
            expected.extend(chunk.valid().chars().map(|c| (c, c.len_utf8())));
            expected.extend(chunk.invalid().iter().map(|_| ('\u{fffd}', 1)));
        }
        expected
    }

    #[test]
    fn decoded_prefixes_match_utf8_chunks() {
        for cp in 0..=0x10ffff {
            if let Some(c) = char::from_u32(cp) {
                let mut bytes = [0; 4];
                let encoded = c.encode_utf8(&mut bytes).as_bytes();
                assert_eq!(scalar_prefix(encoded), (cp, encoded.len()));
                assert_eq!(decode_scalar(encoded), (c, encoded.len()));
            }
        }
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let bytes = [a, b, 0x80, 0x90, b'X', 0xf4, 0x90, 0x80, 0x80, 0xe2, 0x80];
                let expected = utf8_steps(&bytes);
                let mut at = 0;
                assert_eq!(byte_offset(&bytes, 0), 0);
                for (i, (c, width)) in expected.iter().copied().enumerate() {
                    assert_eq!(decode_scalar(&bytes[at..]), (c, width), "{bytes:?} at {at}");
                    at += width;
                    assert_eq!(byte_offset(&bytes, i + 1), at, "{bytes:?}");
                }
                assert_eq!(decoded_count(&bytes), expected.len());
                assert_eq!(byte_offset(&bytes, usize::MAX), bytes.len());
                assert_eq!(decode_scalar(&bytes[at..]), ('\u{fffd}', 0));
                // The SWAR sizing pass is deliberately not the malformed decoder.
                assert_eq!(
                    count_runes(&bytes),
                    bytes.iter().filter(|&&x| x & 0xc0 != 0x80).count()
                );
            }
        }
    }

    #[test]
    fn text_scans_handle_empty_text_caps_and_whitespace_boundaries() {
        assert_eq!(leading_bytes(b" \tX "), 2);
        assert_eq!(trailing_bytes(b" \tX "), 1);
        assert_eq!(leading_runes(&['\u{3000}', 'X', '\u{a0}', '\t']), 1);
        assert_eq!(trailing_runes(&['\u{3000}', 'X', '\u{a0}', '\t']), 2);
        assert_eq!(trailing_runes(&['\u{a0}', '\r']), 2);
        assert_eq!(suffix_bytes(b"end!", &['d', '!']), Some(2));
        assert_eq!(suffix_bytes(b"end!", &['!', 'd']), None);
        assert_eq!(suffix_runes(&['é', 'a'], &[]), Some(2));
        assert_eq!(suffix_runes(&['a'], &['é', 'a']), None);
        assert_eq!(suffix_runes(&['é', 'a'], &['é', 'a']), Some(0));
        assert_eq!(num_byte_lines(b"X", 0), (1, false));
        assert_eq!(num_rune_lines(&['X'], 0), (0, true));
        assert_eq!(num_rune_lines(&[], 0), (1, false));
        assert_eq!(num_byte_lines(b"X\n", 1), (1, true));
        assert_eq!(num_rune_lines(&['X', '\n'], 2), (2, false));
        let chars = ['x', '\n', '\n', 'z', '\n'];
        assert_eq!(split_lines(&chars, 0), (vec![&chars[..2]], true));
        assert_eq!(
            split_lines(&chars, 2),
            (vec![&chars[..2], &chars[2..3]], true)
        );
        assert_eq!(
            split_lines(&chars, 4),
            (vec![&chars[..2], &chars[2..3], &chars[3..], &[]], false)
        );
    }

    #[test]
    fn trim_width_saturates_and_the_metadata_masks_do_not_overlap() {
        assert_eq!(trimmed_bytes(b" \tA B\n"), 3);
        assert_eq!(trimmed_runes(&['\u{3000}', 'A', '\u{a0}']), 1);
        assert_eq!(trimmed_runes(&['\u{3000}', '\u{a0}']), 0);
        assert_eq!(trimmed_bytes(&vec![b'x'; u16::MAX as usize + 1]), u16::MAX);
        let known = cache_trim(FOLD, u16::MAX);
        assert_eq!(known, FOLD | KNOWN | 0xffff);
        assert_eq!(discard_trim(known), FOLD);
        assert_eq!(discard_trim(cache_trim(0, 7)), 0);
    }

    #[test]
    fn width_walk_and_wrap_keep_prefixes() {
        fn step(text: &[u8], _: i32, w: i32) -> Option<(&[u8], i32, i32)> {
            Some((text.get(1..)?, w, w + 1))
        }
        assert_eq!(width_prefix(b"abc", 2, 1, step), (1, 1, Some(3)));
        assert_eq!(width_prefix(b"abc", 6, 1, step), (3, 6, None));
        assert_eq!(width_prefix(b"abc", -1, 1, step), (0, 0, Some(1)));
        assert_eq!(width_prefix(b"", -1, 1, step), (0, 0, None));
        let chars = ['a', ' ', 'b', 'c', 'd', '\n'];
        let by_count = |s: &[char], cols: i32| (s.len() > cols as usize).then_some(cols as usize);
        assert_eq!(word_break(&[' ', 'x', '\t', 'x']), Some(2));
        assert_eq!(word_break(&['x']), None);
        let mut out = vec![vec!['!']];
        assert!(wrap_logical_line(
            &chars, &mut out, 2, 3, 0, true, &by_count
        ));
        assert_eq!(out, [vec!['!'], vec!['a', ' ']]);
        let mut out = Vec::new();
        assert!(!wrap_logical_line(
            &chars, &mut out, 2, 3, 0, true, &by_count
        ));
        assert_eq!(out.concat(), chars);
        assert_eq!(out, [vec!['a', ' '], vec!['b', 'c', 'd', '\n']]);
        let lines: [&[char]; 2] = [&chars, &['x']];
        assert_eq!(
            wrap_lines(&lines, 2, 3, 0, true, by_count),
            (out.clone(), true)
        );
        out.push(vec!['x']);
        assert_eq!(wrap_lines(&lines, 3, 3, 0, true, by_count), (out, false));
    }

    #[test]
    fn version_fields_match_standard_parsing_and_zero_padding() {
        let max = isize::MAX.to_string();
        let min = isize::MIN.to_string();
        let over = format!("{}", isize::MAX as u128 + 1);
        let under = format!("-{}", isize::MIN.unsigned_abs() as u128 + 1);
        let values = [
            "", ".", "-", "+", &max, &min, &over, &under, "+03", "-00", "-7", "ñ", "1_7", " 1",
            "123",
        ];
        for a in values {
            assert_eq!(decimal_field(a.as_bytes()), a.parse::<isize>().unwrap_or(0));
            for b in values {
                let a = format!("{a}.7..");
                let b = format!("{b}.+7");
                let key = |s: &str| {
                    s.split('.')
                        .map(|t| t.parse::<isize>().unwrap_or(0))
                        .collect::<Vec<_>>()
                };
                let (mut a_key, mut b_key) = (key(&a), key(&b));
                let n = a_key.len().max(b_key.len());
                a_key.resize(n, 0);
                b_key.resize(n, 0);
                let want = a_key.cmp(&b_key);
                let (first, rest) = next_version_field(a.as_bytes());
                let (token, tail) = a.split_once('.').unwrap();
                assert_eq!(
                    (first, rest),
                    (token.parse::<isize>().unwrap_or(0), tail.as_bytes())
                );
                assert_eq!(
                    compare_version_fields(a.as_bytes(), b.as_bytes()).cmp(&0),
                    want
                );
            }
        }
    }

    #[test]
    fn case_emission_sparse_bitmap_and_scalar_copy() {
        assert_eq!(
            kebab_case("ÄBÖDefE", |c| c.to_lowercase().next().unwrap()),
            "ä-bö-def-e"
        );
        assert!(!bitmap_contains(&[0b1000_0101], 128, 127));
        for i in 0..8 {
            assert_eq!(
                bitmap_contains(&[0b1000_0101], 128, 128 + i),
                [0, 2, 7].contains(&i)
            );
        }
        assert!(!bitmap_contains(&[255], u32::MAX - 7, u32::MAX - 8));
        assert!(bitmap_contains(&[255], u32::MAX - 7, u32::MAX));
        let mut dest = ['?'; 4];
        copy_byte_runes(&[0x20, 0xe9, b'A'], &mut dest[..2], 1);
        assert_eq!(dest, ['é', 'A', '?', '?']);
        copy_char_runes(&['x', 'é', '界'], &mut dest, 1);
        assert_eq!(dest, ['é', '界', '?', '?']);
    }
}
