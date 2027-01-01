#![no_main]

use libfuzzer_sys::fuzz_target;
#[path = "../../crates/sif-algo/tests/model/mod.rs"]
mod model;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, rest)) = data.split_first() else {
        return;
    };
    let rest = &rest[..rest.len().min(64)];
    let split = usize::from(flags >> 4).min(rest.len());
    let token = |&b: &u8| model::ALPHABET[usize::from(b) % model::ALPHABET.len()];
    let text: Vec<_> = rest[split..].iter().map(token).collect();
    let query: Vec<_> = rest[..split].iter().take(12).map(token).collect();
    let sensitive = flags & 1 != 0;
    let normalize = flags & 2 != 0;
    let scheme = usize::from((flags >> 2) & 3) % 3;
    model::check(&text, &query, sensitive, normalize, scheme);
    let start = usize::from(flags) % (text.len() + 1);
    model::check(
        &text,
        &text[start..(start + split).min(text.len())],
        sensitive,
        normalize,
        scheme,
    );
    let subsequence: Vec<_> = text
        .iter()
        .zip(rest.iter().cycle())
        .filter_map(|(&c, b)| (b & 1 == 0).then_some(c))
        .take(12)
        .collect();
    model::check(&text, &subsequence, sensitive, normalize, scheme);
});
