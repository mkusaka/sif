verified_kernel! {
    #[inline]
    fn continuation_bits(word: u64) -> [mask: u64]
    by bit_vector
    requires []
    ensures [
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
