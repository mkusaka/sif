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
        text: Arc::new(text),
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
