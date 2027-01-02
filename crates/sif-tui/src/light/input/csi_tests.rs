use super::*;

#[test]
fn unknown_escape_sequence() {
    let (_, mut input, _) = super::super::tests::terminal(false, true);
    for (sequence, mouse, want, size) in [
        ("\x1b[97;5u", false, Invalid, 7),
        ("\x1b[70;5u", false, Invalid, 7),
        ("\x1b[42;5u", false, Invalid, 7),
        ("\x1b[4;5~", false, Invalid, 6),
        ("\x1b[127;5u", false, Invalid, 8),
        ("\x1b[27;5;127~", false, Invalid, 11),
        ("\x1b[57441;1u", false, Invalid, 10),
        ("\x1b\x1b[97;5u", false, Invalid, 7),
        ("\x1b[?1;2c", false, Invalid, 7),
        ("\x1b[>0;95;0c", false, Invalid, 10),
        ("\x1b[<0;1;1M", false, Invalid, 9),
        ("\x1b]11;rgb:4a4a/4a4a/4a4a\x1b\\", false, Invalid, 25),
        ("\x1b]0;a title\x07", false, Invalid, 12),
        ("\x1bP>|kitty(0.48.2)\x1b\\", false, Invalid, 19),
        ("\x1b_Gi=1;OK\x1b\\", false, Invalid, 11),
        ("\x1bP1$r\x07\x1b\\", false, Invalid, 8),
        ("\x1b]11;x\x1bX\x1b\\", false, Invalid, 6),
        ("\x1bO9;5u", false, Invalid, 6),
        ("\x1bO1;5X", false, Invalid, 6),
        ("\x1bO1;5A", false, CtrlUp, 6),
        ("\x1bOP", false, F1, 3),
        ("\x1b[a", false, Alt, 2),
        ("\x1b[9A", false, Alt, 2),
        ("\x1b[1m", false, Alt, 2),
        ("\x1b[ x", false, Alt, 2),
        ("\x1bOx", false, Alt, 2),
        ("\x1bO9A", false, Alt, 2),
        ("\x1b[3^", false, Invalid, 4),
        ("\x1b[5^", false, Invalid, 4),
        ("\x1b[3@", false, Invalid, 4),
        ("\x1b[11^", false, Invalid, 5),
        ("\x1b[7$x", false, Home, 4),
        ("\x1b[7$1x", false, Home, 4),
        ("\x1b[3$x", false, Invalid, 4),
        ("\x1b[3$1x", false, Invalid, 4),
        ("\x1b[23$x", false, Invalid, 5),
        ("\x1b[24$1x", false, Invalid, 5),
        ("\x1b[3;1u~", false, Invalid, 6),
        ("\x1b[5;1u~", false, Invalid, 6),
        ("\x1b[2$~", false, Invalid, 4),
        ("\x1b[2^~", false, Invalid, 4),
        ("\x1b[2A~", false, Invalid, 4),
        ("\x1b[4;0;10;20;0&w", false, Invalid, 15),
        ("\x1b[4;2$y", false, Invalid, 7),
        ("\x1b[2 q", false, Invalid, 5),
        ("\x1b]abc", false, Alt, 2),
        ("\x1b]11;rgb:", false, Alt, 2),
        ("\x1b]\x1b]", false, Alt, 2),
        ("\x1b]\x1b[A", false, Alt, 2),
        ("\x1bP\x1bP", false, Alt, 2),
        ("\x1b_\x1b_", false, Alt, 2),
        ("\x1b]\x1b\\", false, Alt, 2),
        ("\x1b]\x07", false, Alt, 2),
        ("\x1b]a\x07", false, Alt, 2),
        ("\x1b]1\x07", false, Alt, 2),
        ("\x1b]a\x1b[A", false, Alt, 2),
        ("\x1bPx\x1b[A", false, Alt, 2),
        ("\x1b_ab\x1bb", false, Alt, 2),
        ("\x1bXsos\x1b\\", false, Alt, 2),
        ("\x1b^status\x1b\\", false, Alt, 2),
        ("\x1b[", false, Invalid, 2),
        ("\x1b[1;5A", false, CtrlUp, 6),
        ("\x1b[3;5~", false, CtrlDelete, 6),
        ("\x1b[2~", false, Insert, 4),
        ("\x1b[200~", false, BracketedPasteBegin, 6),
        ("\x1b[Z", false, ShiftTab, 3),
        ("\x1bOA", false, Up, 3),
        ("\x1b[12;34R", false, Invalid, 8),
        ("\x1b[?2004;2$y", false, Invalid, 11),
    ] {
        input.shared.mouse.store(mouse, Relaxed);
        input.buffer = sequence.as_bytes().to_vec();
        input.start = 0;
        let (event, consumed) = input.esc_sequence();
        assert_eq!(event.event_type, want, "{sequence:?}");
        assert_eq!(consumed, size, "{sequence:?}");
        assert_eq!(
            input.start,
            usize::from(sequence.starts_with("\x1b\x1b")),
            "{sequence:?}"
        );
    }
}

