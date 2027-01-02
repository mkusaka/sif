use vstd::prelude::*;

verus! {

pub assume_specification<T, const N: usize>[ <[T]>::as_chunks::<N> ](s: &[T]) -> (r: (&[[T; N]], &[T]))
    requires N > 0,
    ensures
        N as int * r.0.len() + r.1.len() == s.len(),
        r.1.len() < N,
        r.1@ == s@.subrange(N as int * r.0.len(), s.len() as int),
        forall|i: int| 0 <= i < r.0.len() ==> (#[trigger] r.0@[i])@ == s@.subrange(N*i, N*i + N),
;

pub open spec fn rune_start(b: u8) -> bool {
    b < 0x80 || b >= 0xc0
}

pub open spec fn start_count(s: Seq<u8>, n: int) -> int
    decreases n,
{
    if n <= 0 { 0 } else { start_count(s, n - 1) + (if rune_start(s[n - 1]) { 1int } else { 0int }) }
}

pub proof fn chunk_count(s: Seq<u8>, chunk: Seq<u8>, i: int, n: int)
    requires 0 <= i, i + chunk.len() <= s.len(), 0 <= n <= chunk.len(),
        chunk == s.subrange(i, i + chunk.len()),
    ensures start_count(s, i + n) == start_count(s, i) + start_count(chunk, n),
        0 <= start_count(chunk, n) <= n,
    decreases n,
{
    if n > 0 {
        chunk_count(s, chunk, i, n - 1);
        assert(chunk[n - 1] == s[i + n - 1]);
    }
}

proof fn pop_lane(n: u64, flag: nat)
    requires flag <= 1, n % 256 == flag * 128,
    ensures vstd::bits::nat_count_ones(n as nat) ==
        flag + vstd::bits::nat_count_ones((n >> 8u64) as nat),
{
    use vstd::bits::nat_count_ones;
    assert((n >> 8u64) == n / 256u64) by (bit_vector);
    let high = (n / 256) as nat;
    let k = (2 * high + flag) as nat;
    assert(n == k * 128);
    assert(nat_count_ones(k * 128) == nat_count_ones(k)) by {
        assert(nat_count_ones(k * 128) == nat_count_ones(k * 64));
        assert(nat_count_ones(k * 64) == nat_count_ones(k * 32));
        assert(nat_count_ones(k * 32) == nat_count_ones(k * 16));
        assert(nat_count_ones(k * 16) == nat_count_ones(k * 8));
        assert(nat_count_ones(k * 8) == nat_count_ones(k * 4));
        assert(nat_count_ones(k * 4) == nat_count_ones(k * 2));
        assert(nat_count_ones(k * 2) == nat_count_ones(k));
    }
    assert(nat_count_ones(k) == flag + nat_count_ones(high));
}

// The continuation mask has a single possible set bit per byte. This lemma
// removes one byte at a time from the library's mathematical popcount.
proof fn pop_lanes(mask: u64, chunk: Seq<u8>, n: int)
    requires
        0 <= n <= 8, chunk.len() == n,
        mask & !0x8080_8080_8080_8080u64 == 0,
        forall|i: u64| i < 8 ==> #[trigger] lane(mask, i) ==
            if i < n && !rune_start(chunk[i as int]) { 0x80u8 } else { 0u8 },
    ensures
        vstd::bits::nat_count_ones(mask as nat) + start_count(chunk, n) == n,
    decreases n,
{
    if n == 0 {
        assert forall|i: u64| i < 8 implies #[trigger] lane(mask, i) == 0 by {}
        assert(mask == 0) by (bit_vector) requires
            lane(mask, 0) == 0, lane(mask, 1) == 0, lane(mask, 2) == 0, lane(mask, 3) == 0,
            lane(mask, 4) == 0, lane(mask, 5) == 0, lane(mask, 6) == 0, lane(mask, 7) == 0;
    } else {
        let rest = mask >> 8u64;
        let bytes = chunk.drop_first();
        assert(rest & !0x8080_8080_8080_8080u64 == 0) by (bit_vector)
            requires mask & !0x8080_8080_8080_8080u64 == 0, rest == mask >> 8u64;
        assert forall|i: u64| i < 8 implies #[trigger] lane(rest, i) ==
            if i < n - 1 && !rune_start(bytes[i as int]) { 0x80u8 } else { 0u8 } by {
            if i == 7 {
                assert(lane(rest, i) == 0) by (bit_vector) requires i == 7, rest == mask >> 8u64;
            } else {
                assert(lane(rest, i) == lane(mask, (i + 1) as u64)) by (bit_vector)
                    requires i < 7, rest == mask >> 8u64;
                if i < n - 1 { assert(bytes[i as int] == chunk[i as int + 1]); }
            }
        }
        pop_lanes(rest, bytes, n - 1);
        let flag = if rune_start(chunk[0]) { 0nat } else { 1nat };
        assert(mask % 256u64 == lane(mask, 0) as u64) by (bit_vector);
        pop_lane(mask, flag);
        assert(bytes == chunk.subrange(1, n));
        chunk_count(chunk, bytes, 1, n - 1);
        assert(start_count(chunk, 1) + flag == 1) by { reveal_with_fuel(start_count, 2); }
    }
}

pub open spec fn lane(word: u64, i: u64) -> u8 {
    (word >> (i * 8) as u64) as u8
}

pub proof fn popcount_chunk(chunk: Seq<u8>, word: u64, mask: u64)
    requires
        chunk.len() == 8,
        word == vstd::bytes::spec_u64_from_le_bytes(chunk),
        mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64,
    ensures vstd::bits::nat_count_ones(mask as nat) + start_count(chunk, 8) == 8,
{
    use vstd::bytes::*;
    lemma_auto_spec_u64_to_from_le_bytes();
    spec_u64_to_le_bytes_to_open(word);
    assert(chunk == spec_u64_to_le_bytes_open(word));
    assert forall|i: u64| i < 8 implies #[trigger] lane(mask, i) ==
        if !rune_start(chunk[i as int]) { 0x80u8 } else { 0u8 } by {
        if i == 0 {
            assert(chunk[0] == (word & 0xffu64) as u8);
            assert(lane(word, 0) == (word & 0xffu64) as u8) by (bit_vector);
        } else if i == 1 {
            assert(chunk[1] == ((word >> 8u64) & 0xffu64) as u8);
            assert(lane(word, 1) == ((word >> 8u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 2 {
            assert(chunk[2] == ((word >> 16u64) & 0xffu64) as u8);
            assert(lane(word, 2) == ((word >> 16u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 3 {
            assert(chunk[3] == ((word >> 24u64) & 0xffu64) as u8);
            assert(lane(word, 3) == ((word >> 24u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 4 {
            assert(chunk[4] == ((word >> 32u64) & 0xffu64) as u8);
            assert(lane(word, 4) == ((word >> 32u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 5 {
            assert(chunk[5] == ((word >> 40u64) & 0xffu64) as u8);
            assert(lane(word, 5) == ((word >> 40u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 6 {
            assert(chunk[6] == ((word >> 48u64) & 0xffu64) as u8);
            assert(lane(word, 6) == ((word >> 48u64) & 0xffu64) as u8) by (bit_vector);
        } else {
            assert(chunk[7] == ((word >> 56u64) & 0xffu64) as u8);
            assert(lane(word, 7) == ((word >> 56u64) & 0xffu64) as u8) by (bit_vector);
        }
        assert(lane(mask, i) == if !(lane(word, i) < 0x80 || lane(word, i) >= 0xc0) { 0x80u8 } else { 0 })
            by (bit_vector) requires i < 8,
                mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64;
    }
    assert(mask & !0x8080_8080_8080_8080u64 == 0) by (bit_vector)
        requires mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64;
    pop_lanes(mask, chunk, 8);
}

pub open spec fn ascii_match(c: char, case_sensitive: bool, b: u8) -> bool {
    c as int == b as int || !case_sensitive && b'a' <= b <= b'z' && c as int == b as int - 32
}

} // verus!
