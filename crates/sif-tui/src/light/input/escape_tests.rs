#[test]
fn incomplete_escape() {
    for (buffer, want) in [
        ("\x1b[A", false),
        ("\x1bOA", false),
        ("\x1b[1;5A", false),
        ("\x1b[200~", false),
        ("\x1b[<0;1;1M", false),
        ("\x1b[12;34R", false),
        ("\x1b[?2004;2$y", false),
        ("\x1b[?1;2c", false),
        ("\x1b[", true),
        ("\x1b[?", true),
        ("\x1b[1;", true),
        ("\x1b[?2004;2$", true),
        ("\x1bO", true),
        ("\x1b[<0;1;", true),
        ("ab\x1b[?2004;2$", true),
        ("\x1b[A\x1b[", true),
        ("\x1b[A\x1b[B", false),
        ("", false),
        ("abc", false),
        ("\x1b", false),
        ("\x1ba", false),
        ("\x1b[\x01", false),
    ] {
        assert_eq!(
            super::incomplete_escape(buffer.as_bytes()),
            want,
            "{buffer:?}"
        );
    }
    let long = "a".repeat(100000);
    assert!(!super::incomplete_escape(long.as_bytes()));
    assert!(!super::incomplete_escape(format!("\x1b[{long}").as_bytes()));
    assert!(super::incomplete_escape(
        format!("{long}\x1b[1;").as_bytes()
    ));
}

#[test]
fn incomplete_string_escape() {
    for buffer in [
        "\x1b]11;rgb:",
        "\x1bP>|kitty",
        "\x1b_Gi=1",
        "\x1b]0;t\x1b",
        "\x1b]0;title\x07",
        "ab\x1b]11;rgb:",
    ] {
        assert!(!super::incomplete_escape(buffer.as_bytes()), "{buffer:?}");
    }
}

#[test]
fn incomplete_ss3() {
    for (buffer, want) in [
        ("\x1bO", true),
        ("\x1bO1", true),
        ("\x1bO1;", true),
        ("\x1bO1;5", true),
        ("\x1bOA", false),
        ("\x1bOP", false),
        ("\x1bO1;5A", false),
        ("\x1b[23$", false),
        ("\x1b[7$", false),
        ("\x1b[4;2$", true),
    ] {
        assert_eq!(
            super::incomplete_escape(buffer.as_bytes()),
            want,
            "{buffer:?}"
        );
    }
}