#[test]
fn string_end() {
    for (buffer, want) in [
        ("\x1b]0;t\x07", 6),
        ("\x1b]0;t\x1b\\", 7),
        ("\x1b_G\x1b\\", 5),
        ("\x1bP1$r\x07\x1b\\", 8),
        ("\x1bP\x07", 0),
        ("\x1b_Gi=1\x07", 0),
        ("\x1b]foo\x1bX\x1b\\", 5),
        ("\x1b]foo\x1bP", 5),
        ("\x1b]\x1b]", 2),
        ("\x1b]0;t", 0),
        ("\x1b]0;t\x1b", 0),
        ("\x1b]foo\x1b", 0),
        ("\x1b]", 0),
        ("\x1b", 0),
    ] {
        assert_eq!(
            super::string_end(buffer.as_bytes()).unwrap_or(0) as i32,
            want,
            "{buffer:?}"
        );
    }
}

#[test]
fn still_arriving() {
    for (buffer, want) in [
        ("\x1b[97;5u\x07\x1b[", false),
        ("\x1b[97;5u\x1b[", false),
        ("\x1b[3;\x07\x1b[", false),
        ("\x1b[1;\x07", false),
        ("\x1b[1;", true),
        ("\x1b[", true),
        ("\x1bO1", true),
        ("\x1b[<0;1", true),
    ] {
        assert_eq!(super::still_arriving(buffer.as_bytes()), want, "{buffer:?}");
    }
}

#[test]
fn string_reply() {
    for (buffer, want) in [
        ("\x1b]11;rgb:1/2/3\x07", true),
        ("\x1b]0;title\x07", true),
        ("\x1b]52;c;YWJj\x1b\\", true),
        ("\x1bP>|kitty(0.48.2)\x1b\\", true),
        ("\x1bP!|0\x1b\\", true),
        ("\x1bP1$r0m\x1b\\", true),
        ("\x1bP0+r\x1b\\", true),
        ("\x1b_Gi=1;OK\x1b\\", true),
        ("\x1b]\x07", false),
        ("\x1b]a\x07", false),
        ("\x1b]1\x07", false),
        ("\x1b];\x07", false),
        ("\x1bPx\x1b\\", false),
        ("\x1bP1\x1b\\", false),
        ("\x1b_ab\x1b\\", false),
        ("\x1b_G\x1b\\", false),
    ] {
        assert_eq!(super::string_reply(buffer.as_bytes()), want, "{buffer:?}");
    }
}

