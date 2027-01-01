use super::super::tests::terminal;
use super::*;
use std::thread;

#[test]
fn stopped_cancel_handle_prevents_subsequent_reads() {
    let (_, mut input, _peer) = terminal(false, true);
    let cancel = input.cancel_handle();
    cancel.stop();
    assert_eq!(input.get_char(true).event_type, Invalid);
    assert_eq!(input.get_char(true).event_type, Invalid);
}

#[test]
fn light_renderer() {
    let (_, mut input, _peer) = terminal(false, true);
    let cancel = input.cancel_handle();
    let canceller = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if cancel.0.lock().unwrap().wake.is_some() {
                cancel.cancel();
                return;
            }
            assert!(Instant::now() < deadline, "cancellable read did not start");
            thread::yield_now();
        }
    });
    assert_eq!(input.get_char(true).event_type, Invalid);
    canceller.join().unwrap();

    for c in 'a'..='z' {
        for c in [c, c.to_ascii_uppercase()] {
            input.buffer = vec![c as u8];
            input.start = 0;
            assert_eq!(input.get_char(true).key_name(), c.to_string());
        }
    }
    for (sequence, name, char_sequence) in [
        ("\x1b[<", "!Invalid", false),
        ("\x1b[1;1R", "!Invalid", false),
        ("\x1b[", "!Invalid", false),
        ("\x1b[1", "!Invalid", false),
        ("\x1b[13", "!Invalid", false),
        ("\x1b[1;3", "!Invalid", false),
        ("\x1b[1;10", "!Invalid", false),
        ("\x1b[220~", "!Invalid", false),
        ("\x1b[5;30~", "!Invalid", false),
        ("\x1b[6;30~", "!Invalid", false),
        ("\x01", "ctrl-a", true),
        ("\x02", "ctrl-b", true),
        ("\x03", "ctrl-c", true),
        ("\x04", "ctrl-d", true),
        ("\x05", "ctrl-e", true),
        ("\x06", "ctrl-f", true),
        ("\x07", "ctrl-g", true),
        ("\n", "ctrl-j", true),
        ("\x0b", "ctrl-k", true),
        ("\x0c", "ctrl-l", true),
        ("\r", "enter", true),
        ("\x0e", "ctrl-n", true),
        ("\x0f", "ctrl-o", true),
        ("\x10", "ctrl-p", true),
        ("\x11", "ctrl-q", true),
        ("\x12", "ctrl-r", true),
        ("\x13", "ctrl-s", true),
        ("\x14", "ctrl-t", true),
        ("\x15", "ctrl-u", true),
        ("\x16", "ctrl-v", true),
        ("\x17", "ctrl-w", true),
        ("\x18", "ctrl-x", true),
        ("\x19", "ctrl-y", true),
        ("\x1a", "ctrl-z", true),
        ("\x00", "ctrl-space", true),
        ("\x1c", "ctrl-\\", true),
        ("\x1d", "ctrl-]", true),
        ("\x1e", "ctrl-^", true),
        ("\x1f", "ctrl-/", true),
        ("\x1ba", "alt-a", false),
        ("\x1bb", "alt-b", false),
        ("\x1bc", "alt-c", false),
        ("\x1bd", "alt-d", false),
        ("\x1be", "alt-e", false),
        ("\x1bf", "alt-f", false),
        ("\x1bg", "alt-g", false),
        ("\x1bh", "alt-h", false),
        ("\x1bi", "alt-i", false),
        ("\x1bj", "alt-j", false),
        ("\x1bk", "alt-k", false),
        ("\x1bl", "alt-l", false),
        ("\x1bm", "alt-m", false),
        ("\x1bn", "alt-n", false),
        ("\x1bo", "alt-o", false),
        ("\x1bp", "alt-p", false),
        ("\x1bq", "alt-q", false),
        ("\x1br", "alt-r", false),
        ("\x1bs", "alt-s", false),
        ("\x1bt", "alt-t", false),
        ("\x1bu", "alt-u", false),
        ("\x1bv", "alt-v", false),
        ("\x1bw", "alt-w", false),
        ("\x1bx", "alt-x", false),
        ("\x1by", "alt-y", false),
        ("\x1bz", "alt-z", false),
        ("\x1bOP", "f1", false),
        ("\x1bOQ", "f2", false),
        ("\x1bOR", "f3", false),
        ("\x1bOS", "f4", false),
        ("\x1b[15~", "f5", false),
        ("\x1b[17~", "f6", false),
        ("\x1b[18~", "f7", false),
        ("\x1b[19~", "f8", false),
        ("\x1b[20~", "f9", false),
        ("\x1b[21~", "f10", false),
        ("\x1b[23~", "f11", false),
        ("\x1b[24~", "f12", false),
        ("\x1b", "esc", false),
        ("\t", "tab", true),
        ("\x1b[Z", "shift-tab", false),
        ("\x7f", "backspace", true),
        ("\x1b\x7f", "alt-backspace", false),
        ("\x08", "ctrl-backspace", true),
        ("\x1b\x08", "ctrl-alt-backspace", false),
        ("\x1b[A", "up", false),
        ("\x1b[B", "down", false),
        ("\x1b[C", "right", false),
        ("\x1b[D", "left", false),
        ("\x1b[H", "home", false),
        ("\x1b[F", "end", false),
        ("\x1b[2~", "insert", false),
        ("\x1b[3~", "delete", false),
        ("\x1b[5~", "page-up", false),
        ("\x1b[6~", "page-down", false),
        ("\x1b[7~", "home", false),
        ("\x1b[8~", "end", false),
        ("\x1b[1;2A", "shift-up", false),
        ("\x1b[1;2B", "shift-down", false),
        ("\x1b[1;2C", "shift-right", false),
        ("\x1b[1;2D", "shift-left", false),
        ("\x1b[1;2H", "shift-home", false),
        ("\x1b[1;2F", "shift-end", false),
        ("\x1b[3;2~", "shift-delete", false),
        ("\x1b[5;2~", "shift-page-up", false),
        ("\x1b[6;2~", "shift-page-down", false),
        ("\x1b\x1b", "esc", false),
        ("\x1b\x1b[A", "alt-up", false),
        ("\x1b\x1b[B", "alt-down", false),
        ("\x1b\x1b[C", "alt-right", false),
        ("\x1b\x1b[D", "alt-left", false),
        ("\x1b[1;3A", "alt-up", false),
        ("\x1b[1;3B", "alt-down", false),
        ("\x1b[1;3C", "alt-right", false),
        ("\x1b[1;3D", "alt-left", false),
        ("\x1b[1;3H", "alt-home", false),
        ("\x1b[1;3F", "alt-end", false),
        ("\x1b[3;3~", "alt-delete", false),
        ("\x1b[3;3~1", "alt-delete", false),
        ("\x1b[5;3~", "alt-page-up", false),
        ("\x1b[6;3~", "alt-page-down", false),
        ("\x1b[1;4A", "alt-shift-up", false),
        ("\x1b[1;4B", "alt-shift-down", false),
        ("\x1b[1;4C", "alt-shift-right", false),
        ("\x1b[1;4D", "alt-shift-left", false),
        ("\x1b[1;4H", "alt-shift-home", false),
        ("\x1b[1;4F", "alt-shift-end", false),
        ("\x1b[3;4~", "alt-shift-delete", false),
        ("\x1b[5;4~", "alt-shift-page-up", false),
        ("\x1b[6;4~", "alt-shift-page-down", false),
        ("\x1b[1;5A", "ctrl-up", false),
        ("\x1b[1;5B", "ctrl-down", false),
        ("\x1b[1;5C", "ctrl-right", false),
        ("\x1b[1;5D", "ctrl-left", false),
        ("\x1b[1;5H", "ctrl-home", false),
        ("\x1b[1;5F", "ctrl-end", false),
        ("\x1b[3;5~", "ctrl-delete", false),
        ("\x1b[5;5~", "ctrl-page-up", false),
        ("\x1b[6;5~", "ctrl-page-down", false),
        ("\x1b[1;7A", "ctrl-alt-up", false),
        ("\x1b[1;7B", "ctrl-alt-down", false),
        ("\x1b[1;7C", "ctrl-alt-right", false),
        ("\x1b[1;7D", "ctrl-alt-left", false),
        ("\x1b[1;7H", "ctrl-alt-home", false),
        ("\x1b[1;7F", "ctrl-alt-end", false),
        ("\x1b[3;7~", "ctrl-alt-delete", false),
        ("\x1b[5;7~", "ctrl-alt-page-up", false),
        ("\x1b[6;7~", "ctrl-alt-page-down", false),
        ("\x1b[1;6A", "ctrl-shift-up", false),
        ("\x1b[1;6B", "ctrl-shift-down", false),
        ("\x1b[1;6C", "ctrl-shift-right", false),
        ("\x1b[1;6D", "ctrl-shift-left", false),
        ("\x1b[1;6H", "ctrl-shift-home", false),
        ("\x1b[1;6F", "ctrl-shift-end", false),
        ("\x1b[3;6~", "ctrl-shift-delete", false),
        ("\x1b[5;6~", "ctrl-shift-page-up", false),
        ("\x1b[6;6~", "ctrl-shift-page-down", false),
        ("\x1b[1;8A", "ctrl-alt-shift-up", false),
        ("\x1b[1;8B", "ctrl-alt-shift-down", false),
        ("\x1b[1;8C", "ctrl-alt-shift-right", false),
        ("\x1b[1;8D", "ctrl-alt-shift-left", false),
        ("\x1b[1;8H", "ctrl-alt-shift-home", false),
        ("\x1b[1;8F", "ctrl-alt-shift-end", false),
        ("\x1b[3;8~", "ctrl-alt-shift-delete", false),
        ("\x1b[5;8~", "ctrl-alt-shift-page-up", false),
        ("\x1b[6;8~", "ctrl-alt-shift-page-down", false),
        ("\x1b[1;9A", "alt-up", false),
        ("\x1b[1;9B", "alt-down", false),
        ("\x1b[1;9C", "alt-right", false),
        ("\x1b[1;9D", "alt-left", false),
        ("\x1b[1;9H", "alt-home", false),
        ("\x1b[1;9F", "alt-end", false),
        ("\x1b[3;9~", "alt-delete", false),
        ("\x1b[5;9~", "alt-page-up", false),
        ("\x1b[6;9~", "alt-page-down", false),
        ("\x1b[1;10A", "alt-shift-up", false),
        ("\x1b[1;10B", "alt-shift-down", false),
        ("\x1b[1;10C", "alt-shift-right", false),
        ("\x1b[1;10D", "alt-shift-left", false),
        ("\x1b[1;10H", "alt-shift-home", false),
        ("\x1b[1;10F", "alt-shift-end", false),
        ("\x1b[3;10~", "alt-shift-delete", false),
        ("\x1b[5;10~", "alt-shift-page-up", false),
        ("\x1b[6;10~", "alt-shift-page-down", false),
        ("\x1b[1;11A", "alt-up", false),
        ("\x1b[1;11B", "alt-down", false),
        ("\x1b[1;11C", "alt-right", false),
        ("\x1b[1;11D", "alt-left", false),
        ("\x1b[1;11H", "alt-home", false),
        ("\x1b[1;11F", "alt-end", false),
        ("\x1b[3;11~", "alt-delete", false),
        ("\x1b[5;11~", "alt-page-up", false),
        ("\x1b[6;11~", "alt-page-down", false),
        ("\x1b[1;12A", "alt-shift-up", false),
        ("\x1b[1;12B", "alt-shift-down", false),
        ("\x1b[1;12C", "alt-shift-right", false),
        ("\x1b[1;12D", "alt-shift-left", false),
        ("\x1b[1;12H", "alt-shift-home", false),
        ("\x1b[1;12F", "alt-shift-end", false),
        ("\x1b[3;12~", "alt-shift-delete", false),
        ("\x1b[5;12~", "alt-shift-page-up", false),
        ("\x1b[6;12~", "alt-shift-page-down", false),
        ("\x1b[1;13A", "ctrl-alt-up", false),
        ("\x1b[1;13B", "ctrl-alt-down", false),
        ("\x1b[1;13C", "ctrl-alt-right", false),
        ("\x1b[1;13D", "ctrl-alt-left", false),
        ("\x1b[1;13H", "ctrl-alt-home", false),
        ("\x1b[1;13F", "ctrl-alt-end", false),
        ("\x1b[3;13~", "ctrl-alt-delete", false),
        ("\x1b[5;13~", "ctrl-alt-page-up", false),
        ("\x1b[6;13~", "ctrl-alt-page-down", false),
        ("\x1b[1;14A", "ctrl-alt-shift-up", false),
        ("\x1b[1;14B", "ctrl-alt-shift-down", false),
        ("\x1b[1;14C", "ctrl-alt-shift-right", false),
        ("\x1b[1;14D", "ctrl-alt-shift-left", false),
        ("\x1b[1;14H", "ctrl-alt-shift-home", false),
        ("\x1b[1;14F", "ctrl-alt-shift-end", false),
        ("\x1b[3;14~", "ctrl-alt-shift-delete", false),
        ("\x1b[5;14~", "ctrl-alt-shift-page-up", false),
        ("\x1b[6;14~", "ctrl-alt-shift-page-down", false),
        ("\x1b[1;15A", "ctrl-alt-up", false),
        ("\x1b[1;15B", "ctrl-alt-down", false),
        ("\x1b[1;15C", "ctrl-alt-right", false),
        ("\x1b[1;15D", "ctrl-alt-left", false),
        ("\x1b[1;15H", "ctrl-alt-home", false),
        ("\x1b[1;15F", "ctrl-alt-end", false),
        ("\x1b[3;15~", "ctrl-alt-delete", false),
        ("\x1b[5;15~", "ctrl-alt-page-up", false),
        ("\x1b[6;15~", "ctrl-alt-page-down", false),
        ("\x1b[1;16A", "ctrl-alt-shift-up", false),
        ("\x1b[1;16B", "ctrl-alt-shift-down", false),
        ("\x1b[1;16C", "ctrl-alt-shift-right", false),
        ("\x1b[1;16D", "ctrl-alt-shift-left", false),
        ("\x1b[1;16H", "ctrl-alt-shift-home", false),
        ("\x1b[1;16F", "ctrl-alt-shift-end", false),
        ("\x1b[3;16~", "ctrl-alt-shift-delete", false),
        ("\x1b[5;16~", "ctrl-alt-shift-page-up", false),
        ("\x1b[6;16~", "ctrl-alt-shift-page-down", false),
        ("\x1bOA", "up", false),
        ("\x1bOB", "down", false),
        ("\x1bOC", "right", false),
        ("\x1bOD", "left", false),
        ("\x1bOH", "home", false),
        ("\x1bOF", "end", false),
        ("\x1b[1~", "home", false),
        ("\x1b[4~", "end", false),
        ("\x1b[11~", "f1", false),
        ("\x1b[12~", "f2", false),
        ("\x1b[13~", "f3", false),
        ("\x1b[14~", "f4", false),
    ] {
        input.buffer = sequence.as_bytes().to_vec();
        input.start = 0;
        let event = if char_sequence {
            input.get_char(true)
        } else {
            input.esc_sequence().0
        };
        if let Some(kind) = name.strip_prefix('!') {
            assert_eq!(event.event_type.to_string(), kind, "{sequence:?}");
        } else {
            assert_eq!(event.key_name(), name, "{sequence:?}");
        }
    }
}

