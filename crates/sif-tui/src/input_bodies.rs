pterm_specs! { use crate::lemmas_pterm::*; }

verified_kernel! {
    #[inline]
    fn atoi(bytes: &[u8], fallback: i32) -> [value: i32]
    requires []
    ensures [
        value as int == if signed_start(bytes@) < bytes@.len()
            && digits_between(bytes@, signed_start(bytes@), bytes@.len() as int)
            && i32::MIN <= signed_value(bytes@) <= i32::MAX {
            signed_value(bytes@)
        } else { fallback as int },
        fallback >= 0 && (bytes@.len() == 0 || bytes@[0] != b'-') ==> value >= 0,
    ] {
        if bytes.is_empty() {
            return fallback;
        }
        let negative = bytes[0] == b'-';
        let start = if negative || bytes[0] == b'+' { 1 } else { 0 };
        if start == bytes.len() {
            return fallback;
        }
        let limit = if negative { -(i32::MIN as i64) } else { i32::MAX as i64 };
        let mut n = 0i64;
        let mut i = start;
        kernel_while! {
            [i < bytes.len()]
            invariant [
                start == signed_start(bytes@), start < bytes.len(), start <= i <= bytes.len(),
                negative == (bytes@[0] == b'-'),
                limit == i32::MAX as int + if negative { 1int } else { 0int },
                0 <= n <= limit, n == decimal(bytes@, start as int, i as int),
                digits_between(bytes@, start as int, i as int),
            ]
            decreases [bytes.len() - i]
            {
                let b = bytes[i];
                if !b.is_ascii_digit() {
                    kernel_proof! { assert(!digit(bytes@[i as int])); }
                    return fallback;
                }
                n = n * 10 + i64::from(b - b'0');
                i += 1;
                kernel_proof! { reveal_with_fuel(decimal, 2); }
                if n > limit {
                    kernel_proof! {
                        if digits_between(bytes@, start as int, bytes@.len() as int) {
                            decimal_grows(bytes@, start as int, i as int, bytes@.len() as int);
                        }
                    }
                    return fallback;
                }
            }
        }
        if negative { (-n) as i32 } else { n as i32 }
    }
}

