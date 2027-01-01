mod model;

use proptest::prelude::*;

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..100),
        prop::collection::vec(0..128u8, 0..100),
        prop::collection::vec(proptest::sample::select(model::GRAPHEME_ALPHABET), 0..35)
            .prop_map(|tokens| tokens.concat().into_bytes()),
    ]
}

proptest! {
    #[test]
    fn chars_views_and_edits(input in bytes(), index in any::<usize>(), prefix in ".{0,8}") {
        model::check_chars(&input, index, &prefix);
    }

    #[test]
    fn chars_lines(input in bytes(), multi in any::<bool>(), max in 0..12usize,
        cols in 0..12i32, sign in 0..4i32, tab in 1..9i32, word in any::<bool>()) {
        model::check_lines(&input, multi, max, cols, sign, tab, word);
    }

    #[test]
    fn grapheme_segmentation(input in bytes()) {
        model::check_width(&input);
    }

    #[test]
    fn slab_budget(indices in 0..64usize, runes in 0..64usize, budget in 0..64usize,
        scores in 0..64usize) {
        use sif_util::slab::make_slab;
        let mut slab = make_slab(scores, budget);
        let want_indices = if indices < budget { indices } else { 0 };
        let want_runes = if want_indices + runes < budget { runes } else { 0 };
        assert_eq!(slab.score_limit(), Some(scores));
        let (s, i, r) = slab.scratch(indices, runes);
        assert_eq!((s.len(), i.len(), r.len()), (scores, want_indices, want_runes));
        assert!(s.iter().all(|&n| n == 0));
        assert!(i.iter().all(|&n| n == 0));
        assert!(r.iter().all(|&c| c == '\0'));
        assert_eq!(slab.scores().len(), scores);
    }
}

#[test]
fn bounded_and_unbounded_slab_contracts() {
    use sif_util::slab::Slab;
    let mut default = Slab::default();
    assert_eq!(default.score_limit(), Some(100 * 1024));
    assert_eq!(default.scores().len(), 100 * 1024);
    let (_, indices, runes) = default.scratch(1024, 1023);
    assert_eq!((indices.len(), runes.len()), (1024, 1023));
    indices[0] = 42;
    runes[0] = '界';
    let (_, indices, runes) = default.scratch(1, 1);
    assert_eq!(indices, &[42]);
    assert_eq!(runes, &['界']);
    let (_, indices, runes) = default.scratch(1024, 1024);
    assert_eq!((indices.len(), runes.len()), (1024, 0));

    let mut unbounded = Slab::unbounded();
    assert_eq!(unbounded.score_limit(), None);
    let (scores, indices, runes) = unbounded.scratch(1, 1);
    assert_eq!((scores.len(), indices.len(), runes.len()), (0, 0, 0));
}

#[test]
fn trim_and_score_conversion_saturate() {
    use sif_util::{chars::to_chars, util::as_uint16};
    for (n, expected) in [
        (i32::MIN, 0),
        (-1, 0),
        (0, 0),
        (1, 1),
        (65534, 65534),
        (65535, 65535),
        (65536, 65535),
        (i32::MAX, 65535),
    ] {
        assert_eq!(as_uint16(n), expected);
    }
    for n in [65534, 65535, 65536] {
        let text = to_chars(format!("\t{}  ", "界".repeat(n)));
        assert_eq!(text.trim_length() as usize, n.min(65535));
    }
}