#[test]
fn light_renderer_scroll_wheel() {
    let (_, mut input, _) = terminal(true, true);
    for (sequence, scroll, modifiers) in [
        ("\x1b[<64;1;1M", 1, ""),
        ("\x1b[<65;1;1M", -1, ""),
        ("\x1b[<66;1;1M", 0, ""),
        ("\x1b[<67;1;1M", 0, ""),
        ("\x1b[<68;1;1M", 1, "shift"),
        ("\x1b[<69;1;1M", -1, "shift"),
        ("\x1b[<70;1;1M", 0, "shift"),
        ("\x1b[<71;1;1M", 0, "shift"),
        ("\x1b[<72;1;1M", 1, "alt"),
        ("\x1b[<73;1;1M", -1, "alt"),
        ("\x1b[<74;1;1M", 0, "alt"),
        ("\x1b[<75;1;1M", 0, "alt"),
        ("\x1b[<80;1;1M", 1, "ctrl"),
        ("\x1b[<81;1;1M", -1, "ctrl"),
        ("\x1b[<82;1;1M", 0, "ctrl"),
        ("\x1b[<83;1;1M", 0, "ctrl"),
        ("\x1b[<84;1;1M", 1, "ctrl-shift"),
        ("\x1b[<85;1;1M", -1, "ctrl-shift"),
        ("\x1b[<86;1;1M", 0, "ctrl-shift"),
        ("\x1b[<87;1;1M", 0, "ctrl-shift"),
        ("\x1b[<92;1;1M", 1, "ctrl-alt-shift"),
        ("\x1b[<93;1;1M", -1, "ctrl-alt-shift"),
        ("\x1b[<94;1;1M", 0, "ctrl-alt-shift"),
        ("\x1b[<95;1;1M", 0, "ctrl-alt-shift"),
    ] {
        input.buffer = sequence.as_bytes().to_vec();
        let (event, _) = input.esc_sequence();
        assert_eq!(event.event_type, Mouse, "{sequence:?}");
        let mouse = event.mouse_event.expect("mouse event");
        assert_eq!(mouse.s, scroll, "{sequence:?}");
        assert!(!mouse.down, "{sequence:?}");
        let got: Vec<_> = [
            (mouse.ctrl, "ctrl"),
            (mouse.alt, "alt"),
            (mouse.shift, "shift"),
        ]
        .into_iter()
        .filter_map(|(flag, name)| flag.then_some(name))
        .collect();
        assert_eq!(got.join("-"), modifiers, "{sequence:?}");
    }
}
