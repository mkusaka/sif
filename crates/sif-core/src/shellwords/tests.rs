use super::parse;

#[test]
fn quoted_arguments_are_kept_together() {
    assert_eq!(
        parse(r#"--filter="two words" --delimiter 'a:b' --prompt escaped\ space"#).unwrap(),
        ["--filter=two words", "--delimiter", "a:b", "--prompt", "escaped space"]
    );
}

#[test]
fn unmatched_quote_is_rejected() {
    assert!(parse("--filter 'unterminated").is_err());
}
