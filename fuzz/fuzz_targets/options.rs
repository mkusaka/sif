#![no_main]

use libfuzzer_sys::fuzz_target;
use sif_core::{
    actions::{Keymap, parse_keymap, parse_single_action_list},
    options::parse_options_with_env,
};

fuzz_target!(|data: &[u8]| {
    let Some((&kind, value)) = data.split_first() else {
        return;
    };
    let value = String::from_utf8_lossy(value);
    let flags = [
        "height",
        "preview-window",
        "color",
        "nth",
        "delimiter",
        "bind",
        "margin",
        "layout",
        "tmux",
        "tiebreak",
        "info",
        "with-nth",
        "marker-multi-line",
        "algo",
    ];
    let args = if kind.is_multiple_of(2) {
        vec![format!(
            "--{}={value}",
            flags[usize::from(kind / 2) % flags.len()]
        )]
    } else {
        value.split('\0').map(str::to_owned).collect()
    };
    let _ = parse_options_with_env(false, &args, &|_| None, false);
    let _ = parse_keymap(&mut Keymap::default(), &value);
    let _ = parse_single_action_list(&value, true);
});
