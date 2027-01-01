#![no_main]

use libfuzzer_sys::fuzz_target;
use sif_core::ansi::{extract_color, strip_ansi};

fuzz_target!(|data: &[u8]| {
    let (plain, spans, _) = extract_color(data, None, None);
    assert_eq!(plain, strip_ansi(data));
    let len = plain
        .utf8_chunks()
        .map(|c| c.valid().chars().count() + c.invalid().len())
        .sum::<usize>();
    assert!(
        spans
            .iter()
            .all(|s| 0 <= s.offset[0] && s.offset[0] <= s.offset[1] && s.offset[1] as usize <= len)
    );
    assert!(spans.windows(2).all(|s| s[0].offset[1] <= s[1].offset[0]));
});
