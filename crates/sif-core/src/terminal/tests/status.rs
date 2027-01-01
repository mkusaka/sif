use super::*;
use crate::{Chunk, RankedItem, Revision, cache::ChunkCache, pattern::PatternOptions};
use std::sync::Arc;

#[test]
fn dump_status_formats_empty_lists_and_escapes_query() {
    let terminal = super::super::test_terminal(crate::options::Options {
        query: "\"<&>\u{2028}\n".into(),
        ..Default::default()
    });
    assert_eq!(
        terminal.dump_status(GetParams {
            limit: 20,
            offset: 0
        }),
        r#"{"reading":true,"progress":0,"query":"\"\u003c\u0026\u003e\u2028\n","position":0,"sort":true,"totalCount":0,"matchCount":0,"current":null,"matches":[],"selected":[]}"#,
    );
}

#[test]
fn dump_item_during_search() {
    let chunk = Arc::new(Chunk::new(vec![Item::new(b"a b", 0)]));
    let nth = crate::options::split_nth("1").unwrap();
    let next_nth = crate::options::split_nth("2").unwrap();
    let mut revision = Revision::default();
    revision.bump_minor();
    let current = Pattern::new(
        "a",
        PatternOptions {
            nth: nth.clone(),
            ..PatternOptions::default()
        },
        Arc::new(ChunkCache::default()),
    );
    let next = Pattern::new(
        "b",
        PatternOptions {
            nth: next_nth,
            revision,
            ..PatternOptions::default()
        },
        Arc::new(ChunkCache::default()),
    );
    let item = RankedItem::default().resolve(std::slice::from_ref(&chunk));
    let slots = chunk.token_slots(revision);
    let status = std::thread::scope(|scope| {
        scope
            .spawn(|| next.match_chunk(&chunk, 0, &mut Slab::default(), &mut Vec::new(), || false));
        dump_item(
            Some(item),
            false,
            Some(&current),
            &nth,
            &mut Slab::default(),
            &mut Item::default(),
        )
    });
    assert_eq!(status.positions, [0]);
    assert!(slots[0].get().is_some());
    assert!(
        Arc::ptr_eq(&slots, &chunk.token_slots(revision)),
        "display replaced the matcher token cache"
    );
}
