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
            match part {
                Some(r) => ranges.push(r),
                None => return None,
            }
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
        match parse_i64(s) {
            Some(n) => Some(clamp_option_integer(n)),
            None => None,
        }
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
        let mut diff = 0u8;
        let mut i = 0;
        kernel_while!([i < expected.len()] invariant [
            expected.len() == actual.len(), i <= expected.len(),
            (diff == 0) == (forall|j: int| 0 <= j < i ==> #[trigger] expected@[j] == actual@[j]),
        ] decreases [expected.len() - i] {
            let a = expected[i];
            let b = actual[i];
            let next = diff | (a ^ b);
            kernel_proof! {
                assert((next == 0) == (diff == 0 && a == b)) by (bit_vector)
                    requires next == diff | (a ^ b);
            }
            diff = std::hint::black_box(next);
            i += 1;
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
            if r.end != 0 {
                let right = render_decimal(r.end);
                out.push_str(&right);
                kernel_proof! { crate::lemmas_popts::rendered_interval(out@, left, right@, r); }
            } else {
                kernel_proof! {
                    assert(out@ =~= left + seq!['.', '.'] + Seq::<char>::empty());
                    crate::lemmas_popts::rendered_interval(out@, left, Seq::empty(), r);
                }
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
    fn trim_http_body(body: &[u8]) -> [out: &[u8]]
    requires []
    ensures [crate::lemmas_popts::trimmed_body(body@, out@)] {
        let mut lo = 0;
        let mut hi = body.len();
        kernel_while!([lo < hi && matches!(body[lo], b'\r' | b'\n')] invariant [
            lo <= hi == body.len(),
            forall|i: int| 0 <= i < lo ==> crate::lemmas_popts::line_break(#[trigger] body@[i]),
        ] decreases [hi - lo] {
            lo += 1;
        });
        kernel_while!([lo < hi && matches!(body[hi - 1], b'\r' | b'\n')] invariant [
            lo <= hi <= body.len(), lo < hi ==> !crate::lemmas_popts::line_break(body@[lo as int]),
            forall|i: int| 0 <= i < lo || hi <= i < body.len() ==> crate::lemmas_popts::line_break(#[trigger] body@[i]),
        ] decreases [hi - lo] {
            hi -= 1;
        });
        kernel_proof! { assert(crate::lemmas_popts::body_bounds(body@, lo as int, hi as int)); }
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
            Some(Some((start, end, exp))) => start < end < exp < s.len() && end + 1 == exp,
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
