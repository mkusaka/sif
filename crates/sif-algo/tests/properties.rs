mod model;

use proptest::prelude::*;

fn letter() -> impl Strategy<Value = char> {
    proptest::sample::select(model::ALPHABET)
}

proptest! {
    #[test]
    fn matchers_against_candidate_model(
        text in prop::collection::vec(letter(), 0..32),
        query in prop::collection::vec(letter(), 0..8),
        select in any::<u32>(), offset in any::<usize>(), width in 0..8usize,
        sensitive in any::<bool>(), normalize in any::<bool>(), scheme in 0..3usize,
    ) {
        model::check(&text, &query, sensitive, normalize, scheme);
        let subsequence: Vec<_> = text.iter().enumerate()
            .filter_map(|(i, &c)| ((select >> i) & 1 != 0).then_some(c)).take(8).collect();
        model::check(&text, &subsequence, sensitive, normalize, scheme);
        let start = offset % (text.len() + 1);
        model::check(&text, &text[start..(start + width).min(text.len())], sensitive, normalize, scheme);
    }
}
