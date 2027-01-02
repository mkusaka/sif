verified_kernel! {
    #[inline]
    fn continuation_bits(word: u64) -> [mask: u64]
    by bit_vector
    requires []
    ensures [
        mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64,
        mask & !0x8080_8080_8080_8080u64 == 0,
        // Lane order does not matter to the caller's popcount. Native endian
        // loading can permute whole lanes, not the bits inside a lane.
        mask & 0x0000_0000_0000_0080u64 == (if word & 0xc0u64 == 0x80 { 0x80u64 } else { 0 }),
        mask & 0x0000_0000_0000_8000u64 == (if word & 0xc000u64 == 0x8000 { 0x8000u64 } else { 0 }),
        mask & 0x0000_0000_0080_0000u64 == (if word & 0xc0_0000u64 == 0x80_0000 { 0x80_0000u64 } else { 0 }),
        mask & 0x0000_0000_8000_0000u64 == (if word & 0xc000_0000u64 == 0x8000_0000 { 0x8000_0000u64 } else { 0 }),
        mask & 0x0000_0080_0000_0000u64 == (if word & 0xc0_0000_0000u64 == 0x80_0000_0000 { 0x80_0000_0000u64 } else { 0 }),
        mask & 0x0000_8000_0000_0000u64 == (if word & 0xc000_0000_0000u64 == 0x8000_0000_0000 { 0x8000_0000_0000u64 } else { 0 }),
        mask & 0x0080_0000_0000_0000u64 == (if word & 0xc0_0000_0000_0000u64 == 0x80_0000_0000_0000 { 0x80_0000_0000_0000u64 } else { 0 }),
        mask & 0x8000_0000_0000_0000u64 == (if word & 0xc000_0000_0000_0000u64 == 0x8000_0000_0000_0000 { 0x8000_0000_0000_0000u64 } else { 0 }),
    ] {
        word & !(word << 1) & 0x8080_8080_8080_8080
    }
}

verified_kernel! {
    #[inline]
    fn trimmed_len(len: usize, leading: usize, trailing: usize) -> [trim: usize]
    requires [trailing <= len, trailing == len || leading <= len - trailing]
    ensures [
        trim <= len,
        trailing == len ==> trim == 0,
        trailing < len ==> trim as int + leading + trailing == len,
    ] {
        let end = len - trailing;
        if end == 0 { 0 } else { end - leading }
    }
}

verified_kernel! {
    #[inline]
    fn trim_right_end(len: usize, trailing: usize, minimum: usize) -> [end: usize]
    requires [trailing <= len, minimum <= len]
    ensures [
        minimum <= end <= len,
        minimum > len - trailing ==> end == minimum,
        minimum <= len - trailing ==> end == len - trailing,
    ] {
        let end = len - trailing;
        if minimum > end { minimum } else { end }
    }
}

verified_kernel! {
    #[inline]
    fn slab_lengths(capacity: usize, indices: usize, runes: usize) -> [lengths: (usize, usize)]
    requires []
    ensures [
        lengths.0 as int + lengths.1 <= capacity,
        lengths.0 == if indices < capacity { indices } else { 0 },
        lengths.1 == if lengths.0 as int + runes < capacity { runes } else { 0 },
    ] {
        let n_indices = if indices < capacity { indices } else { 0 };
        let n_runes = if runes < capacity - n_indices { runes } else { 0 };
        (n_indices, n_runes)
    }
}

macro_rules! integer_constrain {
    ($($name:ident: $ty:ty),* $(,)?) => {$ (
        verified_kernel! {
            #[inline]
            fn $name(value: $ty, minimum: $ty, maximum: $ty) -> [out: $ty]
            requires []
            ensures [
                minimum <= maximum ==> minimum <= out <= maximum,
                minimum <= value <= maximum ==> out == value,
                value < minimum || maximum < minimum ==> out == minimum,
                minimum <= maximum < value ==> out == maximum,
            ] {
                value.min(maximum).max(minimum)
            }
        }
    )* };
}

integer_constrain!(
    constrain_i8: i8, constrain_i16: i16, constrain_i32: i32, constrain_i64: i64,
    constrain_i128: i128, constrain_isize: isize, constrain_u8: u8, constrain_u16: u16,
    constrain_u32: u32, constrain_u64: u64, constrain_u128: u128, constrain_usize: usize,
);

verified_kernel! {
    #[inline]
    fn tab_width(width: i32, prefix_width: i32, tabstop: i32) -> [columns: i32]
    by nonlinear_arith
    requires [0 <= prefix_width as int + width <= i32::MAX, 0 < tabstop]
    ensures [
        1 <= columns <= tabstop,
        prefix_width as int + width + columns ==
            ((prefix_width as int + width) / (tabstop as int) + 1) * tabstop,
    ] {
        tabstop - (prefix_width + width) % tabstop
    }
}

verified_kernel! {
    #[inline]
    fn repeat_division(length: i32, limit: i32) -> [parts: (i64, i64)]
    by nonlinear_arith
    requires [length != 0]
    ensures [
        parts.0 as int * length + parts.1 == limit,
        0 < length && 0 <= limit ==> 0 <= parts.0,
        0 <= limit ==> 0 <= parts.1,
        limit <= 0 ==> parts.1 <= 0,
        length < 0 ==> length < parts.1 < -(length as int),
        0 < length ==> -(length as int) < parts.1 < length,
    ] {
        let (length, limit) = (i64::from(length), i64::from(limit));
        (limit / length, limit % length)
    }
}

