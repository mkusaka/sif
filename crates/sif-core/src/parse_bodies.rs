verified_constants! {
    /// One-based, inclusive field bounds; zero denotes an open bound.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Range {
        pub begin: i64,
        pub end: i64,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TermType {
        Fuzzy,
        Exact,
        ExactBoundary,
        Prefix,
        Suffix,
        Equal,
    }

}

verified_kernel! {
    #[inline]
    fn normalize_range(begin: i64, end: i64) -> [r: Range]
    requires []
    ensures [r == crate::lemmas_popts::normalized(begin, end)] {
        let begin = if begin == 1 && end != 1 { 0 } else { begin };
        let end = if end == -1 { 0 } else { end };
        Range { begin, end }
    }
}

verified_kernel! {
    #[inline]
    fn decimal_magnitude(s: &[u8], start: usize, max: u64) -> [out: Option<u64>]
    requires [start <= s.len()]
    ensures [
        match out {
            Some(n) => start < s.len()
                && (forall|i: int| start <= i < s.len() ==> crate::lemmas_popts::digit(#[trigger] s@[i]))
                && n == crate::lemmas_popts::magnitude(s@, start as int, s.len() as int)
                && n <= max,
            None => start == s.len()
                || !(forall|i: int| start <= i < s.len() ==> crate::lemmas_popts::digit(#[trigger] s@[i]))
                || crate::lemmas_popts::magnitude(s@, start as int, s.len() as int) > max,
        },
    ] {
        if start == s.len() {
            return None;
        }
        let digits = &s[start..];
        let mut n = 0u64;
        let threshold = max / 10;
        let last_digit = max % 10;
        verified_for!(b in digits.iter(), seen, invariant [
            start < s.len(), digits@ == s@.skip(start as int),
            n <= max, max == 10 * threshold + last_digit, last_digit < 10,
            forall|i: int| start <= i < start as int + seen.index@ ==> crate::lemmas_popts::digit(#[trigger] s@[i]),
            n == crate::lemmas_popts::magnitude(s@, start as int, start as int + seen.index@),
        ] {
            let d = b.wrapping_sub(b'0') as u64;
            kernel_proof! { assert(*b == s@[start as int + seen.index@]); }
            if d > 9 {
                kernel_proof! { assert(!crate::lemmas_popts::digit(s@[start as int + seen.index@])); }
                return None;
            }
            if n > threshold || n == threshold && d > last_digit {
                kernel_proof! {
                    use crate::lemmas_popts::{digit, magnitude, magnitude_monotone};
                    let p = start as int + seen.index@ + 1;
                    assert(magnitude(s@, start as int, p) > max);
                    if forall|i: int| start <= i < s.len() ==> digit(#[trigger] s@[i]) {
                        magnitude_monotone(s@, start as int, p, s.len() as int);
                    }
                }
                return None;
            }
            n = n * 10 + d;
        });
        Some(n)
    }
}

verified_kernel! {
    #[inline]
    fn parse_i64(s: &[u8]) -> [out: Option<i64>]
    requires []
    ensures [
        crate::lemmas_popts::signed(s@) == match out { Some(n) => Some(n as int), None => None },
    ] {
        if s.is_empty() {
            return None;
        }
        let negative = s[0] == b'-';
        let start = (negative || s[0] == b'+') as usize;
        let max = i64::MAX as u64 + negative as u64;
        match decimal_magnitude(s, start, max) {
            Some(n) if n > i64::MAX as u64 => Some(i64::MIN),
            Some(n) => Some(if negative { -(n as i64) } else { n as i64 }),
            None => None,
        }
    }
}

verified_kernel! {
    #[inline]
    fn first_byte(s: &[u8], needle: u8) -> [at: usize]
    requires []
    ensures [crate::lemmas_popts::first(s@, needle, at as int)] {
        verified_for!(pair in s.iter().enumerate(), seen, invariant [
            forall|i: int| 0 <= i < seen.index@ ==> #[trigger] s@[i] != needle,
        ] {
            let (i, b) = pair;
            kernel_proof! { assert(i == seen.index@ && *b == s@[i as int]); }
            if *b == needle {
                return i;
            }
        });
        s.len()
    }
}

verified_kernel! {
    #[inline]
    fn range_dot(s: &[u8]) -> [at: usize]
    requires []
    ensures [crate::lemmas_popts::dots(s@, at as int)] {
        let mut i = 0;
        kernel_while!([i + 1 < s.len()] invariant [
            i <= s.len(), i <= if s.len() == 0 { 0 } else { s.len() - 1 },
            forall|j: int| 0 <= j < i ==> #[trigger] s@[j] != b'.' || s@[j + 1] != b'.',
        ] decreases [s.len() - i] {
            if s[i] == b'.' && s[i + 1] == b'.' {
                return i;
            }
            i += 1;
        });
        s.len()
    }
}

verified_kernel! {
    #[inline]
    fn parse_range_bytes(s: &[u8]) -> [out: Option<Range>]
    requires []
    ensures [out == crate::lemmas_popts::range(s@)] {
        let i = range_dot(s);
        kernel_proof! { crate::lemmas_popts::dot_choice(s@, i as int); }
        if i == s.len() {
            return match parse_i64(s) {
                Some(n) if n != 0 => Some(normalize_range(n, n)),
                _ => None,
            };
        }
        let a = if i == 0 { 0 } else {
            match parse_i64(&s[..i]) {
                Some(n) if n != 0 => n,
                _ => return None,
            }
        };
        let b = if i + 2 == s.len() { 0 } else {
            match parse_i64(&s[i + 2..]) {
                Some(n) if n != 0 => n,
                _ => return None,
            }
        };
        if a < 0 && b > 0 { None } else { Some(normalize_range(a, b)) }
    }
}

verified_kernel! {
    #[inline]
    fn nth_field(s: &[u8]) -> [out: Option<Range>]
    requires []
    ensures [out == crate::lemmas_popts::nth_field(s@)] {
        if first_byte(s, b'+') != s.len() {
            None
        } else {
            parse_range_bytes(s)
        }
    }
}

verified_kernel! {
    #[inline]
    fn parse_nth(mut_text: &[u8]) -> [out: Option<Vec<Range>>]
    requires []
    ensures [crate::lemmas_popts::nth(mut_text@) == match out { Some(v) => Some(v@), None => None }] {
        let mut text = mut_text;
        let mut ranges = Vec::new();
        kernel_proof! {
            use crate::lemmas_popts::{add_ranges, nth};
            if let Some(rest) = nth(text@) { assert(ranges@ + rest =~= rest); }
        }
        kernel_while!([true] invariant [
            crate::lemmas_popts::nth(mut_text@) == crate::lemmas_popts::add_ranges(ranges@, crate::lemmas_popts::nth(text@)),
        ] decreases [text.len()] {
            let i = first_byte(text, b',');
            let part = nth_field(&text[..i]);
            kernel_proof! { crate::lemmas_popts::nth_step(text@, i as int, ranges@, part); }
            let r = part?;
            ranges.push(r);
            if i == text.len() {
                return Some(ranges);
            }
            text = &text[i + 1..];
        });
    }
}

verified_kernel! {
    #[inline]
    fn clamp_option_integer(n: i64) -> [out: i32]
    requires []
    ensures [
        i32::MIN <= n <= i32::MAX ==> out == n,
        n < i32::MIN ==> out == i32::MIN,
        n > i32::MAX ==> out == i32::MAX,
    ] {
        if n < i32::MIN as i64 { i32::MIN } else if n > i32::MAX as i64 { i32::MAX } else { n as i32 }
    }
}

verified_kernel! {
    #[inline]
    fn parse_option_integer(s: &[u8]) -> [out: Option<i32>]
    requires []
    ensures [
        match crate::lemmas_popts::signed(s@) {
            Some(n) => out == Some(if n < i32::MIN { i32::MIN } else if n > i32::MAX { i32::MAX } else { n as i32 }),
            None => out.is_none(),
        }
    ] {
        let n = parse_i64(s)?;
        Some(clamp_option_integer(n))
    }
}

verified_kernel! {
    #[inline]
    fn history_previous(cursor: usize) -> [out: usize]
    requires []
    ensures [out == if cursor == 0 { 0int } else { cursor - 1 }] {
        cursor.saturating_sub(1)
    }
}

verified_kernel! {
    #[inline]
    fn history_next(cursor: usize, last: usize) -> [out: usize]
    requires []
    ensures [out == if cursor < last { cursor + 1 } else { cursor as int }, cursor <= last ==> out <= last] {
        if cursor < last { cursor + 1 } else { cursor }
    }
}

verified_kernel! {
    #[inline]
    fn history_excess(count: usize, limit: usize) -> [out: usize]
    requires []
    ensures [out <= count, count - out == if count <= limit { count } else { limit }] {
        count.saturating_sub(limit)
    }
}

verified_kernel! {
    #[inline]
    fn content_length(s: &[u8], max: usize) -> [out: Option<usize>]
    requires [usize::BITS <= 64]
    ensures [
        match crate::lemmas_popts::number(s@, false, max as int, 0) {
            Some(n) if n > 0 => out == Some(n as usize) && n <= max,
            _ => out.is_none(),
        }
    ] {
        if s.is_empty() || s[0] == b'-' {
            return None;
        }
        match decimal_magnitude(s, (s[0] == b'+') as usize, max as u64) {
            Some(n) if n > 0 => Some(n as usize),
            _ => None,
        }
    }
}

verified_kernel! {
    #[inline]
    fn request_buffer_done(eof: bool, buffered: usize, got: usize, length: usize) -> [out: bool]
    requires []
    ensures [out == (eof || buffered != 0 && got + buffered >= length)] {
        eof || buffered != 0 && buffered >= length.saturating_sub(got)
    }
}

verified_kernel! {
    #[inline]
    fn key_matches(expected: &[u8], actual: &[u8]) -> [out: bool]
    requires []
    ensures [out == (expected@ =~= actual@)] {
        if expected.len() != actual.len() {
            return false;
        }
        if expected.is_empty() {
            return true;
        }
        let mut diff = 0u8;
        verified_for!(pair in expected.iter().zip(actual.iter()), seen, invariant [
            expected.len() == actual.len(), seen.seq().len() == expected.len(),
            (diff == 0) == (forall|j: int| 0 <= j < seen.index@ ==> #[trigger] expected@[j] == actual@[j]),
        ] {
            let (a, b) = pair;
            let (a, b) = (*a, *b);
            let next = diff | (a ^ b);
            kernel_proof! {
                assert(a == expected@[seen.index@] && b == actual@[seen.index@]);
                assert((next == 0) == (diff == 0 && a == b)) by (bit_vector)
                    requires next == diff | (a ^ b);
            }
            diff = std::hint::black_box(next);
        });
        diff == 0
    }
}

verified_kernel! {
    #[inline]
    fn action_closing_byte(open: u8) -> [out: Option<u8>]
    requires []
    ensures [out == crate::lemmas_popts::action_closer(open)] {
        Some(match open {
            b'(' => b')',
            b'[' => b']',
            b'{' => b'}',
            b'<' => b'>',
            b'~' | b'!' | b'@' | b'#' | b'$' | b'%' | b'^' | b'&' | b'*' | b';' | b'/' | b'|' => open,
            _ => return None,
        })
    }
}

verified_kernel! {
    #[inline]
    fn action_argument_end(s: &[u8], b: u8) -> [out: Option<usize>]
    requires [s.len() > 0, crate::lemmas_popts::action_closer(s@[0]) == Some(b)]
    ensures [crate::lemmas_popts::action_end(s@, out)] {
        let mut i = 1;
        kernel_while!([i < s.len()] invariant [
            1 <= i <= s.len(), crate::lemmas_popts::action_closer(s@[0]) == Some(b),
            forall|j: int| 0 < j < i ==> !#[trigger] crate::lemmas_popts::closes_action(s@, b, j),
        ] decreases [s.len() - i] {
            if s[i] == b && (i + 1 == s.len() || matches!(s[i + 1], b'+' | b',')) {
                return Some(i + 1);
            }
            i += 1;
        });
        None
    }
}

verified_kernel! {
    #[inline]
    fn format_range(r: Range) -> [out: String]
    requires []
    ensures [
        crate::lemmas_popts::nth_field(crate::lemmas_popts::ascii_bytes(out@)) == crate::lemmas_popts::displayed_range(r),
        forall|i: int| 0 <= i < out@.len() ==> #[trigger] crate::lemmas_popts::ascii_bytes(out@)[i] != b',',
    ] {
        if r.begin == -1 || r.begin == r.end && r.begin != 0 {
            let out = render_decimal(r.begin);
            kernel_proof! { crate::lemmas_popts::rendered_singleton(out@, r); }
            return out;
        }
        let mut out = if r.begin != 0 { render_decimal(r.begin) } else { String::new() };
        kernel_with_snapshot!(left = [out@] {
            out.push('.');
            out.push('.');
            kernel_proof! { assert(out@ =~= left + seq!['.', '.']); }
            let _right = if r.end != 0 {
                let right = render_decimal(r.end);
                out.push_str(&right);
                right
            } else {
                String::new()
            };
            kernel_proof! {
                assert(out@ =~= left + seq!['.', '.'] + _right@);
                crate::lemmas_popts::rendered_interval(out@, left, _right@, r);
            }
        });
        out
    }
}

verified_kernel! {
    #[inline]
    fn render_decimal(n: i64) -> [out: String]
    requires []
    ensures [crate::lemmas_popts::decimal_rendered(out@, n)] {
        let abs = if n < 0 { (-(n as i128)) as u64 } else { n as u64 };
        let mut remaining = abs;
        let mut buf = [0u8; 21];
        let mut p = buf.len();
        kernel_proof! {
            use crate::lemmas_popts::{magnitude, ten_power};
            assert(ten_power(21 - p) == 1);
            assert(magnitude(buf@.skip(p as int), 0, 21 - p) == 0);
        }
        kernel_while!([remaining != 0 || p == 21] invariant [
            1 <= p <= 21, remaining <= abs, p == 21 ==> remaining == abs,
            remaining == 0 && p < 21 && buf@[p as int] == b'0' ==> abs == 0 && p == 20,
            abs == if n < 0 { -(n as int) } else { n as int },
            abs as int == remaining * crate::lemmas_popts::ten_power(21 - p) + crate::lemmas_popts::magnitude(buf@.skip(p as int), 0, 21 - p),
            forall|i: int| p <= i < 21 ==> crate::lemmas_popts::digit(#[trigger] buf@[i]),
        ] decreases [p] {
            let q = remaining / 10;
            let d = (remaining % 10) as u8 + b'0';
            kernel_proof! {
                use crate::lemmas_popts::{digit, magnitude, magnitude_monotone, ten_power};
                let s = buf@.skip(p as int);
                assert forall|j: int| 0 <= j < s.len() implies digit(#[trigger] s[j]) by {
                    assert(s[j] == buf@[p + j]);
                }
                magnitude_monotone(s, 0, 0, s.len() as int);
                if p == 1 {
                    assert(ten_power(20) == 100000000000000000000int) by { reveal_with_fuel(ten_power, 22); }
                    assert(remaining > 0);
                    assert(remaining * 100000000000000000000int > u64::MAX as int);
                    assert(false);
                }
            }
            kernel_with_snapshot!(old_buf = [buf@] {
                p -= 1;
                buf[p] = d;
                kernel_proof! {
                    use crate::lemmas_popts::{magnitude, prepend_digit, rebalance_decimal, ten_power};
                    let tail = old_buf.skip(p + 1);
                    assert(buf@.skip(p as int) =~= seq![d] + tail);
                    prepend_digit(tail, d, 20 - p);
                    rebalance_decimal(abs as int, remaining as int, q as int, d as int - b'0', ten_power(20 - p),
                        magnitude(tail, 0, 20 - p), ten_power(21 - p));
                    assert(q == 0 ==> d != b'0' || abs == 0);
                    assert(abs == 0 ==> p == 20);
                }
            });
            remaining = q;
        });
        kernel_with_snapshot!(digits = [buf@.skip(p as int)] {
            if n < 0 {
                p -= 1;
                buf[p] = b'-';
            }
            let bytes = &buf[p..];
            let mut out = String::with_capacity(bytes.len());
            verified_for!(b in bytes.iter(), seen, invariant [
                out@ == Seq::new(seen.index@ as nat, |i: int| bytes@[i] as char),
            ] {
                out.push(*b as char);
                kernel_proof! {
                    assert(*b == bytes@[seen.index@]);
                    assert(out@ =~= Seq::new((seen.index@ + 1) as nat, |i: int| bytes@[i] as char));
                }
            });
            kernel_proof! {
                use crate::lemmas_popts::{ascii_bytes, magnitude, rebase_magnitude};
                if n < 0 {
                    assert(bytes@ =~= seq![b'-'] + digits);
                    assert(bytes@.skip(1) =~= digits);
                    rebase_magnitude(bytes@, 1, bytes.len() as int);
                } else {
                    assert(bytes@ == digits);
                }
                assert(ascii_bytes(out@) =~= bytes@);
                let start = if n < 0 { 1int } else { 0int };
                assert forall|i: int| start <= i < out@.len() implies '0' <= #[trigger] out@[i] <= '9' by {
                    assert(out@[i] == bytes@[i] as char);
                    assert(bytes@[i] == digits[i - start]);
                }
            }
            out
        })
    }
}

verified_kernel! {
    #[inline]
    fn format_range_list(ranges: &[Range]) -> [out: String]
    requires []
    ensures [crate::lemmas_popts::nth(crate::lemmas_popts::ascii_bytes(out@)) == crate::lemmas_popts::displayed_list(ranges@)] {
        let mut out = String::new();
        kernel_proof! {
            use crate::lemmas_popts::{ascii_bytes, displayed_list, dot_choice, nth_one};
            reveal(displayed_list);
            assert(ranges@.take(0) =~= Seq::<Range>::empty());
            dot_choice(ascii_bytes(out@), 0);
            nth_one(ascii_bytes(out@));
        }
        verified_for!(pair in ranges.iter().enumerate(), seen, invariant [
            crate::lemmas_popts::nth(crate::lemmas_popts::ascii_bytes(out@)) == crate::lemmas_popts::displayed_list(ranges@.take(seen.index@)),
            seen.index@ == 0 ==> out@.len() == 0,
        ] {
            let (i, range) = pair;
            let part = format_range(*range);
            kernel_with_snapshot!(prefix = [out@] {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&part);
                kernel_proof! {
                    use crate::lemmas_popts::{ascii_bytes, ascii_join, nth_one, nth_append, displayed_push};
                    assert(i == seen.index@);
                    assert(*range == ranges@[i as int]);
                    if i == 0 {
                        assert(out@ =~= part@);
                        nth_one(ascii_bytes(out@));
                    } else {
                        ascii_join(prefix, seq![',']);
                        ascii_join(prefix.push(','), part@);
                        assert(prefix.push(',') =~= prefix + seq![',']);
                        assert(ascii_bytes(seq![',']) =~= seq![b',']);
                        nth_append(ascii_bytes(prefix), ascii_bytes(part@));
                    }
                    displayed_push(ranges@.take(i as int), *range);
                    assert(ranges@.take(i as int).push(*range) =~= ranges@.take(i + 1));
                }
            });
        });
        kernel_proof! { assert(ranges@.take(ranges.len() as int) =~= ranges@); }
        out
    }
}

verified_kernel! {
    #[inline]
    fn query_piece(s: &[u8]) -> [out: (usize, bool)]
    requires []
    ensures [crate::lemmas_popts::query_piece(s@, out.0 as int, out.1)] {
        let mut changed = false;
        let mut escaped = false;
        verified_for!(pair in s.iter().enumerate(), seen, invariant [
            escaped == (seen.index@ > 0 && s@[seen.index@ - 1] == b'\\'),
            forall|j: int| 0 <= j < seen.index@ ==> !#[trigger] crate::lemmas_popts::bare_space(s@, j),
            changed == exists|j: int| 0 <= j < seen.index@ && #[trigger] crate::lemmas_popts::query_change(s@, j),
        ] {
            let (i, b) = pair;
            kernel_proof! { assert(i == seen.index@ && *b == s@[i as int]); }
            if *b == b' ' && !escaped {
                return (i, changed);
            }
            changed |= matches!(*b, b' ' | b'\t');
            escaped = *b == b'\\';
            kernel_proof! {
                use crate::lemmas_popts::{bare_space, query_change};
                let j = i as int;
                assert(!bare_space(s@, j));
                assert(query_change(s@, j) == matches!(*b, b' ' | b'\t'));
                if exists|k: int| 0 <= k < j + 1 && #[trigger] query_change(s@, k) {
                    let k = choose|k: int| 0 <= k < j + 1 && #[trigger] query_change(s@, k);
                    assert(changed);
                }
                assert((exists|k: int| 0 <= k < j + 1 && #[trigger] query_change(s@, k)) == changed);
            }
        });
        (s.len(), changed)
    }
}

verified_kernel! {
    #[inline]
    fn query_unescape(s: &[u8]) -> [out: Vec<u8>]
    requires []
    ensures [out@ == crate::lemmas_popts::query_text(s@, s.len() as int)] {
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        kernel_while!([i < s.len()] invariant [
            i <= s.len(), out@ == crate::lemmas_popts::query_text(s@, i as int),
            !(0 < i < s.len() && s@[i - 1] == b'\\' && s@[i as int] == b' '),
        ] decreases [s.len() - i] {
            let b = s[i];
            if b == b'\\' && i + 1 < s.len() && s[i + 1] == b' ' {
                out.push(b' ');
                i += 2;
            } else {
                out.push(if b == b'\t' { b' ' } else { b });
                i += 1;
            }
        });
        out
    }
}

verified_kernel! {
    #[inline]
    fn term_operands(s: &[u8], fuzzy: bool) -> [out: (usize, usize, TermType, bool)]
    requires []
    ensures [out == crate::lemmas_popts::operator(s@, fuzzy), out.0 <= out.1 <= s.len()] {
        use TermType::*;
        let mut typ = if fuzzy { Fuzzy } else { Exact };
        let inv = !s.is_empty() && s[0] == b'!';
        let mut start = inv as usize;
        let mut end = s.len();
        if inv {
            typ = Exact;
        }
        if end - start > 1 && s[end - 1] == b'$' {
            end -= 1;
            typ = Suffix;
        }
        if start < end && s[start] == b'\'' {
            start += 1;
            if end - start > 1 && s[end - 1] == b'\'' {
                end -= 1;
                typ = ExactBoundary;
            } else {
                typ = if fuzzy && !inv { Exact } else { Fuzzy };
            }
        } else if start < end && s[start] == b'^' {
            start += 1;
            typ = if matches!(typ, Suffix) { Equal } else { Prefix };
        }
        (start, end, typ, inv)
    }
}

verified_kernel! {
    #[inline]
    fn term_group(have_term: bool, after_bar: bool, pending_split: bool, bar: bool, empty: bool) -> [out: (bool, bool, bool, bool)]
    requires []
    ensures [
        out.2 == (have_term && !after_bar && bar),
        out.0 == (!empty && !out.2),
        out.1 == (out.0 && pending_split),
        out.3 == (!out.2 && (!empty || pending_split)),
    ] {
        if have_term && !after_bar && bar {
            (false, false, true, false)
        } else if empty {
            (false, false, false, pending_split)
        } else {
            (true, pending_split, false, true)
        }
    }
}

verified_kernel! {
    #[inline]
    fn append_http_body(body: &mut Vec<u8>, line: &[u8], limit: usize) -> [out: ()]
    requires [old(body).len() <= limit]
    ensures [
        final(body).len() <= limit,
        final(body)@ == (old(body)@ + line@).take(vstd::math::min(limit as int, old(body).len() + line.len())),
    ] {
        let room = limit - body.len();
        let take = if room < line.len() { room } else { line.len() };
        kernel_with_snapshot!(prefix = [body@] {
            body.extend_from_slice(&line[..take]);
            kernel_proof! {
                assert(body@ =~= (prefix + line@).take(vstd::math::min(limit as int, prefix.len() + line.len())));
            }
        });
    }
}

verified_kernel! {
    #[inline]
    fn scanner_capacity(current: usize, max: usize) -> [out: usize]
    requires []
    ensures [out == vstd::math::min(2 * current, max as int), 0 < current < max ==> current < out <= max] {
        if current > max / 2 { max } else { 2 * current }
    }
}

verified_kernel! {
    #[inline]
    fn trim_line_edges(body: &[u8], cr: bool) -> [out: &[u8]]
    requires []
    ensures [crate::lemmas_popts::trimmed_body(body@, out@, cr)] {
        let mut lo = 0;
        let mut hi = body.len();
        kernel_while!([lo < hi && (body[lo] == b'\n' || cr && body[lo] == b'\r')] invariant [
            lo <= hi == body.len(),
            forall|i: int| 0 <= i < lo ==> crate::lemmas_popts::line_break(#[trigger] body@[i], cr),
        ] decreases [hi - lo] {
            lo += 1;
        });
        kernel_while!([lo < hi && (body[hi - 1] == b'\n' || cr && body[hi - 1] == b'\r')] invariant [
            lo <= hi <= body.len(), lo < hi ==> !crate::lemmas_popts::line_break(body@[lo as int], cr),
            forall|i: int| 0 <= i < lo || hi <= i < body.len() ==> crate::lemmas_popts::line_break(#[trigger] body@[i], cr),
        ] decreases [hi - lo] {
            hi -= 1;
        });
        kernel_proof! { assert(crate::lemmas_popts::body_bounds(body@, lo as int, hi as int, cr)); }
        &body[lo..hi]
    }
}

verified_kernel! {
    #[inline]
    fn radix_digit(b: u8, hex: bool) -> [out: bool]
    requires []
    ensures [out == crate::lemmas_popts::radix_digit(b, hex)] {
        b.is_ascii_digit() || hex && matches!(b, b'a'..=b'f' | b'A'..=b'F')
    }
}

verified_kernel! {
    #[inline]
    fn digit_end(s: &[u8], start: usize, hex: bool, separators: bool) -> [end: usize]
    requires [start <= s.len()]
    ensures [
        crate::lemmas_popts::digit_span(s@, start as int, end as int, hex, separators),
        end as int == crate::lemmas_popts::run_end(s@, start as int, hex, separators),
    ] {
        let mut i = start;
        kernel_while!([i < s.len()] invariant [
            crate::lemmas_popts::digit_lexeme(s@, start as int, i as int, hex, separators),
            start <= i <= s.len(),
        ] decreases [s.len() - i] {
            if radix_digit(s[i], hex) {
                i += 1;
            } else if separators && i != start && s[i] == b'_' && i + 1 < s.len() && radix_digit(s[i + 1], hex) {
                i += 2;
            } else {
                kernel_proof! { crate::lemmas_popts::run_choice(s@, start as int, i as int, hex, separators); }
                return i;
            }
        });
        kernel_proof! { crate::lemmas_popts::run_choice(s@, start as int, i as int, hex, separators); }
        i
    }
}

verified_kernel! {
    #[inline]
    fn numeric_sign(s: &[u8], start: usize) -> [out: usize]
    requires [start <= s.len()]
    ensures [out == crate::lemmas_popts::numeric_sign(s@, start as int), start <= out <= s.len()] {
        start + (start < s.len() && matches!(s[start], b'+' | b'-')) as usize
    }
}

type HexParts = (usize, usize, usize);

verified_kernel! {
    #[inline]
    fn float_lexeme(s: &[u8]) -> [out: Option<Option<HexParts>>]
    requires []
    ensures [
        out == crate::lemmas_popts::float_lexeme(s@),
        match out {
            Some(Some((start, end, exp))) => start < end < exp < s.len() && end + 1 == exp
                && forall|j: int| start <= j < end ==> crate::lemmas_popts::mantissa_byte(#[trigger] s@[j]),
            _ => true,
        },
    ] {
        let p = numeric_sign(s, 0);
        let hex = s.len() - p >= 2 && s[p] == b'0' && matches!(s[p + 1], b'x' | b'X');
        let start = if hex { p + 2 } else { p };
        let base_sep = hex && start < s.len() && s[start] == b'_';
        let left = start + base_sep as usize;
        let dot = digit_end(s, left, hex, true);
        let point = dot < s.len() && s[dot] == b'.';
        let end = if point { digit_end(s, dot + 1, hex, true) } else { dot };
        if dot == left && (base_sep || !point || end == dot + 1) {
            return None;
        }
        if !hex && end == s.len() {
            return Some(None);
        }
        if end == s.len() || !(if hex { matches!(s[end], b'p' | b'P') } else { matches!(s[end], b'e' | b'E') }) {
            return None;
        }
        let exp = numeric_sign(s, end + 1);
        if exp == s.len() || digit_end(s, exp, false, true) != s.len() {
            None
        } else if hex {
            Some(Some((start, end, end + 1)))
        } else {
            Some(None)
        }
    }
}

verified_constants! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum BorderCode {
        Line,
        Inline,
        Rounded,
        Sharp,
        Bold,
        Block,
        ThinBlock,
        Double,
        Dashed,
        Horizontal,
        Vertical,
        Top,
        Bottom,
        Left,
        Right,
        NoBorder,
        Default,
    }
}

verified_kernel! {
    #[inline]
    fn border_code(s: &str, optional: bool) -> [out: Option<BorderCode>]
    requires []
    ensures [out == crate::lemmas_popts::border_code(s@, optional)] {
        use BorderCode::*;
        Some(if s == "line" { Line } else if s == "inline" { Inline } else if s == "rounded" { Rounded } else if s == "sharp" { Sharp } else if s == "bold" { Bold } else if s == "block" { Block } else if s == "thinblock" { ThinBlock } else if s == "double" { Double } else if s == "dashed" { Dashed } else if s == "horizontal" { Horizontal } else if s == "vertical" { Vertical } else if s == "top" { Top } else if s == "bottom" { Bottom } else if s == "left" { Left } else if s == "right" { Right } else if s == "none" { NoBorder } else if optional && s.is_empty() { Default } else { return None })
    }
}

verified_kernel! {
    #[inline]
    fn preview_sep_at(s: &[u8], start: usize, separator: bool) -> [out: usize]
    requires [start <= s.len()]
    ensures [crate::lemmas_popts::first_preview(s@, start as int, out as int, separator)] {
        let mut i = start;
        kernel_while!([i < s.len()] invariant [
            start <= i <= s.len(),
            forall|j: int| start <= j < i ==> crate::lemmas_popts::preview_sep(#[trigger] s@[j]) != separator,
        ] decreases [s.len() - i] {
            if matches!(s[i], b':' | b',') == separator {
                return i;
            }
            i += 1;
        });
        s.len()
    }
}

verified_kernel! {
    #[inline]
    fn preview_alternative(s: &[u8], start: usize) -> [out: Option<(usize, usize)>]
    requires [start <= s.len()]
    ensures [match out {
        Some((open, close)) => crate::lemmas_popts::alternative_at(s@, start as int, open as int, close as int),
        None => !(exists|o: int, c: int| #[trigger] crate::lemmas_popts::alternative_at(s@, start as int, o, c)),
    }] {
        if s.len() - start < 2 || s[start] != b'<' || !matches!(s[start + 1], b'1'..=b'9') {
            return None;
        }
        let open = digit_end(s, start + 1, false, false);
        kernel_proof! {
            use crate::lemmas_popts::alternative_at;
            assert forall|o: int, c: int| #[trigger] alternative_at(s@, start as int, o, c) implies o == open by {
                if o < open {
                    assert(s@[o] == b'(');
                } else if open < o {
                    assert(crate::lemmas_popts::digit(s@[open as int]));
                }
            };
        }
        if open == s.len() || s[open] != b'(' {
            return None;
        }
        let mut close = open + 1;
        kernel_while!([close < s.len() && !matches!(s[close], b')' | b'<')] invariant [
            0 <= start < open < close <= s.len(),
            s@[start as int] == b'<', s@[open as int] == b'(', b'1' <= s@[start + 1] <= b'9',
            forall|i: int| start + 1 <= i < open ==> crate::lemmas_popts::digit(#[trigger] s@[i]),
            forall|i: int| open + 1 <= i < close ==> !crate::lemmas_popts::alternative_stop(#[trigger] s@[i]),
            forall|o: int, c: int| #[trigger] crate::lemmas_popts::alternative_at(s@, start as int, o, c) ==> o == open,
        ] decreases [s.len() - close] {
            close += 1;
        });
        kernel_proof! {
            use crate::lemmas_popts::alternative_at;
            assert forall|o: int, c: int| #[trigger] alternative_at(s@, start as int, o, c) implies c == close by {
                if c < close { assert(s@[c] == b')'); }
                if close < c { assert(!crate::lemmas_popts::alternative_stop(s@[close as int])); }
            };
        }
        if close == open + 1 || close == s.len() || s[close] != b')' { None } else { Some((open, close)) }
    }
}

verified_kernel! {
    #[inline]
    fn preview_size_token(s: &[u8]) -> [out: bool]
    requires []
    ensures [out == crate::lemmas_popts::preview_size(s@)] {
        if s.is_empty() {
            return false;
        }
        let i = digit_end(s, 0, false, false);
        kernel_proof! {
            if crate::lemmas_popts::preview_size(s@) {
                use crate::lemmas_popts::digit;
                let end = s.len() as int - if s@.last() == b'%' { 1int } else { 0int };
                if i < end { assert(digit(s@[i as int])); }
            }
        }
        i != 0 && (i == s.len() || i + 1 == s.len() && s[i] == b'%')
    }
}

verified_kernel! {
    #[inline]
    fn preview_header_token(s: &[u8]) -> [out: bool]
    requires []
    ensures [out == crate::lemmas_popts::preview_header(s@)] {
        if s.len() < 2 || s[0] != b'~' || s.len() != 2 && s[1] == b'0' {
            return false;
        }
        let i = digit_end(s, 1, false, false);
        kernel_proof! {
            if crate::lemmas_popts::preview_header(s@) && i < s.len() { assert(crate::lemmas_popts::digit(s@[i as int])); }
        }
        i == s.len()
    }
}

verified_kernel! {
    #[inline]
    fn preview_offset_token(s: &[u8]) -> [out: bool]
    requires []
    ensures [out == crate::lemmas_popts::preview_offset(s@)] {
        let mut p = 0;
        if s.len() >= 2 && s[0] == b'+' && s[1] == b'{' {
            let end = if s.len() > 2 && s[2] == b'n' { 3 } else {
                let start = 2 + (s.len() > 2 && s[2] == b'-') as usize;
                let end = digit_end(s, start, false, false);
                if start == end { return false; }
                end
            };
            if end == s.len() || s[end] != b'}' {
                return false;
            }
            p = end + 1;
        }
        kernel_while!([s.len() - p >= 2 && matches!(s[p], b'+' | b'-') && s[p + 1].is_ascii_digit()] invariant [
            p <= s.len(), crate::lemmas_popts::preview_offsets(s@, p as int) == crate::lemmas_popts::preview_offset(s@),
        ] decreases [s.len() - p] {
            let next = digit_end(s, p + 1, false, false);
            kernel_proof! { reveal(crate::lemmas_popts::preview_offsets); }
            p = next;
        });
        kernel_proof! { reveal(crate::lemmas_popts::preview_offsets); }
        if p == s.len() {
            return true;
        }
        let slash = p + (s[p] == b'-') as usize;
        if s.len() - slash < 2 || s[slash] != b'/' || !matches!(s[slash + 1], b'1'..=b'9') {
            return false;
        }
        let end = digit_end(s, slash + 1, false, false);
        kernel_proof! {
            if crate::lemmas_popts::simple_offset_tail(s@, p as int) && end < s.len() {
                assert(crate::lemmas_popts::digit(s@[end as int]));
            }
        }
        end == s.len()
    }
}

verified_kernel! {
    #[inline]
    fn margin_slots(count: usize) -> [out: Option<[usize; 4]>]
    requires []
    ensures [
        (1 <= count <= 4) == out.is_some(),
        out.is_some() ==> {
            let m = out.unwrap();
            m[0] == 0 && m[1] == (if count >= 2 { 1usize } else { 0usize }) && m[2] == (if count >= 3 { 2usize } else { 0usize })
                && m[3] == (if count == 4 { 3 } else { m[1] })
                && forall|i: int| 0 <= i < 4 ==> #[trigger] m[i] < count
        },
    ] {
        if count == 0 || count > 4 {
            return None;
        }
        let right = (count >= 2) as usize;
        Some([0, right, if count >= 3 { 2 } else { 0 }, if count == 4 { 3 } else { right }])
    }
}

verified_kernel! {
    #[inline]
    fn pair_cut(mask: &[u8], separator: u8) -> [out: (usize, Option<usize>)]
    requires []
    ensures [
        crate::lemmas_popts::first(mask@, separator, out.0 as int),
        match out.1 {
            Some(next) => out.0 < next <= mask.len() && next == out.0 + 1
                && mask@ == mask@.take(out.0 as int) + seq![separator] + mask@.skip(next as int),
            None => out.0 == mask.len(),
        },
    ] {
        let end = first_byte(mask, separator);
        kernel_proof! {
            if end < mask.len() {
                assert(mask@ =~= mask@.take(end as int) + seq![separator] + mask@.skip(end + 1));
            }
        }
        (end, if end < mask.len() { Some(end + 1) } else { None })
    }
}

verified_kernel! {
    #[inline]
    fn http_marker(line: &[u8], p: usize) -> [out: bool]
    requires [p <= line.len()]
    ensures [out == crate::lemmas_popts::http_marker(line@, p as int)] {
        line.len() - p >= 5 && line[p] == b' ' && line[p + 1] == b'H' && line[p + 2] == b'T'
            && line[p + 3] == b'T' && line[p + 4] == b'P'
    }
}

verified_kernel! {
    #[inline]
    fn get_request_query(line: &[u8]) -> [out: Option<&[u8]>]
    requires []
    ensures [match out {
        Some(query) => crate::lemmas_popts::get_query(line@, query@),
        None => !(exists|q: Seq<u8>| #[trigger] crate::lemmas_popts::get_query(line@, q)),
    }] {
        if line.len() < 5 || line[0] != b'G' || line[1] != b'E' || line[2] != b'T' || line[3] != b' ' || line[4] != b'/' {
            return None;
        }
        if http_marker(line, 5) {
            kernel_proof! { assert(crate::lemmas_popts::get_query(line@, Seq::<u8>::empty())); }
            return Some(&line[5..5]);
        }
        if line.len() < 6 || line[5] != b'?' {
            return None;
        }
        let mut i = 6;
        kernel_while!([i < line.len() && matches!(line[i], b'a'..=b'z' | b'0'..=b'9' | b'=' | b'&')] invariant [
            6 <= i <= line.len(), crate::lemmas_popts::get_prefix(line@), line@[5] == b'?',
            forall|j: int| 6 <= j < i ==> crate::lemmas_popts::query_parameter_byte(#[trigger] line@[j]),
        ] decreases [line.len() - i] {
            i += 1;
        });
        kernel_proof! {
            use crate::lemmas_popts::{get_query, http_marker, query_parameter_byte};
            assert forall |q: Seq<u8>| #[trigger] get_query(line@, q) implies q.len() + 6 == i by {
                let end = q.len() as int + 6;
                assert(q == line@.subrange(6, end));
                assert(http_marker(line@, end));
                if end < i {
                    assert(line@[end] == b' ');
                }
                if i < end {
                    assert(line@[i as int] == q[i - 6]);
                    assert(query_parameter_byte(q[i - 6]));
                }
            };
        }
        if i == 6 || !http_marker(line, i) {
            return None;
        }
        kernel_proof! { assert(crate::lemmas_popts::get_query(line@, line@.subrange(6, i as int))); }
        Some(&line[6..i])
    }
}

verified_kernel! {
    #[inline]
    fn shell_identifier(s: &[u8]) -> [out: bool]
    requires []
    ensures [out == crate::lemmas_popts::shell_identifier(s@)] {
        if s.is_empty() || !(s[0].is_ascii_alphabetic() || s[0] == b'_' ) {
            return false;
        }
        verified_for!(b in s.iter(), seen, invariant [
            s.len() > 0, crate::lemmas_popts::identifier_head(s@[0]),
            forall|i: int| 0 <= i < seen.index@ ==> crate::lemmas_popts::identifier_byte(#[trigger] s@[i]),
        ] {
            kernel_proof! { assert(*b == s@[seen.index@]); }
            if !(b.is_ascii_alphanumeric() || *b == b'_') {
                kernel_proof! { assert(!crate::lemmas_popts::identifier_byte(s@[seen.index@])); }
                return false;
            }
        });
        true
    }
}

verified_kernel! {
    #[inline]
    fn escape_tmux_bytes(s: &[u8]) -> [out: Vec<u8>]
    requires []
    ensures [out@ == crate::lemmas_popts::tmux_escaped(s@, s.len() as int)] {
        let mut out = Vec::with_capacity(s.len());
        kernel_proof! { reveal(crate::lemmas_popts::tmux_escaped); }
        verified_for!(pair in s.iter().enumerate(), seen, invariant [
            out@ == crate::lemmas_popts::tmux_escaped(s@, seen.index@),
        ] {
            let (i, b) = pair;
            kernel_proof! { assert(i == seen.index@ && *b == s@[i as int]); }
            kernel_with_snapshot!(before = [out@] {
                if *b == b'#' {
                    out.push(*b);
                }
                if *b == b';' && i + 1 == s.len() {
                    out.push(b'\\');
                }
                out.push(*b);
                kernel_proof! {
                    reveal(crate::lemmas_popts::tmux_escaped);
                    assert(out@ =~= before + crate::lemmas_popts::tmux_fragment(*b, i + 1 == s.len()));
                }
            });
        });
        out
    }
}

verified_kernel! {
    #[inline]
    fn tmux_cells(dim: i64, window: i32, percent: bool) -> [out: i32]
    requires []
    ensures [
        out == crate::lemmas_popts::tmux_footprint(dim as int, window as int, percent),
        window >= 3 ==> 3 <= out <= window,
        window < 3 ==> out == 3,
    ] {
        let dim = if percent { (window as i64).saturating_mul(dim) / 100 } else { dim };
        dim.min(window as i64).max(3) as i32
    }
}

verified_kernel! {
    #[inline]
    fn hex_nibble(b: u8) -> [out: u8]
    requires [crate::lemmas_popts::radix_digit(b, true)]
    ensures [out == crate::lemmas_popts::nibble(b), out <= 15] {
        if b.is_ascii_digit() { b - b'0' }
        else if b >= b'a' { b - b'a' + 10 }
        else { b - b'A' + 10 }
    }
}

verified_kernel! {
    #[inline]
    fn hex_mantissa(s: &[u8]) -> [out: (u64, i32, bool)]
    requires [forall|i: int| 0 <= i < s.len() ==> crate::lemmas_popts::mantissa_byte(#[trigger] s@[i])]
    ensures [
        out.0 < 0x1000000000000000u64,
        exists|cut: int| #[trigger] crate::lemmas_popts::hex_prefix(s@, cut, s.len() as int, out.0)
            && out.1 == crate::lemmas_popts::hex_shift(s@, s.len() as int, cut)
            && out.2 == crate::lemmas_popts::hex_tail_nonzero(s@, cut, s.len() as int),
    ] {
        let mut value = 0_u64;
        let mut shift = 0_i32;
        let mut dot = false;
        let mut sticky = false;
        kernel_with_snapshot!([cut] = [0int] {
            kernel_proof! { reveal(crate::lemmas_popts::hex_shift); }
            verified_for!(b in s.iter(), seen, invariant [
                forall|i: int| 0 <= i < s.len() ==> crate::lemmas_popts::mantissa_byte(#[trigger] s@[i]),
                value < 0x1000000000000000u64,
                dot == crate::lemmas_popts::hex_dot(s@, seen.index@),
                crate::lemmas_popts::hex_prefix(s@, cut, seen.index@, value),
                shift == crate::lemmas_popts::hex_shift(s@, seen.index@, cut),
                sticky == crate::lemmas_popts::hex_tail_nonzero(s@, cut, seen.index@),
            ] {
                kernel_proof! { assert(*b == s@[seen.index@]); }
                kernel_with_snapshot!(prior = [(value, shift, dot, sticky)] {
                    if *b == b'.' {
                        dot = true;
                    } else if *b != b'_' {
                        let d = hex_nibble(*b);
                        if value < 0x0100_0000_0000_0000 {
                            value = value * 16 + d as u64;
                            if dot { shift = clamp_option_integer(shift as i64 - 4); }
                        } else {
                            sticky |= d != 0;
                            if !dot { shift = clamp_option_integer(shift as i64 + 4); }
                        }
                    }
                    kernel_proof! {
                        use crate::lemmas_popts::{hex_prefix, hex_value, hex_shift, hex_shift_extend, hex_tail_nonzero, hex_dot, nibble, radix_digit, saturate_i32};
                        let i = seen.index@;
                        assert(*b == s@[i]);
                        let old_cut = cut;
                        assert(hex_prefix(s@, old_cut, i, prior.0));
                        assert(hex_shift(s@, i, old_cut) == prior.1);
                        let is_digit = radix_digit(*b, true);
                        assert(is_digit == (*b != b'.' && *b != b'_'));
                        let packing = prior.0 < 0x100000000000000int;
                        assert(value as int == if packing && is_digit { 16 * prior.0 + nibble(*b) } else { prior.0 as int });
                        assert(shift == saturate_i32(prior.1 as int + if !is_digit { 0int }
                            else if packing && prior.2 { -4int }
                            else if !packing && !prior.2 { 4int } else { 0int }));
                        assert(dot == hex_dot(s@, i + 1)) by {
                            if hex_dot(s@, i + 1) {
                                let j = choose|j: int| 0 <= j < i + 1 && #[trigger] s@[j] == b'.';
                                if j < i { assert(hex_dot(s@, i)); }
                            }
                        };
                        if prior.0 < 0x100000000000000int {
                            assert(cut == i);
                            hex_shift_extend(s@, i, cut);
                            cut = i + 1;
                            assert(hex_value(s@, i) == prior.0);
                            assert(hex_value(s@, cut) == if is_digit { 16 * hex_value(s@, i) + nibble(*b) } else { hex_value(s@, i) });
                        }
                        reveal(hex_shift);
                        assert(hex_prefix(s@, cut, i + 1, value));
                        assert(shift == hex_shift(s@, i + 1, cut));
                        assert(sticky == hex_tail_nonzero(s@, cut, i + 1)) by {
                            if hex_tail_nonzero(s@, cut, i + 1) {
                                let j = choose|j: int| cut <= j < i + 1 && nibble(#[trigger] s@[j]) != 0;
                                if j < i { assert(hex_tail_nonzero(s@, old_cut, i)); }
                            }
                        };
                    }
                });
            });
            kernel_proof! { assert(crate::lemmas_popts::hex_prefix(s@, cut, s.len() as int, value)); }
            (value, shift, sticky)
        })
    }
}

verified_kernel! {
    #[inline]
    fn round_hex(n: u64, drop: u64, sticky: bool) -> [out: u64]
    requires [0 < drop < 64]
    ensures [out == crate::lemmas_popts::rounded_hex(n, drop, sticky)] {
        let half = 1_u64 << (drop - 1);
        let base = n >> drop;
        kernel_proof! {
            assert(0 < half << 1 && (half << 1) == 1u64 << drop && base < u64::MAX) by (bit_vector)
                requires 0 < drop < 64, half == 1u64 << ((drop - 1) as u64), base == n >> drop;
        }
        let mask = (half << 1) - 1;
        let rem = n & mask;
        base + (rem > half || rem == half && (sticky || base % 2 == 1)) as u64
    }
}

verified_kernel! {
    #[inline]
    fn power_of_two_bits(exp: i32) -> [out: u64]
    requires [-1074 <= exp <= 1023]
    ensures [
        exp < -1022 ==> out == 1u64 << (exp + 1074) as u64,
        exp >= -1022 ==> out == ((exp + 1023) as u64) << 52,
    ] {
        if exp < -1022 { 1 << (exp + 1074) } else { ((exp + 1023) as u64) << 52 }
    }
}

verified_constants! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum HexPlan {
        Overflow,
        Zero,
        Scale { drop: u64, exponent: i32 },
    }
}

verified_kernel! {
    #[inline]
    fn hex_plan(bits: u32, shift: i32) -> [out: HexPlan]
    requires [1 <= bits <= 64]
    ensures [
        out == crate::lemmas_popts::hex_plan(bits as int, shift as int),
        match out {
            HexPlan::Scale { drop, exponent } => drop < 64 && -1074 <= exponent <= 1023,
            _ => true,
        },
    ] {
        let top = shift as i64 + bits as i64 - 1;
        if top > 1023 {
            return HexPlan::Overflow;
        }
        let drop = (bits as i64 - 53).max(-1074 - shift as i64).max(0);
        if drop >= 64 {
            HexPlan::Zero
        } else {
            HexPlan::Scale { drop: drop as u64, exponent: (shift as i64 + drop) as i32 }
        }
    }
}

verified_kernel! {
    #[inline]
    fn encode_become generics ['a]
        (command: &[u8], count: usize, get: impl Fn(usize) -> &'a [u8]) -> [out: Vec<u8>]
    ghost [entries: Seq<Seq<u8>>]
    requires [
        entries.len() == count,
        forall|i: usize| i < count ==> #[trigger] get.requires((i,)),
        forall|i: usize, s: &'a [u8]| i < count && #[trigger] get.ensures((i,), s) ==> s@ == entries[i as int],
    ]
    ensures [out@ == if command@.contains(0) { Seq::<u8>::empty() }
        else { command@ + crate::lemmas_popts::encoded_env(entries, entries.len() as int) }] {
        if command.contains(&0) {
            return Vec::new();
        }
        let mut out = command.to_vec();
        kernel_proof! {
            reveal(crate::lemmas_popts::encoded_env);
            assert(command@ =~= command@ + Seq::<u8>::empty());
        }
        let mut i = 0;
        kernel_while!([i < count] invariant [
            i <= count == entries.len(), !command@.contains(0),
            forall|j: usize| j < count ==> #[trigger] get.requires((j,)),
            forall|j: usize, s: &'a [u8]| j < count && #[trigger] get.ensures((j,), s) ==> s@ == entries[j as int],
            out@ == command@ + crate::lemmas_popts::encoded_env(entries, i as int),
        ] decreases [count - i] {
            let env = get(i);
            kernel_with_snapshot!(before = [out@] {
                if !env.contains(&0) {
                    out.push(0);
                    out.extend_from_slice(env);
                }
                kernel_proof! {
                    reveal(crate::lemmas_popts::encoded_env);
                    assert(env@ == entries[i as int]);
                    if !env@.contains(0) {
                        assert(out@ =~= before + (seq![0u8] + env@));
                        assert(out@ =~= command@ + crate::lemmas_popts::encoded_env(entries, i + 1));
                    }
                }
            });
            i += 1;
        });
        out
    }
}

verified_kernel! {
    #[inline]
    fn query_edges(s: &[u8]) -> [out: (usize, usize)]
    requires []
    ensures [
        out.0 <= out.1 <= s.len(),
        out.0 < out.1 ==> s@[out.0 as int] != b' ' && !crate::lemmas_popts::bare_space(s@, out.1 - 1),
        forall|i: int| 0 <= i < out.0 ==> #[trigger] s@[i] == b' ',
        forall|i: int| out.1 <= i < s.len() ==> crate::lemmas_popts::bare_space(s@, i),
    ] {
        let mut lo = 0;
        let mut hi = s.len();
        kernel_while!([lo < hi && s[lo] == b' '] invariant [
            lo <= hi == s.len(), forall|i: int| 0 <= i < lo ==> #[trigger] s@[i] == b' ',
        ] decreases [hi - lo] {
            lo += 1;
        });
        kernel_while!([lo < hi && s[hi - 1] == b' ' && (hi - lo == 1 || s[hi - 2] != b'\\')] invariant [
            lo <= hi <= s.len(), lo < hi ==> s@[lo as int] != b' ',
            forall|i: int| 0 <= i < lo ==> #[trigger] s@[i] == b' ',
            forall|i: int| hi <= i < s.len() ==> #[trigger] crate::lemmas_popts::bare_space(s@, i),
        ] decreases [hi - lo] {
            hi -= 1;
        });
        (lo, hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_decimal_and_formatter_cover_i64() {
        let extremes = [
            i64::MIN,
            i64::MIN + 1,
            i32::MIN as i64 - 1,
            0,
            i32::MAX as i64 + 1,
            i64::MAX - 1,
            i64::MAX,
        ];
        let mut rng = 1u64;
        for n in extremes
            .into_iter()
            .chain((-100..100).chain((0..1024).map(|_| {
                rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                rng as i64
            })))
        {
            let expected = n.to_string();
            assert_eq!(render_decimal(n), expected);
            assert_eq!(parse_i64(expected.as_bytes()), Some(n));
            assert_eq!(
                parse_option_integer(expected.as_bytes()),
                Some(n.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
            );
            assert_eq!(
                parse_i64(
                    format!("{}000{}", if n < 0 { "-" } else { "+" }, n.unsigned_abs()).as_bytes()
                ),
                Some(n)
            );
        }
        for invalid in [
            "",
            "+",
            "-",
            "++1",
            "1_0",
            "1.0",
            " 1",
            "１２",
            "9223372036854775808",
            "-9223372036854775809",
        ] {
            assert_eq!(parse_i64(invalid.as_bytes()), None, "{invalid}");
        }
        for byte in 0..=255 {
            let bytes = [byte];
            assert_eq!(
                parse_i64(&bytes),
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|s| s.parse().ok())
            );
        }
    }

    #[test]
    fn range_round_trip_with_go_normalization_and_lossy_last_field() {
        let parsed = |s: &str| parse_range_bytes(s.as_bytes()).unwrap();
        for (input, canonical) in [
            ("1..", ".."),
            ("..-1", ".."),
            ("1..-1", ".."),
            ("-1..-2", "-1"),
            ("+1..+01", "1"),
            ("-9223372036854775808..-2", "-9223372036854775808..-2"),
            ("9223372036854775807", "9223372036854775807"),
            ("-9223372036854775808", "-9223372036854775808"),
        ] {
            assert_eq!(format_range(parsed(input)), canonical);
            if input == "-1..-2" {
                assert_ne!(parsed(input), parsed(canonical));
            } else {
                assert_eq!(parsed(input), parsed(canonical));
            }
        }
        for invalid in [
            "", "0", "..0", "-1..1", "1...", "1..2..3", "1,,2", "+1..2", "1,",
        ] {
            assert!(parse_nth(invalid.as_bytes()).is_none(), "{invalid}");
        }
        let ranges = parse_nth(b"1..2,-1,..-2,-9223372036854775808,9223372036854775807").unwrap();
        assert_eq!(
            parse_nth(format_range_list(&ranges).as_bytes()),
            Some(ranges)
        );
        assert_eq!(format_range_list(&[]), "");
        assert_eq!(range_dot(b"ab..cd.."), 2);
    }

    #[test]
    fn paired_slices_partition_input_and_use_go_action_closers() {
        let mut remaining = b",alpha,,\xe9\x9b\xaa,".as_slice();
        let mut pieces = Vec::new();
        loop {
            let (end, next) = pair_cut(remaining, b',');
            pieces.push(&remaining[..end]);
            let Some(i) = next else {
                break;
            };
            assert_eq!(&remaining[end..i], b",");
            remaining = &remaining[i..];
        }
        assert_eq!(pieces.join(&b','), b",alpha,,\xe9\x9b\xaa,");
        for (arg, want) in [
            ("((inside))+,", Some("((inside))")),
            ("(outer(inner)+continued)+down", Some("(outer(inner)")),
            ("{a}+next", Some("{a}")),
            ("[a],next", Some("[a]")),
            ("<a>+next", Some("<a>")),
            ("/a/,next", Some("/a/")),
            ("(a)x", None),
            ("(missing", None),
        ] {
            let close = action_closing_byte(arg.as_bytes()[0]).unwrap();
            assert_eq!(
                action_argument_end(arg.as_bytes(), close).map(|end| &arg[..end]),
                want
            );
        }
        assert_eq!(action_closing_byte(b' '), None);
    }

    #[test]
    fn numeric_float_lexer_agrees_with_previous_grammar() {
        let d = r"[0-9](?:_?[0-9])*";
        let h = r"[0-9a-f](?:_?[0-9a-f])*";
        let re = regex::Regex::new(&format!(r"(?i)^[+-]?(?:({d}(?:\.(?:{d})?)?|\.{d})(?:e[+-]?{d})?|0x(_?{h}(?:\.(?:{h})?)?|\.{h})p([+-]?{d}))$")).unwrap();
        let compare = |s: &str| {
            let expected = re.captures(s).map(|caps| {
                caps.get(2)
                    .zip(caps.get(3))
                    .map(|(a, b)| (a.start(), a.end(), b.start()))
            });
            assert_eq!(float_lexeme(s.as_bytes()), expected, "{s}");
        };
        for s in [
            "",
            ".1e+2",
            "1.e-02",
            "-1_0e2_0",
            "0x_a.b_cdP+2_0",
            "0X.FP-1",
            "0x1.p1",
            "0x_.1p2",
            "0xAp2__0",
            "0x1",
            "0x1p+",
            "1.\n",
            "1__2",
            "0x1pµ",
        ] {
            compare(s);
        }
        for sign in ["", "+", "-"] {
            for base in ["", "0x", "0X"] {
                for sig in [
                    "1", "A", "_A", ".1", "_.1", "0.0", "a_2.", "0__f", ".", "2._e", "0_2.2_3",
                    "a.f",
                ] {
                    for exp in ["", "E1", "e+_1", "p+1", "p-1", "P", "P0_0"] {
                        compare(&format!("{sign}{base}{sig}{exp}"));
                    }
                }
            }
        }
        assert_eq!(numeric_sign(b"-1", 0), 1);
        assert_eq!(digit_end(b"b_F__D", 0, true, true), 3);
        assert!(!radix_digit(b'g', true));
    }

    #[test]
    fn hex_integer_mantissa_and_ties_at_subnormal_scale() {
        assert_eq!(hex_mantissa(b"_A.b_cd"), (0xabcd, -12, false));
        assert_eq!(hex_nibble(b'F'), 15);
        assert_eq!(hex_mantissa(b"1000000000000000.8"), (1 << 56, 4, true));
        assert_eq!(hex_mantissa(b".10000000000000000"), (1 << 56, -60, false));
        assert_eq!(round_hex(10, 2, false), 2);
        assert_eq!(round_hex(10, 2, true), 3);
        assert_eq!(round_hex(14, 2, false), 4);
        assert_eq!(round_hex(1 << 62, 63, false), 0);
        assert_eq!(round_hex(1 << 62, 63, true), 1);
        assert_eq!(
            hex_plan(1, -1075),
            HexPlan::Scale {
                drop: 1,
                exponent: -1074
            }
        );
        assert_eq!(hex_plan(1, i32::MIN), HexPlan::Zero);
        assert_eq!(hex_plan(53, i32::MAX), HexPlan::Overflow);
        assert_eq!(power_of_two_bits(-1074), 1);
        assert_eq!(power_of_two_bits(-1023), 1 << 51);
        assert_eq!(power_of_two_bits(-1022), f64::MIN_POSITIVE.to_bits());
        assert_eq!(power_of_two_bits(1023), 0x7fe0_0000_0000_0000);
    }

    #[test]
    fn preview_grammars_match_original_regexes() {
        let size = regex::Regex::new(r"^[0-9]+%?$").unwrap();
        let header = regex::Regex::new(r"^~(0|[1-9][0-9]*)$").unwrap();
        let offset =
            regex::Regex::new(r"^(\+\{(-?[0-9]+|n)\})?([+-][0-9]+)*(-?/[1-9][0-9]*)?$").unwrap();
        for a in [
            "", "+{n}", "+{-5}", "+{0}", "+{+1}", "+{é}", "+{", "~", "-", "%",
        ] {
            for b in ["", "-4+4-1", "+4", "-000", "++5", "1", "01", "0", "100"] {
                for c in ["", "/7", "-/8", "-/01", "-0", "%", "/0", "\n", "abc"] {
                    let s = format!("{a}{b}{c}");
                    assert_eq!(preview_size_token(s.as_bytes()), size.is_match(&s), "{s:?}");
                    assert_eq!(
                        preview_header_token(s.as_bytes()),
                        header.is_match(&s),
                        "{s:?}"
                    );
                    assert_eq!(
                        preview_offset_token(s.as_bytes()),
                        offset.is_match(&s),
                        "{s:?}"
                    );
                }
            }
        }
        let tokens = regex::Regex::new(r"[:,]*(<([1-9][0-9]*)\(([^)<]+)\)|[^,:]+)").unwrap();
        for s in [
            "",
            ":,,,",
            "left,70%,<40(right,40%)nowrap",
            "<5(é:up):left",
            "<5(<not-an-alt),left",
            "<1(),wrapped",
            "<00(x),45%",
            "<1(a)b:c",
        ] {
            let expected: Vec<_> = tokens
                .captures_iter(s)
                .map(|c| c.get(1).unwrap().as_str())
                .collect();
            let mut got = Vec::new();
            let mut end = 0;
            while end < s.len() {
                let start = preview_sep_at(s.as_bytes(), end, false);
                if start == s.len() {
                    break;
                }
                end = preview_alternative(s.as_bytes(), start).map_or_else(
                    || preview_sep_at(s.as_bytes(), start, true),
                    |(_, close)| close + 1,
                );
                got.push(&s[start..end]);
            }
            assert_eq!(got, expected, "{s}");
        }
        assert_eq!(margin_slots(1), Some([0; 4]));
        assert_eq!(margin_slots(2), Some([0, 1, 0, 1]));
        assert_eq!(margin_slots(3), Some([0, 1, 2, 1]));
        assert_eq!(margin_slots(4), Some([0, 1, 2, 3]));
        assert_eq!(margin_slots(0), None);
        assert_eq!(margin_slots(5), None);
        assert_eq!(border_code("thinblock", false), Some(BorderCode::ThinBlock));
        assert_eq!(border_code("", true), Some(BorderCode::Default));
        assert_eq!(border_code("", false), None);
        assert_eq!(border_code("Line", true), None);
    }

    #[test]
    fn query_words_preserve_pieces_and_strip_only_recognized_syntax() {
        let s = b"  foo\\   ";
        let (lo, hi) = query_edges(s);
        assert_eq!(&s[lo..hi], b"foo\\ ");
        assert_eq!(query_edges(b"   "), (3, 3));
        for query in [
            "",
            "'abc' \\ é \\ ",
            "a\\ b | !c$",
            "x\ty\t z",
            "\\\\  \\ z",
            "! ! | | a",
            "猫\\ 犬 |_| 寅\t丑",
        ] {
            let expected: Vec<_> = query
                .replace("\\ ", "\t")
                .split(' ')
                .filter(|t| !t.is_empty())
                .map(|t| t.replace('\t', " "))
                .collect();
            let mut rest = query.trim_start_matches(' ');
            let mut words = Vec::new();
            while !rest.is_empty() {
                let (end, changed) = query_piece(rest.as_bytes());
                let piece = &rest[..end];
                assert_eq!(changed, piece.contains('\t') || piece.contains("\\ "));
                words.push(String::from_utf8(query_unescape(piece.as_bytes())).unwrap());
                rest = rest[end..].trim_start_matches(' ');
            }
            assert_eq!(words, expected, "{query:?}");
        }
        assert_eq!(term_operands(b"!^x$", true), (2, 3, TermType::Equal, true));
        assert_eq!(
            term_operands(b"'ab'$", true),
            (1, 3, TermType::ExactBoundary, false)
        );
        assert_eq!(term_operands(b"!'", true), (2, 2, TermType::Fuzzy, true));
        assert_eq!(term_operands(b"$", true), (0, 1, TermType::Fuzzy, false));
        assert_eq!(
            term_group(true, false, true, true, false),
            (false, false, true, false)
        );
        assert_eq!(
            term_group(true, true, false, true, false),
            (true, false, false, true)
        );
        assert_eq!(
            term_group(true, false, true, false, true),
            (false, false, false, true)
        );
    }

    #[test]
    fn request_lengths_buffers_and_key_equality() {
        let max = 1_048_576;
        for (text, result) in [
            ("+01", Some(1)),
            ("1048576", Some(max)),
            ("1048577", None),
            ("-0", None),
            ("0", None),
            ("1_0", None),
            (" 1", None),
            ("18446744073709551616", None),
        ] {
            assert_eq!(content_length(text.as_bytes(), max), result, "{text}");
        }
        assert!(!request_buffer_done(false, 0, 10, 10));
        assert!(request_buffer_done(false, 1, usize::MAX, usize::MAX));
        assert!(request_buffer_done(true, 0, 0, 1));
        assert_eq!(scanner_capacity(4096, 65536), 8192);
        assert_eq!(scanner_capacity(32769, 65536), 65536);
        assert_eq!(scanner_capacity(usize::MAX, usize::MAX), usize::MAX);
        let mut body = b"abc".to_vec();
        append_http_body(&mut body, b"de\r\n", 5);
        append_http_body(&mut body, b"discarded", 5);
        assert_eq!(body, b"abcde");
        assert_eq!(trim_line_edges(b"\r\nabc\n\r", true), b"abc");
        assert_eq!(trim_line_edges(b"\n\n\rabc\r\n", false), b"\rabc\r");
        let original: Vec<_> = (0..=255).collect();
        assert!(key_matches(&original, &original));
        assert!(!key_matches(&original, &original[..255]));
        for i in 0..original.len() {
            let mut different = original.clone();
            different[i] ^= 0x80;
            assert!(!key_matches(&original, &different));
        }
        assert!(http_marker(b" HTTP/1.1", 0));
        assert_eq!(get_request_query(b"GET / HTTP/1.1"), Some(b"".as_slice()));
        assert_eq!(
            get_request_query(b"GET /?limit=2&offset=3 HTTP/1.1"),
            Some(b"limit=2&offset=3".as_slice())
        );
        for line in [
            "GET /? HTTP/1.1",
            "GET /?Limit=2 HTTP/1.1",
            "GET /?limit=-1 HTTP/1.1",
            "POST / HTTP/1.1",
        ] {
            assert_eq!(get_request_query(line.as_bytes()), None);
        }
    }

    #[test]
    fn history_trimming_and_pane_and_proxy_boundaries() {
        assert_eq!(history_previous(0), 0);
        assert_eq!(history_previous(usize::MAX), usize::MAX - 1);
        assert_eq!(history_next(2, 3), 3);
        assert_eq!(history_next(usize::MAX, usize::MAX), usize::MAX);
        assert_eq!(history_excess(4, 0), 4);
        assert_eq!(history_excess(10, 4), 6);
        assert_eq!(history_excess(2, 4), 0);
        for dim in [i64::MIN, -1, 0, 3, 17, i64::MAX] {
            for window in [i32::MIN, 0, 2, 3, 30, i32::MAX] {
                let p = (i128::from(dim) * i128::from(window))
                    .clamp(i64::MIN as i128, i64::MAX as i128)
                    / 100;
                assert_eq!(
                    tmux_cells(dim, window, true),
                    p.clamp(i128::MIN, window as i128).max(3) as i32
                );
                assert_eq!(
                    tmux_cells(dim, window, false),
                    dim.min(window as i64).max(3) as i32
                );
            }
        }
        assert_eq!(escape_tmux_bytes(b"\xff#;##;"), b"\xff##;####\\;");
        assert!(shell_identifier(b"_A_0"));
        for name in ["", "0A", "A-B", "A.0", "é", "A=0"] {
            assert!(!shell_identifier(name.as_bytes()));
        }
        let env: [&[u8]; 4] = [b"A=1", b"X=\0X", b"", b"B=\xff"];
        assert_eq!(
            encode_become(b"cmd", env.len(), |i| env[i]),
            b"cmd\0A=1\0\0B=\xff"
        );
        assert!(encode_become(b"a\0b", env.len(), |i| env[i]).is_empty());
    }
}