verified_kernel! {
    /// Length of the frame; `None` means unfinished, `Err` means malformed.
    #[inline]
    fn csi_end(bytes: &[u8]) -> [result: Result<Option<usize>, ()>]
    requires []
    ensures [
        match result {
            Ok(Some(end)) => 3 <= end <= bytes@.len()
                && csi_final(bytes@, end as int - 1)
                && all_csi_parameters(bytes@, end as int - 1)
                && no_csi_final(bytes@, end as int - 1),
            Ok(None) => all_csi_parameters(bytes@, bytes@.len() as int) && no_csi_final(bytes@, bytes@.len() as int),
            Err(()) => exists|i: int| 2 <= i < bytes@.len()
                && all_csi_parameters(bytes@, i) && no_csi_final(bytes@, i)
                && !csi_parameter(#[trigger] bytes@[i]) && !csi_final(bytes@, i),
        },
    ] {
        let mut digits = true;
        let mut i = 2;
        kernel_while! {
            [i < bytes.len()]
            invariant [
                2 <= i, i == 2 || i <= bytes.len(),
                all_csi_parameters(bytes@, i as int), no_csi_final(bytes@, i as int),
                digits == digits_between(bytes@, 2, i as int),
            ]
            decreases [bytes.len() as int - i]
            {
                let byte = bytes[i];
                // rxvt ends a key with $ after at least one digit.
                if (0x40..=0x7e).contains(&byte) || (byte == b'$' && digits && i > 2) {
                    return Ok(Some(i + 1));
                }
                if !(0x20..=0x3f).contains(&byte) {
                    kernel_proof! {
                        assert(exists|j: int| 2 <= j < bytes@.len()
                            && all_csi_parameters(bytes@, j) && no_csi_final(bytes@, j)
                            && !csi_parameter(#[trigger] bytes@[j]) && !csi_final(bytes@, j)) by {
                            let j = i as int;
                            assert(!csi_parameter(bytes@[j]) && !csi_final(bytes@, j));
                        }
                    }
                    return Err(());
                }
                digits &= byte.is_ascii_digit();
                kernel_proof! {
                    assert(digits_between(bytes@, 2, i as int + 1)
                        == (digits_between(bytes@, 2, i as int) && digit(bytes@[i as int])));
                }
                i += 1;
            }
        }
        Ok(None)
    }
}

verified_kernel! {
    #[inline]
    fn string_end(bytes: &[u8]) -> [result: Option<usize>]
    requires []
    ensures [
        match result {
            Some(end) => 2 <= end <= bytes@.len() && exists|i: int| 2 <= i < bytes@.len()
                && before_string_terminator(bytes@, i) && #[trigger] string_terminator(bytes@, i)
                && if bytes@[i] == 7 { end == i + 1 }
                   else { i + 1 < bytes@.len() && end == if bytes@[i + 1] == b'\\' { i + 2 } else { i } },
            None => before_string_terminator(bytes@, bytes@.len() as int)
                || bytes@.len() >= 3 && bytes@[bytes@.len() - 1] == 27
                    && before_string_terminator(bytes@, bytes@.len() - 1),
        },
    ] {
        let mut i = 2;
        kernel_while! {
            [i < bytes.len()]
            invariant [2 <= i, i == 2 || i <= bytes.len(), before_string_terminator(bytes@, i as int)]
            decreases [bytes.len() as int - i]
            {
                let b = bytes[i];
                if b == 7 && bytes[1] == b']' {
                    kernel_proof! { assert(string_terminator(bytes@, i as int)); }
                    return Some(i + 1);
                }
                if b == 27 {
                    kernel_proof! { assert(string_terminator(bytes@, i as int)); }
                    return if i + 1 == bytes.len() { None }
                        else if bytes[i + 1] == b'\\' { Some(i + 2) }
                        else { Some(i) };
                }
                i += 1;
            }
        }
        None
    }
}

verified_kernel! {
    #[inline]
    fn digits(bytes: &[u8]) -> [result: Option<usize>]
    requires []
    ensures [
        match result {
            Some(n) => 0 < n <= bytes@.len() && digits_between(bytes@, 0, n as int)
                && (n < bytes@.len() ==> !digit(bytes@[n as int])),
            None => bytes@.len() == 0 || !digit(bytes@[0]),
        },
    ] {
        let mut n = 0;
        kernel_while! {
            [n < bytes.len() && bytes[n].is_ascii_digit()]
            invariant [0 <= n <= bytes.len(), digits_between(bytes@, 0, n as int)]
            decreases [bytes.len() - n]
            { n += 1; }
        }
        if n > 0 { Some(n) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn mouse_frame(bytes: &[u8]) -> [mouse: Option<(usize, bool, i32, i32, i32)>]
    requires []
    ensures [
        mouse.is_some() ==> {
            let (end, down, button, x, _) = mouse.unwrap();
            bytes@.len() >= 9 && 4 <= end <= bytes@.len()
                && all_csi_parameters(bytes@, end as int - 1)
                && bytes@[end - 1] == if down { b'M' } else { b'm' }
                && button >= 0 && x >= 0
        },
    ] {
        if bytes.len() < 9 {
            return None;
        }
        let Ok(Some(frame)) = csi_end(bytes) else { return None; };
        let down = match bytes[frame - 1] {
            b'M' => true,
            b'm' => false,
            _ => return None,
        };
        // The caller dispatches this decoder after ESC [ <, or ESC O <.
        let end = frame - 1;
        let mut first = 3;
        kernel_while! {
            [first < end && bytes[first] != b';']
            invariant [3 <= first, first == 3 || first <= end, end < bytes.len()]
            decreases [end as int - first]
            { first += 1; }
        }
        if first >= end { return None; }
        let mut second = first + 1;
        kernel_while! {
            [second < end && bytes[second] != b';']
            invariant [3 <= first < second <= end < bytes.len()]
            decreases [end - second]
            { second += 1; }
        }
        if second == end { return None; }
        let t = atoi(&bytes[3..first], -1);
        let x = crate::kernels::mouse_sub(atoi(&bytes[first + 1..second], -1), 1);
        let y = crate::kernels::mouse_sub(atoi(&bytes[second + 1..end], -1), 1);
        if t < 0 || x < 0 { return None; }
        Some((frame, down, t, x, y))
    }
}

verified_kernel! {
    #[inline]
    fn offset_reply(bytes: &[u8], first_column: bool) -> [reply: Option<(usize, (i32, i32))>]
    requires []
    ensures [
        reply.is_some() ==> {
            let end = reply.unwrap().0;
            6 <= end <= bytes@.len() && bytes@[0] == 27 && bytes@[1] == b'['
                && digit(bytes@[2]) && bytes@[end - 1] == b'R'
                && (first_column ==> bytes@[end - 2] == b'1' && bytes@[end - 3] == b';')
                && -1 <= reply.unwrap().1.0 && -1 <= reply.unwrap().1.1
        },
    ] {
        if bytes.len() < 2 || bytes[0] != 27 || bytes[1] != b'[' {
            return None;
        }
        let rest = &bytes[2..];
        let n = digits(rest)?;
        if n == rest.len() || rest[n] != b';' {
            return None;
        }
        let col = &rest[n + 1..];
        let m = digits(col)?;
        if m == col.len() || col[m] != b'R' || first_column && (m != 1 || col[0] != b'1') {
            return None;
        }
        let row = atoi(&rest[..n], 0);
        let column = atoi(&col[..m], 0);
        kernel_proof! {
            assert(rest@[0] == bytes@[2]);
            assert(col@[0] == bytes@[3 + n]);
            assert(col@[m as int] == bytes@[3 + n + m]);
            assert(rest@[n as int] == bytes@[2 + n]);
            assert(rest@.subrange(0, n as int)[0] == rest@[0]);
            assert(col@.subrange(0, m as int)[0] == col@[0]);
            assert(digit(rest@[0]));
            assert(digit(col@[0]));
        }
        Some((2 + n + 1 + m + 1, (row - 1, column - 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_matches_the_standard_parser() {
        let cases: &[&[u8]] = &[
            b"",
            b"+",
            b"-",
            b" 1",
            b"0",
            b"-0",
            b"+001",
            b"1_2",
            b"\xff",
            b"2147483647",
            b"2147483648",
            b"-2147483648",
            b"-2147483649",
            b"999999999999999999999999999999999",
            b"-00000000000000000000000001",
        ];
        for bytes in cases {
            let expected = std::str::from_utf8(bytes)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(73);
            assert_eq!(atoi(bytes, 73), expected, "{bytes:?}");
        }
    }

    #[test]
    fn mouse_and_cursor_reports_bound_the_consumption() {
        assert_eq!(
            mouse_frame(b"\x1b[<64;2;5Mtail"),
            Some((10, true, 64, 1, 4))
        );
        assert_eq!(mouse_frame(b"\x1b[<1;1;2;3m"), Some((11, false, 1, 0, -2)));
        assert_eq!(mouse_frame(b"\x1b[<1;99999999999999999999;3M"), None);
        assert_eq!(mouse_frame(b"\x1b[<1;1;2"), None);
        assert_eq!(offset_reply(b"\x1b[12;1Rfoo", true), Some((7, (11, 0))));
        assert_eq!(offset_reply(b"\x1b[12;01Rfoo", true), None);
        assert_eq!(
            offset_reply(b"\x1b[2147483648;2R", false),
            Some((15, (-1, 1)))
        );
    }

    #[test]
    fn framing_stops_at_the_first_terminal_byte() {
        assert_eq!(csi_end(b"\x1b[3$xy"), Ok(Some(4)));
        assert_eq!(csi_end(b"\x1b[<3;1;2mX"), Ok(Some(9)));
        assert_eq!(csi_end(b"\x1b[3;"), Ok(None));
        assert_eq!(csi_end(b"\x1b[3\nR"), Err(()));
        assert_eq!(string_end(b"\x1b]a\x07tail"), Some(4));
        assert_eq!(string_end(b"\x1bPa\x07\x1b\\tail"), Some(6));
        assert_eq!(string_end(b"\x1b]a\x1b"), None);
        assert_eq!(string_end(b"\x1b]a\x1bz"), Some(3));
        assert_eq!(digits(b"121;y"), Some(3));
        assert_eq!(digits(b";y"), None);
        assert_eq!(digits(b""), None);
    }
}
