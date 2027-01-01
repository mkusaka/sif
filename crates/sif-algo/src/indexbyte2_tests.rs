use super::*;

type Search = fn(&[u8], u8, u8) -> Option<usize>;

fn loop_index_byte_two(data: &[u8], a: u8, b: u8) -> Option<usize> {
    data.iter().position(|&x| x == a || x == b)
}

fn ref_last_index_byte_two(data: &[u8], a: u8, b: u8) -> Option<usize> {
    data.iter().rposition(|&x| x == a || x == b)
}

fn exhaustive(search: Search, reference: Search) {
    std::thread::scope(|scope| {
        for shard in 0..3 {
            scope.spawn(move || {
                for n in (shard..=256).step_by(3) {
                    let filler = |i: usize| b'c' + (i % 20) as u8;
                    let mut data: Vec<_> = (0..n).map(filler).collect();
                    for pos in 0..n {
                        for b in *b"AB" {
                            data[pos] = b;
                            assert_eq!(
                                search(&data, b'A', b'B'),
                                reference(&data, b'A', b'B'),
                                "length={n}, match {b} at {pos}"
                            );
                            data[pos] = filler(pos);
                        }
                    }
                    assert_eq!(search(&data, b'A', b'B'), None, "length={n}, no match");
                    if n >= 2 {
                        data[n / 3] = b'A';
                        data[n * 2 / 3] = b'B';
                        assert_eq!(
                            search(&data, b'A', b'B'),
                            reference(&data, b'A', b'B'),
                            "length={n}, both bytes present"
                        );
                    }
                }
            });
        }
    });
}

#[test]
fn test_index_byte_two() {
    for (name, data, a, b, expected) in [
        ("empty", b"".as_slice(), b'a', b'b', None),
        ("single_b1", b"a".as_slice(), b'a', b'b', Some(0)),
        ("single_b2", b"b".as_slice(), b'a', b'b', Some(0)),
        ("single_none", b"c".as_slice(), b'a', b'b', None),
        ("b1_first", b"xaxb".as_slice(), b'a', b'b', Some(1)),
        ("b2_first", b"xbxa".as_slice(), b'a', b'b', Some(1)),
        ("same_byte", b"xxa".as_slice(), b'a', b'a', Some(2)),
        ("at_end", b"xxxxa".as_slice(), b'a', b'b', Some(4)),
        ("not_found", b"xxxxxxxx".as_slice(), b'a', b'b', None),
        (
            "long_b1_at_3000",
            &[&[0; 3000][..], b"a", &[0; 1000][..]].concat(),
            b'a',
            b'b',
            Some(3000),
        ),
        (
            "long_b2_at_3000",
            &[&[0; 3000][..], b"b", &[0; 1000][..]].concat(),
            b'a',
            b'b',
            Some(3000),
        ),
    ] {
        assert_eq!(index_byte_two(data, a, b), expected, "{name}");
    }
    exhaustive(index_byte_two, loop_index_byte_two);
}

#[test]
fn test_last_index_byte_two() {
    for (name, data, a, b, expected) in [
        ("empty", b"".as_slice(), b'a', b'b', None),
        ("single_b1", b"a".as_slice(), b'a', b'b', Some(0)),
        ("single_b2", b"b".as_slice(), b'a', b'b', Some(0)),
        ("single_none", b"c".as_slice(), b'a', b'b', None),
        ("b1_last", b"xbxa".as_slice(), b'a', b'b', Some(3)),
        ("b2_last", b"xaxb".as_slice(), b'a', b'b', Some(3)),
        ("same_byte", b"axx".as_slice(), b'a', b'a', Some(0)),
        ("at_start", b"axxxx".as_slice(), b'a', b'b', Some(0)),
        ("both_present", b"axbx".as_slice(), b'a', b'b', Some(2)),
        ("not_found", b"xxxxxxxx".as_slice(), b'a', b'b', None),
        (
            "long_b1_at_3000",
            &[&[0; 3000][..], b"a", &[0; 1000][..]].concat(),
            b'a',
            b'b',
            Some(3000),
        ),
        (
            "long_b2_at_end",
            &[&[0; 4000][..], b"b"].concat(),
            b'a',
            b'b',
            Some(4000),
        ),
    ] {
        assert_eq!(last_index_byte_two(data, a, b), expected, "{name}");
    }
    exhaustive(last_index_byte_two, ref_last_index_byte_two);
}

fn fuzz_search(search: Search, reference: Search) {
    let check = |data: &[u8], a, b| {
        assert_eq!(
            search(data, a, b),
            reference(data, a, b),
            "len={}, bytes={a},{b}",
            data.len()
        );
    };
    check(b"hello world", b'o', b'l');
    check(b"", b'a', b'b');
    check(b"aaa", b'a', b'a');
    let mut seed = 0x0091_791f_e318_8821_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20_000 {
        let bytes: Vec<_> = (0..next() % 1024).map(|_| next() as u8).collect();
        check(&bytes, next() as u8, next() as u8);
    }
}

#[test]
fn fuzz_index_byte_two() {
    fuzz_search(index_byte_two, loop_index_byte_two);
}

#[test]
fn fuzz_last_index_byte_two() {
    fuzz_search(last_index_byte_two, ref_last_index_byte_two);
}
