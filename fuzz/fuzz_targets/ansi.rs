#![no_main]

use libfuzzer_sys::fuzz_target;
use sif_core::ansi::{extract_color, strip_ansi};

fuzz_target!(|data: &[u8]| {
    let (plain, spans, _) = extract_color(data, None, None);
    assert_eq!(plain, strip_ansi(data));
    // As in Go, runes are counted before a sequence is removed between them. Two
    // invalid parts can then join into one rune, so only valid input has a tight bound.
    let len = match std::str::from_utf8(data) {
        Ok(_) => String::from_utf8_lossy(&plain).chars().count(),
        Err(_) => plain.len(),
    };
    assert!(
        spans
            .iter()
            .all(|s| 0 <= s.offset[0] && s.offset[0] <= s.offset[1] && s.offset[1] as usize <= len)
    );
    assert!(spans.windows(2).all(|s| s[0].offset[1] <= s[1].offset[0]));
});
