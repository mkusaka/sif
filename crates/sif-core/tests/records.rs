use regex::bytes::Regex;
use sif_core::cache::{ChunkBitmap, ChunkCache};
use sif_core::chunklist::{CHUNK_SIZE as SIZE, ChunkList, count_items, get_items};
use sif_core::pattern::{Pattern, PatternOptions};
use sif_core::tokenizer::{Token, join_tokens, transform as select};
use sif_core::{Chunk, Delimiter, Item, Range, parse_range as range, tokenize as split};
use sif_util::{chars::to_chars, slab::Slab};
use std::{sync::Arc, thread};

fn fields(expr: &str) -> Vec<Range> {
    expr.split(',').map(|e| range(e).unwrap()).collect()
}
fn parts(tokens: &[Token]) -> Vec<(Vec<u8>, i32)> {
    tokens
        .iter()
        .map(|t| (t.text.to_bytes().into_owned(), t.prefix_length))
        .collect()
}
fn pairs(expected: &[(&str, i32)]) -> Vec<(Vec<u8>, i32)> {
    expected
        .iter()
        .map(|(s, p)| (s.as_bytes().into(), *p))
        .collect()
}

#[test]
fn parse_range() {
    for (s, begin, end) in [
        ("..", 0, 0),
        ("3..", 3, 0),
        ("3..5", 3, 5),
        ("-3..-5", -3, -5),
        ("3", 3, 3),
    ] {
        assert_eq!(range(s), Some(Range { begin, end }));
    }
    assert!(range("1..3..5").is_none());
    assert!(range("-3..3").is_none());
}

#[test]
fn tokenize() {
    let input = b"  abc: \n\t def:  ghi  ";
    assert_eq!(
        parts(&split(input, &Delimiter::Awk)[..1]),
        pairs(&[("abc: \n\t ", 2)])
    );
    assert_eq!(
        parts(&split(input, &Delimiter::Literal(b":".to_vec()))[..1]),
        pairs(&[("  abc:", 0)])
    );
    assert_eq!(
        parts(&split(
            input,
            &Delimiter::Regex(Regex::new(r"\s+").unwrap())
        )),
        pairs(&[("  ", 0), ("abc: \n\t ", 2), ("def:  ", 10), ("ghi  ", 16)])
    );
}

#[test]
fn transform() {
    let input = b"  abc:  def:  ghi:  jkl";
    let tokens = split(input, &Delimiter::Awk);
    assert_eq!(
        join_tokens(&select(&tokens, &fields("1,2,3"))),
        b"abc:  def:  ghi:  "
    );
    let tx = select(&tokens, &fields("1..2,3,2..,1"));
    assert_eq!(join_tokens(&tx), b"abc:  def:  ghi:  def:  ghi:  jklabc:  ");
    assert_eq!(
        parts(&tx),
        pairs(&[
            ("abc:  def:  ", 2),
            ("ghi:  ", 14),
            ("def:  ghi:  jkl", 8),
            ("abc:  ", 2)
        ])
    );
    let tx = select(
        &split(input, &Delimiter::Literal(b":".to_vec())),
        &fields("1..2,3,2..,1"),
    );
    assert_eq!(
        join_tokens(&tx),
        b"  abc:  def:  ghi:  def:  ghi:  jkl  abc:"
    );
    assert_eq!(
        parts(&tx),
        pairs(&[
            ("  abc:  def:", 0),
            ("  ghi:", 12),
            ("  def:  ghi:  jkl", 6),
            ("  abc:", 0)
        ])
    );
}

#[test]
fn transform_index_out_of_bounds() {
    assert!(select(&[], &fields("1"))[0].text.is_empty());
}

#[test]
fn string_ptr() {
    let orig = b"\x1b[34mfoo";
    let text = b"\x1b[34mbar";
    let mut item = Item {
        orig_text: Some(orig.as_slice().into()),
        text: to_chars(text),
        colors: None,
    };
    assert_eq!(&*item.as_bytes(true), b"foo");
    assert_eq!(&*item.as_bytes(false), orig);
    assert_eq!(&*item.as_bytes(true), b"foo");
    item.orig_text = None;
    assert_eq!(&*item.as_bytes(true), text);
    assert_eq!(&*item.as_bytes(false), text);
}

fn list() -> ChunkList<impl FnMut(&[u8]) -> Option<Item>> {
    let mut index = 0;
    ChunkList::new(move |bytes: &[u8]| {
        let item = Item::new(bytes, index);
        index += 1;
        Some(item)
    })
}

#[test]
fn chunk_list() {
    let mut list = list();
    let empty = list.snapshot(0).0;
    assert!(empty.chunks.is_empty());
    assert_eq!(empty.count(), 0);
    list.push(b"hello");
    list.push(b"world");
    assert!(empty.chunks.is_empty());
    let snapshot = list.snapshot(0).0;
    assert_eq!((snapshot.chunks.len(), snapshot.count()), (1, 2));
    let chunk = &snapshot.chunks[0];
    assert_eq!(chunk.items().len(), 2);
    assert_eq!(&*chunk.items()[0].as_bytes(false), b"hello");
    assert_eq!(&*chunk.items()[1].as_bytes(false), b"world");
    assert!(!chunk.is_full());
    for i in 0..SIZE * 2 {
        list.push(format!("item {i}").as_bytes());
    }
    assert_eq!(snapshot.chunks.len(), 1);
    let snapshot = list.snapshot(0).0;
    assert_eq!(snapshot.chunks.len(), 3);
    assert!(snapshot.chunks[0].is_full());
    assert!(snapshot.chunks[1].is_full());
    assert!(!snapshot.chunks[2].is_full());
    assert_eq!(snapshot.count(), SIZE * 2 + 2);
    assert_eq!(snapshot.chunks[2].items().len(), 2);
    list.push(b"hello");
    list.push(b"world");
    assert_eq!(snapshot.chunks.last().unwrap().items().len(), 2);
}

