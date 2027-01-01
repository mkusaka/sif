#![no_main]

use libfuzzer_sys::fuzz_target;
#[path = "../../crates/sif-util/tests/model/mod.rs"]
mod model;

fuzz_target!(|data: &[u8]| {
    let [flags, index, data @ ..] = data else {
        return;
    };
    let data = &data[..data.len().min(256)];
    let (multi, word) = (flags & 1 != 0, flags & 2 != 0);
    let cols = i32::from(flags >> 2) % 12;
    let sign = i32::from(index >> 6);
    let tab = 1 + i32::from(index % 8);
    let max = usize::from(index % 24);
    model::check_chars(
        data,
        usize::from(*index),
        ["", " x\n", "\u{a0}é"][usize::from(flags % 3)],
    );
    model::check_lines(data, multi, max, cols, sign, tab, word);
    let clusters: String = data
        .iter()
        .map(|&b| model::GRAPHEME_ALPHABET[usize::from(b) % model::GRAPHEME_ALPHABET.len()])
        .collect();
    model::check_lines(clusters.as_bytes(), multi, max, cols, sign, tab, word);
});
