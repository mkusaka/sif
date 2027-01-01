#![no_main]

use libfuzzer_sys::fuzz_target;
#[path = "../../crates/sif-util/tests/model/mod.rs"]
mod model;

fuzz_target!(|data: &[u8]| {
    let data = &data[..data.len().min(256)];
    model::check_width(data);
    let clusters: String = data
        .iter()
        .map(|&b| model::GRAPHEME_ALPHABET[usize::from(b) % model::GRAPHEME_ALPHABET.len()])
        .collect();
    model::check_width(clusters.as_bytes());
});