#[test]
fn chunk_list_tail() {
    let mut list = list();
    let total = SIZE * 2 + SIZE / 2;
    for i in 0..total {
        list.push(format!("item {i}").as_bytes());
    }
    let tail = SIZE + SIZE / 2;
    for (requested, expected, changed) in [
        (0, total, false),
        (tail, tail, true),
        (tail, tail, false),
        (0, tail, false),
        (SIZE / 2, SIZE / 2, true),
    ] {
        let (s, c) = list.snapshot(requested);
        assert_eq!(s.count(), expected);
        assert_eq!(count_items(&s.chunks), expected);
        assert_eq!(c, changed);
    }
}

#[test]
fn chunk_list_tail_header() {
    let (header, tail) = (SIZE + 1, SIZE - 1);
    for bounded in [false, true] {
        let mut list = list();
        let mut index = 0;
        list.header_lines = header;
        if bounded {
            list.tail = tail;
        }
        for total in [tail, tail + 1, header + tail, 7 * SIZE + 3] {
            for _ in index..total {
                list.push(b"");
            }
            index = total;
            if bounded {
                assert!(list.len() <= tail + 2 * SIZE);
            }
            let s = list.snapshot(tail).0;
            let items = s.header(header);
            assert_eq!(items.len(), total.min(header));
            for (i, item) in items.iter().enumerate() {
                assert_eq!(item.index() as usize, i);
            }
            let body = s.body(header);
            let start = header.max(total - tail);
            assert_eq!(count_items(&body), total.saturating_sub(start));
            if let Some(first) = body.first() {
                assert_eq!(first.items()[0].index() as usize, start);
            }
        }
    }
}

#[test]
fn chunk_list_tail_before_snapshot() {
    let mut list = list();
    let cache = ChunkCache::new();
    let tail = 2 * SIZE;
    list.tail = tail;
    list.header_lines = 1;
    for _ in 0..tail {
        list.push(b"");
    }
    let first = list.snapshot(tail).0;
    for chunk in first.chunks.iter() {
        cache.add(chunk, "q", ChunkBitmap::default(), 0);
    }
    let more = 10 * SIZE + 1;
    for _ in 0..more {
        list.push(b"");
    }
    assert!(list.len() <= tail + 2 * SIZE);
    for c in first.chunks.iter() {
        assert!(cache.lookup(c, "q").is_none());
        cache.add(c, "late", ChunkBitmap::default(), 0);
        assert!(cache.lookup(c, "late").is_none());
    }
    assert_eq!(first.chunks[0].items()[0].index(), 0);
    assert_eq!(first.count(), tail);
    let (last, changed) = list.snapshot(tail);
    assert!(changed);
    assert_eq!(last.header(1)[0].index(), 0);
    assert_eq!(last.chunks[0].items()[0].index() as usize, more);
}

#[test]
fn copy_items_during_search() {
    let mut list = list();
    for _ in 0..3 * SIZE {
        list.push(b"src abc");
    }
    let snapshot = list.snapshot(3 * SIZE).0;
    let chunk = &snapshot.chunks[1];
    let item = &chunk.items()[SIZE - 1];
    let pattern = Pattern::new(
        "src",
        PatternOptions {
            nth: fields("1"),
            ..Default::default()
        },
        Arc::default(),
    );
    thread::scope(|s| {
        let worker = s.spawn(|| {
            item.trim_length();
            pattern.match_chunk(chunk, 1, &mut Slab::default(), &mut Vec::new(), || false);
        });
        let header = get_items(&snapshot.chunks, 2 * SIZE);
        let whole = list.snapshot(2 * SIZE).0;
        let partial = list.snapshot(SIZE + 1).0;
        worker.join().unwrap();
        for got in [
            header.last().unwrap(),
            &whole.chunks[0].items()[SIZE - 1],
            &partial.chunks[0].items()[0],
        ] {
            assert_eq!(got.index(), item.index());
            assert_eq!(got.as_bytes(false), item.as_bytes(false));
        }
    });
}

#[test]
fn chunk_cache() {
    let cache = ChunkCache::new();
    let c1 = Arc::new(Chunk::default());
    let c2 = Arc::new(Chunk::new(vec![Item::default(); SIZE]));
    let mut a = ChunkBitmap::default();
    a[0] = 1;
    let mut b = a;
    b[1] = 2;
    cache.add(&c1, "foo", a, 1);
    cache.add(&c2, "foo", a, 1);
    cache.add(&c2, "bar", b, 2);
    assert!(cache.lookup(&c1, "foo").is_none());
    assert_eq!(cache.lookup(&c2, "foo").unwrap()[0], 1);
    assert_eq!(cache.lookup(&c2, "bar").unwrap()[1], 2);
    assert!(cache.lookup(&c1, "foobar").is_none());
}
