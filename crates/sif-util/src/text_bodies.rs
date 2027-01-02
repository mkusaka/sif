use super::continuation_bits;

verified_kernel! {
    #[inline]
    fn count_runes(bytes: &[u8]) -> [count: usize]
    requires []
    ensures [count == crate::lemmas_ptext::start_count(bytes@, bytes.len() as int)] {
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
        count
    }
}
