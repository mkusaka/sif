use super::next_value as pick;

#[test]
fn next_value() {
    for (expr, current, want, rotated) in [
        ("a", "x", "a", "a"),
        ("a", "a", "a", "a"),
        ("a|b|c", "x", "a", "b|c|a"),
        ("a|b|c", "a", "b", "c|a|b"),
        ("a|b|c", "b", "c", "a|b|c"),
        ("a|b|c", "c", "a", "b|c|a"),
        ("a|a|b", "a", "b", "a|a|b"),
        ("a|b|b", "b", "a", "b|b|a"),
        ("a|a", "a", "a", "a|a"),
        ("a|b|", "", "a", "b||a"),
        ("|a", "", "a", "|a"),
        ("a|bad|b", "a", "b", "a|bad|b"),
        ("bad|a", "x", "a", "bad|a"),
        ("a|bad", "a", "a", "a|bad"),
        ("a|bad|b", "bad", "a", "bad|b|a"),
        ("bad|a", "a", "a", "bad|a"),
        ("bad", "x", "bad", "bad"),
        ("b|a|c|a", "a", "b", "a|c|a|b"),
    ] {
        let (got, rotation) = pick(expr, |v| v == current, Some(&|v| v != "bad"));
        assert_eq!(
            (got, rotation.as_ref()),
            (want, rotated),
            "{expr}, {current}"
        );
    }
}

#[test]
fn next_value_repeated() {
    let mut expr = String::from("1|2|1|3");
    let mut current = String::from("1");
    let mut got = Vec::new();
    for _ in 0..6 {
        let (value, rotated) = pick(&expr, |v| v == current, None);
        current = value.to_owned();
        expr = rotated.into_owned();
        got.push(current.clone());
    }
    assert_eq!(got.join(" "), "2 1 3 1 2 1");
}
