use super::*;
use crate::chunklist::CHUNK_SIZE;

#[test]
fn batched_records_match_single_push_across_tail_and_rebuild() {
    let records: &[&[u8]] = &[
        b"\x1b[41mold: header",
        b"",
        b"snow: \xe9\x9b\xaa ",
        b"bad: \xff ",
        b"\x1b[mnew: text",
    ];
    let transform = || -> NthTransform {
        Box::new(|tokens, _, out| {
            if let Some(token) = tokens.last() {
                out.extend_from_slice(&token.text.to_bytes());
            }
        })
    };
    for (ansi, with_nth) in [(false, false), (true, false), (false, true), (true, true)] {
        let builder = || {
            ItemBuilder::new(
                ansi,
                Delimiter::Literal(b":".to_vec()),
                with_nth.then(transform),
            )
        };
        let (mut batched, mut single) = (builder(), builder());
        let mut batch_list = ChunkList::new_unbuilt();
        batch_list.header_lines = 2;
        batch_list.tail = 4;
        let mut expected = Vec::new();
        for n in [7, CHUNK_SIZE + 5, CHUNK_SIZE + 6] {
            let mut block = Vec::new();
            for i in expected.len()..expected.len() + n {
                let record = records[i % records.len()];
                block.extend_from_slice(record);
                block.push(0);
                expected.push(single.build(record));
            }
            batched.push_block(&mut batch_list, &block, 0);
        }
        let snapshot = batch_list.snapshot(4).0;
        let take = || {
            expected
                .iter()
                .take(2)
                .chain(&expected[expected.len() - 4..])
        };
        let compare = |a: &Item, b: &Item| {
            assert_eq!(a.index(), b.index());
            assert_eq!(a.text.to_bytes(), b.text.to_bytes());
            assert_eq!(a.original_bytes(), b.original_bytes());
            assert_eq!(a.colors(), b.colors());
        };
        assert_eq!(snapshot.count(), 6);
        for (a, b) in snapshot.items().zip(take()) {
            compare(a, b);
        }
        let (mut rebuilt, mut oracle) = (builder(), builder());
        rebuilt.set_transform(None);
        oracle.set_transform(None);
        batch_list.remap_items(|item| rebuilt.rebuild(item));
        for ((a, b), before) in batch_list.items().zip(take()).zip(snapshot.items()) {
            compare(a, &oracle.rebuild(b));
            compare(before, b);
        }
    }
}
