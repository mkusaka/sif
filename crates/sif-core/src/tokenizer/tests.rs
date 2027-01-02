use super::*;

#[test]
fn a_range_is_full_only_when_both_bounds_are_open() {
    for (expression, full) in [("..", true), ("2..", false), ("..2", false), ("2", false)] {
        assert_eq!(
            parse_range(expression).unwrap().is_full(),
            full,
            "{expression}"
        );
    }
}

#[test]
fn transform_preserves_field_prefixes_and_open_range_order() {
    let tokens = tokenize("  α β g ".as_bytes(), &Delimiter::Awk);
    for (expression, text, prefix) in [
        ("2", "β ", 4),
        ("-1", "g ", 6),
        ("-2..", "β g ", 4),
        ("3..2", "", 6),
        ("-8..-5", "", 2),
        ("-8", "", 2),
        ("..", "α β g ", 2),
    ] {
        let [field] = transform(&tokens, &[parse_range(expression).unwrap()])
            .try_into()
            .unwrap();
        assert_eq!(field.text.to_str(), text, "{expression}");
        assert_eq!(field.prefix_length, prefix, "{expression}");
    }
}

#[test]
fn selecting_one_field_reuses_it_but_full_range_rebuilds_text() {
    // Go copies one selected Chars (including its index). The full range
    // retokenizes the joined text even if there is only one input token.
    let mut text = to_chars("sole");
    text.index = 7;
    let token = Token {
        text,
        prefix_length: 2,
    };
    let fields = transform(&[token], &[Range::new(1, 1), Range::default()]);
    assert_eq!(fields[0].text.index, 7);
    assert_eq!(fields[1].text.index, 0);
    for field in fields {
        assert_eq!(field.text.to_str(), "sole");
        assert_eq!(field.prefix_length, 2);
    }
}

#[test]
fn appended_fields_match_joined_transformed_fields() {
    let ranges =
        ["1", "2..", "..-2", "..", "-1", "4..2", "9", "-9.."].map(|r| parse_range(r).unwrap());
    for text in [
        &b""[..],
        b" a  bc d ",
        "α β\tg".as_bytes(),
        b"\xe7\x95 \x8c x\xff",
    ] {
        for delimiter in [
            Delimiter::Awk,
            Delimiter::Literal(b" ".to_vec()),
            Delimiter::Literal(b"".to_vec()),
        ] {
            for tokens in [
                tokenize(text, &delimiter),
                tokenize_decoded_fields(text, &delimiter),
            ] {
                let mut out = b"prefix".to_vec();
                append_fields(&mut out, &tokens, &ranges);
                assert_eq!(
                    out[6..],
                    join_tokens(&transform(&tokens, &ranges)),
                    "{text:?}"
                );
            }
        }
    }
}

#[test]
fn reused_decoded_tokens_match_fresh_tokens() {
    let alphabet = [b'a', b' ', b'\t', b'\n', 0xc3, 0xa9, 0xff];
    let mut tokens = Vec::new();
    for delimiter in [
        Delimiter::Awk,
        Delimiter::Literal(vec![]),
        Delimiter::Literal(vec![0xa9]),
        Delimiter::Literal(b"\t".to_vec()),
        Delimiter::Regex(Regex::new("[\\t ]*").unwrap()),
        Delimiter::Regex(Regex::new(r"(?-u:\xA9)").unwrap()),
    ] {
        for mut code in 0..alphabet.len().pow(4) {
            let input = [(); 4].map(|_| {
                let b = alphabet[code % alphabet.len()];
                code /= alphabet.len();
                b
            });
            let mut before = tokenize(&input, &delimiter);
            if std::str::from_utf8(&input).is_err() {
                for token in &mut before {
                    if std::str::from_utf8(&token.text.to_bytes()).is_err() {
                        token.text =
                            sif_util::chars::runes_to_chars(token.text.to_runes().into_owned());
                    }
                }
            }
            tokenize_decoded_into(&mut tokens, &input, &delimiter);
            assert_eq!(before.len(), tokens.len());
            for (a, b) in before.iter().zip(&tokens) {
                assert_eq!(a.prefix_length, b.prefix_length, "{input:x?}");
                assert_eq!(a.text.to_bytes(), b.text.to_bytes(), "{input:x?}");
                assert_eq!(a.text.is_bytes(), b.text.is_bytes(), "{input:x?}");
            }
        }
    }
}

#[test]
fn fields_of_a_batch_equal_fields_of_a_copy() {
    use sif_util::chars::TextArena;
    let records: [&[u8]; 6] = [
        b"a\tbb\tccc",
        b"\t\t",
        b"",
        b" x  y\tz ",
        "é\tb\tç".as_bytes(),
        b"a\t\xff\tb",
    ];
    let ranges =
        ["1", "2", "2..", "..", "-1", "1..2", "9"].map(|range| parse_range(range).unwrap());
    let show = |tokens: Vec<Token>| -> Vec<_> {
        tokens
            .iter()
            .map(|t| (t.text.to_bytes().into_owned(), t.prefix_length))
            .collect()
    };
    let delimiters = [
        Delimiter::Awk,
        Delimiter::Literal(b"\t".to_vec()),
        Delimiter::Literal(Vec::new()),
        Delimiter::Regex(Regex::new("[\t ]+").unwrap()),
    ];
    for record in records {
        for block in [
            [b"0", record, b"1"].concat(),
            [&b"\xc3\xa9"[..], record, b"1"].concat(),
        ] {
            let range = block.len() - record.len() - 1..block.len() - 1;
            let arena = TextArena::new(&block);
            let (text, raw) = (arena.view(range.clone()), arena.raw(range));
            for delimiter in &delimiters {
                let copied = tokenize(text.to_str().as_bytes(), delimiter);
                let viewed = tokenize_chars(&text, delimiter);
                let (a, b) = (transform(&copied, &ranges), transform(&viewed, &ranges));
                assert_eq!(show(a), show(b), "{record:?} {delimiter:?}");
                assert_eq!(show(copied), show(viewed));
                let decoded = tokenize_decoded_fields(record, delimiter);
                let mut shared = Vec::new();
                tokenize_record_into(&mut shared, &raw, delimiter);
                let (a, b) = (transform(&decoded, &ranges), transform(&shared, &ranges));
                assert_eq!(show(a), show(b), "{record:?} {delimiter:?}");
                assert_eq!(show(decoded), show(shared));
            }
        }
    }
}
