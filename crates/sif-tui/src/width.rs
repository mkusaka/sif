pub(crate) fn is_graphic(c: char) -> bool {
    !c.is_control() && (!c.is_whitespace() || c == ' ' || !matches!(c, '\u{2028}' | '\u{2029}'))
}