#[test]
fn csi_end() {
    for (buffer, want) in [
        ("\x1b[97;5u", 7),
        ("\x1b[A", 3),
        ("\x1b[<0;1;1M", 9),
        ("\x1b[?2004;2$y", 11),
        ("\x1b[7$x", 4),
        ("\x1b[23$", 5),
        ("\x1b[4;2$y", 7),
        ("\x1b[97;5", 0),
        ("\x1b[", 0),
        ("\x1b[1\x01A", -1),
        ("\x1b[\x07", -1),
    ] {
        assert_eq!(
            super::csi_end(buffer.as_bytes()).map_or(-1, |n| n.unwrap_or(0) as i32),
            want,
            "{buffer:?}"
        );
    }
}

#[test]
fn mouse_reports_cell_and_modifiers_without_treating_drag_as_a_press() {
    let (_, mut input, _) = super::super::tests::terminal(true, true);
    for (frame, down, left, scroll, modifiers, press) in [
        ("\x1b[<0;5;3M", true, true, 0, false, true),
        ("\x1b[<0;5;3m", false, true, 0, false, false),
        ("\x1b[<32;5;3M", true, true, 0, false, false),
        ("\x1b[<92;5;3M", false, false, 1, true, false),
    ] {
        // A buffered Escape key must not become part of the mouse report.
        input.buffer = [b"x\x1b", frame.as_bytes()].concat();
        input.start = 1;
        input.prev_down = None;
        let (event, consumed) = input.esc_sequence();
        assert_eq!(event.event_type, Mouse);
        assert_eq!(consumed, frame.len());
        assert_eq!(input.start, 2);
        let mouse = event.mouse_event.unwrap();
        assert_eq!((mouse.x, mouse.y), (4, 2));
        assert_eq!((mouse.down, mouse.left, mouse.s), (down, left, scroll));
        assert_eq!(
            (mouse.ctrl, mouse.alt, mouse.shift),
            (modifiers, modifiers, modifiers)
        );
        // Only an actual press may restart the double-click interval.
        assert_eq!(input.prev_down.is_some(), press);
    }
}

#[test]
fn two_clicks_on_the_same_cell_only_double_click_within_the_interval() {
    let (_, mut input, _) = super::super::tests::terminal(true, true);
    let now = Instant::now();
    for (timestamp, double) in [
        (now.checked_sub(DOUBLE_CLICK_DURATION).unwrap(), false),
        // A future timestamp keeps elapsed() at zero, even if the test is preempted.
        (now + Duration::from_secs(60), true),
    ] {
        input.prev_down = Some(timestamp);
        input.previous_click = Some((4, 2));
        input.last_click = Some((4, 2));
        input.buffer = b"\x1b[<0;5;3m".to_vec();
        input.start = 0;
        let (event, _) = input.esc_sequence();
        assert_eq!(event.mouse_event.unwrap().double, double);
    }
}

#[test]
fn key_after_sequence() {
    let (_, mut input, _) = super::super::tests::terminal(false, true);
    for (sequence, mouse, want, size) in [
        ("\x1b[15~x", false, F5, 5),
        ("\x1b[3;5~x", false, CtrlDelete, 6),
        ("\x1b[5;13~x", false, CtrlAltPageUp, 7),
        ("\x1b[6;2~\x1b[A", false, ShiftPageDown, 6),
        ("\x1b[2\r", false, Alt, 2),
        ("\x1b[12\x03", false, Alt, 2),
        ("\x1bO2\x07", false, Alt, 2),
        ("\x1b[4x", false, Alt, 2),
        ("\x1b[7\r", false, Alt, 2),
        ("\x1b[7~x", false, Home, 4),
        ("\x1b[8^x", false, End, 4),
        ("\x1b[<0;5;3Mx", true, Mouse, 9),
        ("\x1b[<0;1;\x1b[AM", true, Invalid, 3),
        ("\x1b[<0;1;1xM", true, Invalid, 9),
    ] {
        input.shared.mouse.store(mouse, Relaxed);
        input.buffer = sequence.as_bytes().to_vec();
        input.start = 0;
        let (event, consumed) = input.esc_sequence();
        assert_eq!(event.event_type, want, "{sequence:?}");
        assert_eq!(consumed, size, "{sequence:?}");
    }
}
