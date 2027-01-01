#![no_main]

use libfuzzer_sys::fuzz_target;
use sif_core::terminal::exercise_placeholder_parser;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    exercise_placeholder_parser(&text);
    exercise_placeholder_parser(&format!("{{{text}}} \\{{q:s{text}}} {{fzf:{text}}}"));
    // Bias another case toward recognized flag/range syntax.
    let alphabet = b"{}\\+*srfnq:012.-,";
    let template: String = data
        .iter()
        .map(|&b| char::from(alphabet[usize::from(b) % alphabet.len()]))
        .collect();
    exercise_placeholder_parser(&template);
});