verified_kernel! {
    // Reserve the maximum offset for owned records with no explicit end.
    #[inline]
    fn raw_span_end(end: usize) -> [encoded: Option<u32>]
    requires []
    ensures [
        end < u32::MAX ==> encoded.is_some() && encoded.unwrap() as int == end,
        end >= u32::MAX ==> encoded.is_none(),
    ] {
        if end < u32::MAX as usize { Some(end as u32) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn shared_trim_end(start: u32, old_end: u32, len: usize) -> [end: u32]
    requires [start <= old_end, len <= old_end - start]
    ensures [start <= end <= old_end, end as int - start == len] {
        assert!(len <= (old_end - start) as usize);
        start + len as u32
    }
}

verified_kernel! {
    #[inline]
    fn lowercase_range(table: &[(u32, u32, u32, i32)], cp: u32) -> [range: Option<usize>]
    requires [crate::lemmas_util::disjoint_lowercase_runs(table)]
    ensures [
        range.is_some() ==> range.unwrap() < table.len()
            && table[range.unwrap() as int].0 <= cp <= table[range.unwrap() as int].1,
        forall|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1
            ==> range == Some(i as usize),
    ] {
        if table.is_empty() {
            return None;
        }
        // As in slice::partition_point, the window shrinks independently of
        // the comparison so the base update can compile to a conditional move.
        let mut size = table.len();
        let mut base = 0;
        kernel_while!([size > 1] invariant [
            1 <= size,
            base as int + size <= table.len(),
            crate::lemmas_util::disjoint_lowercase_runs(table),
            forall|i: int| 0 <= i < base ==> (#[trigger] table[i]).1 < cp,
            forall|i: int| base as int + size <= i < table.len() ==> cp <= (#[trigger] table[i]).1,
        ] decreases [size] {
            let half = size / 2;
            let mid = base + half;
            let is_before = table[mid].1 < cp;
            kernel_proof! {
                if is_before {
                    assert forall|i: int| 0 <= i < mid implies (#[trigger] table[i]).1 < cp by {
                        assert(table[i].1 < table[mid as int].0 <= table[mid as int].1);
                    }
                } else {
                    assert forall|i: int| mid <= i < table.len()
                        implies cp <= (#[trigger] table[i]).1 by {
                        if mid < i {
                            assert(table[mid as int].1 < table[i].0 <= table[i].1);
                        }
                    }
                }
            }
            base = if is_before { mid } else { base };
            size -= half;
        });
        let index = base + (table[base].1 < cp) as usize;
        if index < table.len() && table[index].0 <= cp {
            Some(index)
        } else {
            None
        }
    }
}

verified_kernel! {
    #[inline]
    fn width_run(table: &[u32], cp: u32) -> [run: usize]
    requires [
        table.len() > 0,
        (table[0] >> 7u32) <= cp,
        crate::lemmas_util::ordered_width_runs(table),
    ]
    ensures [
        run < table.len(),
        (table[run as int] >> 7u32) <= cp,
        (run as int + 1) < table.len() ==> cp < (table[run as int + 1] >> 7u32),
        forall|i: int| 0 <= i < table.len() && ((#[trigger] table[i]) >> 7u32) <= cp
            && (i + 1 == table.len() || cp < (table[i + 1] >> 7u32)) ==> run == i,
    ] {
        let mut size = table.len();
        let mut base = 0;
        kernel_while!([size > 1] invariant [
            1 <= size,
            base as int + size <= table.len(),
            (table[0] >> 7u32) <= cp,
            crate::lemmas_util::ordered_width_runs(table),
            forall|i: int| 0 <= i < base ==> ((#[trigger] table[i]) >> 7u32) <= cp,
            forall|i: int| base as int + size <= i < table.len() ==> cp < ((#[trigger] table[i]) >> 7u32),
        ] decreases [size] {
            let half = size / 2;
            let mid = base + half;
            let is_before = table[mid] >> 7 <= cp;
            kernel_proof! {
                if is_before {
                    assert forall|i: int| 0 <= i < mid implies ((#[trigger] table[i]) >> 7u32) <= cp by {
                        assert((table[i] >> 7u32) < (table[mid as int] >> 7u32));
                    }
                } else {
                    assert forall|i: int| mid <= i < table.len()
                        implies cp < ((#[trigger] table[i]) >> 7u32) by {
                        if mid < i {
                            assert((table[mid as int] >> 7u32) < (table[i] >> 7u32));
                        }
                    }
                }
            }
            base = if is_before { mid } else { base };
            size -= half;
        });
        base + ((table[base] >> 7) <= cp) as usize - 1
    }
}

verified_kernel! {
    #[inline]
    fn score_as_u16(score: i32) -> [n: u16]
    requires []
    ensures [
        score < 0 ==> n == 0,
        0 <= score <= u16::MAX as i32 ==> n as i32 == score,
        score > u16::MAX as i32 ==> n == u16::MAX,
    ] {
        if score < 0 {
            0
        } else if score > u16::MAX as i32 {
            u16::MAX
        } else {
            score as u16
        }
    }
}
