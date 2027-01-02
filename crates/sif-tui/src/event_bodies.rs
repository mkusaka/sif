verified_constants! {
    /// User input and synthetic terminal events, in Go discriminant order.
    #[repr(u8)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum EventType {
        Rune,

        CtrlA,
        CtrlB,
        CtrlC,
        CtrlD,
        CtrlE,
        CtrlF,
        CtrlG,
        CtrlH,
        Tab,
        CtrlJ,
        CtrlK,
        CtrlL,
        Enter,
        CtrlN,
        CtrlO,
        CtrlP,
        CtrlQ,
        CtrlR,
        CtrlS,
        CtrlT,
        CtrlU,
        CtrlV,
        CtrlW,
        CtrlX,
        CtrlY,
        CtrlZ,
        Esc,
        CtrlSpace,
        // https://apple.stackexchange.com/questions/24261/how-do-i-send-c-that-is-control-slash-to-the-terminal
        CtrlBackSlash,
        CtrlRightBracket,
        CtrlCaret,
        CtrlSlash,
        ShiftTab,
        Backspace,
        Delete,
        PageUp,
        PageDown,
        Up,
        Down,
        Left,
        Right,
        Home,
        End,
        Insert,
        ShiftUp,
        ShiftDown,
        ShiftLeft,
        ShiftRight,
        ShiftDelete,
        ShiftHome,
        ShiftEnd,
        ShiftPageUp,
        ShiftPageDown,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
        AltBackspace,
        AltUp,
        AltDown,
        AltLeft,
        AltRight,
        AltDelete,
        AltHome,
        AltEnd,
        AltPageUp,
        AltPageDown,
        AltShiftUp,
        AltShiftDown,
        AltShiftLeft,
        AltShiftRight,
        AltShiftDelete,
        AltShiftHome,
        AltShiftEnd,
        AltShiftPageUp,
        AltShiftPageDown,
        CtrlUp,
        CtrlDown,
        CtrlLeft,
        CtrlRight,
        CtrlHome,
        CtrlEnd,
        CtrlBackspace,
        CtrlDelete,
        CtrlPageUp,
        CtrlPageDown,
        Alt,
        CtrlAlt,
        CtrlAltUp,
        CtrlAltDown,
        CtrlAltLeft,
        CtrlAltRight,
        CtrlAltHome,
        CtrlAltEnd,
        CtrlAltBackspace,
        CtrlAltDelete,
        CtrlAltPageUp,
        CtrlAltPageDown,
        CtrlShiftUp,
        CtrlShiftDown,
        CtrlShiftLeft,
        CtrlShiftRight,
        CtrlShiftHome,
        CtrlShiftEnd,
        CtrlShiftDelete,
        CtrlShiftPageUp,
        CtrlShiftPageDown,
        CtrlAltShiftUp,
        CtrlAltShiftDown,
        CtrlAltShiftLeft,
        CtrlAltShiftRight,
        CtrlAltShiftHome,
        CtrlAltShiftEnd,
        CtrlAltShiftDelete,
        CtrlAltShiftPageUp,
        CtrlAltShiftPageDown,
        Mouse,
        DoubleClick,
        LeftClick,
        RightClick,
        SLeftClick,
        SRightClick,
        ScrollUp,
        ScrollDown,
        SScrollUp,
        SScrollDown,
        PreviewScrollUp,
        PreviewScrollDown,
        Preview2ScrollUp,
        Preview2ScrollDown,
        // Synthetic / non-user events. Everything from Invalid onward is
        // either internally generated or a state-change notification, not
        // direct user input. Use `>= Invalid` to gate activity tracking.
        // BracketedPasteBegin/End sit here too: they enclose user input
        // (which arrives as Rune events) and should not appear in FZF_KEY.
        Invalid,
        Fatal,
        BracketedPasteBegin,
        BracketedPasteEnd,
        Resize,
        Change,
        BackwardEOF,
        Start,
        Load,
        Focus,
        One,
        Zero,
        Result,
        Jump,
        JumpCancel,
        ClickHeader,
        ClickFooter,
        Multi,
        Every,
        ResultFinal,
    }
}

verified_kernel! {
    #[inline]
    fn hex_digit(b: u8) -> [digit: Option<i32>]
    requires []
    ensures [digit == crate::lemmas_pglyph::nibble(b)] {
        match b {
            b'0'..=b'9' => Some(i32::from(b - b'0')),
            b'a'..=b'f' => Some(i32::from(b - b'a') + 10),
            b'A'..=b'F' => Some(i32::from(b - b'A') + 10),
            _ => None,
        }
    }
}

verified_kernel! {
    #[inline]
    fn hex_pair(a: u8, b: u8) -> [value: i32]
    requires []
    ensures [value == crate::lemmas_pglyph::hex_component(a, b), -15 <= value <= 255] {
        let Some(lo) = hex_digit(b) else { return 0; };
        match a {
            b'+' => lo,
            b'-' => -lo,
            _ => if let Some(hi) = hex_digit(a) { 16 * hi + lo } else { 0 },
        }
    }
}

verified_kernel! {
    #[inline]
    fn parse_rgb(bytes: &[u8]) -> [packed: i32]
    requires [bytes.len() >= 7]
    ensures [
        packed as int == 0x1000000 + 65536 * crate::lemmas_pglyph::hex_component(bytes@[1], bytes@[2])
            + 256 * crate::lemmas_pglyph::hex_component(bytes@[3], bytes@[4])
            + crate::lemmas_pglyph::hex_component(bytes@[5], bytes@[6]),
    ] {
        let r = hex_pair(bytes[1], bytes[2]);
        let g = hex_pair(bytes[3], bytes[4]);
        let b = hex_pair(bytes[5], bytes[6]);
        0x1000000 + r * 65536 + g * 256 + b
    }
}

verified_constants! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum SgrColor {
        Rgb(i32, i32, i32),
        Direct(i32),
        Indexed(i32),
        Unset,
    }
}

verified_kernel! {
    #[inline]
    fn sgr_color(color: i32, primary: i32) -> [sgr: SgrColor]
    requires [primary == 38 || primary == 48 || primary == 58]
    ensures [sgr == crate::lemmas_pglyph::sgr_value(color, primary)] {
        if color > 0 && color & 0x1000000 != 0 {
            let r = (color >> 16) & 255;
            let g = (color >> 8) & 255;
            let b = color & 255;
            kernel_proof! {
                let bits = color as u32;
                assert(r == (bits / 65536 % 256) as i32 && g == (bits / 256 % 256) as i32 && b == (bits % 256) as i32)
                    by (bit_vector) requires bits == color as u32, r == (color >> 16) & 255,
                        g == (color >> 8) & 255, b == color & 255;
                assert(bits as int == color as int);
                assert(r == (color as int / 65536 % 256) as i32);
                assert(g == (color as int / 256 % 256) as i32);
                assert(b == (color as int % 256) as i32);
            }
            SgrColor::Rgb(r, g, b)
        } else if primary != 58 && (0..8).contains(&color) {
            SgrColor::Direct(color + primary - 8)
        } else if primary != 58 && (8..16).contains(&color) {
            SgrColor::Direct(color + primary + 44)
        } else if (0..256).contains(&color) {
            SgrColor::Indexed(color)
        } else {
            SgrColor::Unset
        }
    }
}

verified_constants! {
    pub(crate) struct MouseButtons {
        pub(crate) wheel: bool,
        pub(crate) scroll: i32,
        pub(crate) left: bool,
        pub(crate) drag: bool,
        pub(crate) ctrl: bool,
        pub(crate) alt: bool,
        pub(crate) shift: bool,
    }
}

verified_kernel! {
    #[inline]
    fn mouse_buttons(code: i32) -> [buttons: MouseButtons]
    requires [code >= 0]
    ensures [
        buttons.wheel == (code >= 64),
        buttons.scroll == if code < 64 { 0 } else if code % 4 == 0 { 1 } else if code % 4 == 1 { -1 } else { 0 },
        buttons.left == (code % 4 == 0),
        buttons.drag == (code / 32 % 2 == 1),
        buttons.ctrl == (code / 16 % 2 == 1),
        buttons.alt == (code / 8 % 2 == 1),
        buttons.shift == (code / 4 % 2 == 1),
    ] {
        let wheel = code >= 64;
        let scroll = if wheel {
            match code & 3 { 0 => 1, 1 => -1, _ => 0 }
        } else { 0 };
        kernel_proof! {
            let n = code as u32;
            assert(code & 3 == (n % 4) as i32
                && (code & 32 != 0) == (n / 32 % 2 == 1)
                && (code & 16 != 0) == (n / 16 % 2 == 1)
                && (code & 8 != 0) == (n / 8 % 2 == 1)
                && (code & 4 != 0) == (n / 4 % 2 == 1)) by (bit_vector) requires n == code as u32;
        }
        MouseButtons {
            wheel, scroll, left: code & 3 == 0, drag: code & 32 != 0,
            ctrl: code & 16 != 0, alt: code & 8 != 0, shift: code & 4 != 0,
        }
    }
}

verified_kernel! {
    #[inline]
    fn click_update(previous: Option<(i32, i32)>, last: Option<(i32, i32)>,
        recent: bool, down: bool, drag: bool, left: bool, position: (i32, i32))
        -> [result: (Option<(i32, i32)>, Option<(i32, i32)>, bool)]
    requires []
    ensures [
        result.2 <==> (!down || drag) && recent && last.is_some() && previous == last,
        down && !drag ==> result.0 == if left && recent { last } else { None },
        down && !drag ==> result.1 == if left { Some(position) } else { None },
        (!down || drag) && !result.2 ==> result.0 == previous && result.1 == last,
        result.2 ==> result.0.is_none() && result.1.is_none(),
    ] {
        if down && !drag {
            (if left && recent { last } else { None }, if left { Some(position) } else { None }, false)
        } else if recent && last.is_some() && previous == last {
            (None, None, true)
        } else {
            (previous, last, false)
        }
    }
}

verified_kernel! {
    #[inline]
    fn continuation_columns(initial: i32, sign: i32) -> [columns: i32]
    requires [i32::MIN <= initial as int - sign <= i32::MAX]
    ensures [columns == vstd::math::max(1, initial as int - sign)] {
        (initial - sign).max(1)
    }
}

verified_kernel! {
    #[inline]
    fn fits_cluster(prefix: i32, width: i32, next: i32, columns: i32) -> [fits: bool]
    requires [i32::MIN <= prefix as int + width <= i32::MAX,
              i32::MIN <= prefix as int + width + next <= i32::MAX]
    ensures [fits == (prefix as int + width + next <= columns)] {
        prefix + width + next <= columns
    }
}

use super::{csi_end, decode_scalar, digits, modifier, offset_reply, string_end};
verified_kernel! {
    #[inline]
    fn wrap_push(prefix: i32, width: i32, columns: i32, next: i32, continuation: i32)
        -> [state: (i32, i32, i32, Option<i32>)]
    requires [
        i32::MIN <= prefix as int + width <= i32::MAX,
        i32::MIN <= prefix as int + width + next <= i32::MAX,
        prefix as int + width + next <= columns ==> i32::MIN <= width as int + next <= i32::MAX,
    ]
    ensures [
        state.3.is_some() <==> prefix as int + width + next > columns,
        state.3.is_some() ==> state == (0i32, next, continuation, Some(width)),
        state.3.is_none() ==> state == (prefix, (width as int + next) as i32, columns, None),
    ] {
        if fits_cluster(prefix, width, next, columns) {
            (prefix, width + next, columns, None)
        } else {
            (0, next, continuation, Some(width))
        }
    }
}

verified_kernel! {
    #[inline]
    fn next_fill_row(row: i32, height: i32) -> [next: Option<i32>]
    requires [row < i32::MAX]
    ensures [
        next.is_some() <==> row as int + 1 < height,
        next.is_some() ==> next.unwrap() as int == row as int + 1,
    ] {
        let next = row + 1;
        if next < height { Some(next) } else { None }
    }
}

use EventType::*;

verified_kernel! {
    #[inline]
    fn byte_or_zero(bytes: &[u8], i: usize) -> [b: u8]
    requires []
    ensures [b == crate::lemmas_pglyph::byte_at(bytes@, i as int), b != 0 ==> i < bytes.len()] {
        if i < bytes.len() { bytes[i] } else { 0 }
    }
}

verified_kernel! {
    #[inline]
    fn meta_modifier(c: u8) -> [out: Option<usize>]
    requires []
    ensures [out == crate::lemmas_pglyph::meta_index(c), out.is_some() ==> out.unwrap() < 8] {
        match c {
            b'0' | b'2' => Some(3),
            b'1' => Some(2),
            b'3' | b'5' => Some(6),
            b'4' | b'6' => Some(7),
            _ => None,
        }
    }
}

verified_kernel! {
    #[inline]
    fn nav(c: u8, m: usize) -> [out: EventType]
    requires [m < 8]
    ensures [out == crate::lemmas_pglyph::navigation(c, m as int), out != Alt] {
        let events = match c {
            b'A' => [
                Up,
                ShiftUp,
                AltUp,
                AltShiftUp,
                CtrlUp,
                CtrlShiftUp,
                CtrlAltUp,
                CtrlAltShiftUp,
            ],
            b'B' => [
                Down,
                ShiftDown,
                AltDown,
                AltShiftDown,
                CtrlDown,
                CtrlShiftDown,
                CtrlAltDown,
                CtrlAltShiftDown,
            ],
            b'C' => [
                Right,
                ShiftRight,
                AltRight,
                AltShiftRight,
                CtrlRight,
                CtrlShiftRight,
                CtrlAltRight,
                CtrlAltShiftRight,
            ],
            b'D' => [
                Left,
                ShiftLeft,
                AltLeft,
                AltShiftLeft,
                CtrlLeft,
                CtrlShiftLeft,
                CtrlAltLeft,
                CtrlAltShiftLeft,
            ],
            b'H' => [
                Home,
                ShiftHome,
                AltHome,
                AltShiftHome,
                CtrlHome,
                CtrlShiftHome,
                CtrlAltHome,
                CtrlAltShiftHome,
            ],
            b'F' => [
                End,
                ShiftEnd,
                AltEnd,
                AltShiftEnd,
                CtrlEnd,
                CtrlShiftEnd,
                CtrlAltEnd,
                CtrlAltShiftEnd,
            ],
            _ => return Invalid,
        };
        events[m]
    }

}

verified_kernel! {
    #[inline]
    fn numeric_key(bytes: &[u8], third: u8, size: &mut usize) -> [out: Option<EventType>]
    requires [3 <= *old(size) <= bytes.len(), b'1' <= third <= b'8']
    ensures [
        3 <= *final(size) <= bytes.len(), out != Some(Alt),
        out == if bytes.len() < 4 || crate::lemmas_pglyph::supported_csi_frame(bytes@) {
            crate::lemmas_pglyph::numeric_event(bytes@, third)
        } else { None },
    ] {
        let Some(&fourth) = bytes.get(3) else {
            return Some(Invalid);
        };
        let frame = csi_end(bytes);
        if frame.is_err() {
            kernel_proof! {
                use crate::lemmas_pterm::*;
                if crate::lemmas_pglyph::supported_csi_frame(bytes@) {
                    let i = choose|i: int| 2 <= i < bytes.len()
                        && all_csi_parameters(bytes@, i) && no_csi_final(bytes@, i)
                        && !csi_parameter(#[trigger] bytes@[i]) && !csi_final(bytes@, i);
                    crate::lemmas_pglyph::supported_frame_not_malformed(bytes@, i);
                }
            }
            return None;
        }
        kernel_proof! {
            use crate::lemmas_pterm::*;
            if let Ok(Some(end)) = frame {
                assert(exists|i: int| 2 <= i < bytes.len() && #[trigger] csi_final(bytes@, i)
                    && all_csi_parameters(bytes@, i)) by {
                    let i = end as int - 1;
                    assert(csi_final(bytes@, i));
                }
            }
            assert(crate::lemmas_pglyph::supported_csi_frame(bytes@));
        }
        *size = 4;
        let rxvt = matches!(fourth, b'~' | b'$' | b'^' | b'@');
        let event = match third {
            b'2' => {
                if fourth == b'~' {
                    return Some(Insert);
                }
                if byte_or_zero(bytes, 4) == b'~' {
                    *size = 5;
                    match fourth {
                        b'0' => return Some(F9),
                        b'1' => return Some(F10),
                        b'3' => return Some(F11),
                        b'4' => return Some(F12),
                        _ => {}
                    }
                }
                if fourth == b'0' && matches!(byte_or_zero(bytes, 4), b'0' | b'1') && byte_or_zero(bytes, 5) == b'~' {
                    *size = 6;
                    return Some(if byte_or_zero(bytes, 4) == b'0' {
                        BracketedPasteBegin
                    } else {
                        BracketedPasteEnd
                    });
                }
                Invalid
            }
            b'3' | b'5' | b'6' => {
                let events = match third {
                    b'3' => [
                        Delete,
                        ShiftDelete,
                        AltDelete,
                        AltShiftDelete,
                        CtrlDelete,
                        CtrlShiftDelete,
                        CtrlAltDelete,
                        CtrlAltShiftDelete,
                    ],
                    b'5' => [
                        PageUp,
                        ShiftPageUp,
                        AltPageUp,
                        AltShiftPageUp,
                        CtrlPageUp,
                        CtrlShiftPageUp,
                        CtrlAltPageUp,
                        CtrlAltShiftPageUp,
                    ],
                    _ => [
                        PageDown,
                        ShiftPageDown,
                        AltPageDown,
                        AltShiftPageDown,
                        CtrlPageDown,
                        CtrlShiftPageDown,
                        CtrlAltPageDown,
                        CtrlAltShiftPageDown,
                    ],
                };
                if fourth == b'~' {
                    return Some(events[0]);
                }
                if byte_or_zero(bytes, 6) == b'~' && byte_or_zero(bytes, 4) == b'1' {
                    *size = 7;
                    if let Some(m) = meta_modifier(byte_or_zero(bytes, 5)) {
                        return Some(events[m]);
                    }
                }
                if byte_or_zero(bytes, 5) == b'~' {
                    *size = 6;
                    match modifier(byte_or_zero(bytes, 4)) {
                        Some(m) if m != 0 => return Some(events[m]),
                        _ => {}
                    }
                }
                Invalid
            }
            b'4' | b'8' => if rxvt { End } else { return None; },
            b'7' if rxvt => Home,
            b'1' => match fourth {
                b'~' => Home,
                b'1'..=b'5' | b'7'..=b'9' => {
                    if byte_or_zero(bytes, 4) == b'~' {
                        *size = 5;
                        [F1, F2, F3, F4, F5, Invalid, F6, F7, F8][(fourth - b'1') as usize]
                    } else {
                        Invalid
                    }
                }
                b';' => {
                    if bytes.len() < 6 {
                        return Some(Invalid);
                    }
                    *size = 6;
                    if let Some(m) = modifier(byte_or_zero(bytes, 4)) {
                        let mut c = byte_or_zero(bytes, 5);
                        let meta = if byte_or_zero(bytes, 4) == b'1' { meta_modifier(c) } else { None };
                        let m = if let Some(m) = meta {
                            if bytes.len() < 7 {
                                return Some(Invalid);
                            }
                            *size = 7;
                            c = byte_or_zero(bytes, 6);
                            m
                        } else {
                            m
                        };
                        if matches!(c, b'A'..=b'D' | b'H' | b'F') {
                            return Some(nav(c, m));
                        }
                    }
                    return None;
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(event)
    }

}

verified_constants! {
    pub(crate) const CONTROL: [EventType; 32] = [
        CtrlSpace,
        CtrlA,
        CtrlB,
        CtrlC,
        CtrlD,
        CtrlE,
        CtrlF,
        CtrlG,
        CtrlBackspace,
        Tab,
        CtrlJ,
        CtrlK,
        CtrlL,
        Enter,
        CtrlN,
        CtrlO,
        CtrlP,
        CtrlQ,
        CtrlR,
        CtrlS,
        CtrlT,
        CtrlU,
        CtrlV,
        CtrlW,
        CtrlX,
        CtrlY,
        CtrlZ,
        Esc,
        CtrlBackSlash,
        CtrlRightBracket,
        CtrlCaret,
        CtrlSlash,
    ];

}

verified_kernel! {
    #[inline]
    fn csi_introducer(b: u8) -> [yes: bool]
    requires []
    ensures [yes == (b == b'[' || b == b'O')] {
        matches!(b, b'[' | b'O')
    }
}

verified_kernel! {
    #[inline]
    fn paste_reply(bytes: &[u8]) -> [mode: Option<(usize, (i32, i32))>]
    requires []
    ensures [
        mode.is_some() <==> crate::lemmas_pglyph::is_paste_reply(bytes@),
        mode.is_some() ==> mode.unwrap().0 == 11 && bytes.len() >= 11
            && mode.unwrap().1 == ((bytes@[8] as int - b'0') as i32, 0i32),
    ] {
        if bytes.len() >= 11 && bytes[0] == 27 && bytes[1] == b'[' && bytes[2] == b'?'
            && bytes[3] == b'2' && bytes[4] == b'0' && bytes[5] == b'0' && bytes[6] == b'4'
            && bytes[7] == b';' && matches!(bytes[8], b'0'..=b'4') && bytes[9] == b'$' && bytes[10] == b'y'
        {
            Some((11, (i32::from(bytes[8] - b'0'), 0)))
        } else {
            None
        }
    }
}

verified_kernel! {
    #[inline]
    fn string_reply(bytes: &[u8]) -> [yes: bool]
    requires []
    ensures [yes == crate::lemmas_pglyph::is_string_reply(bytes@)] {
        let Some(payload) = bytes.get(2..) else { return false; };
        match bytes[1] {
            b']' => {
                let result = digits(payload);
                kernel_proof! { crate::lemmas_pglyph::osc_reply(payload@, result); }
                if let Some(n) = result { n < payload.len() && payload[n] == b';' } else { false }
            },
            b'P' => payload.len() >= 2 && matches!(payload[0], b'>' | b'!') && payload[1] == b'|'
                || payload.len() >= 3 && matches!(payload[0], b'0' | b'1') && matches!(payload[1], b'$' | b'+') && payload[2] == b'r',
            b'_' => payload.len() >= 3 && payload[0] == b'G' && payload[1].is_ascii_alphabetic() && payload[2] == b'=',
            _ => false,
        }
    }
}

verified_kernel! {
    #[inline]
    fn ordinary_key(bytes: &[u8]) -> [out: (EventType, char, usize)]
    requires [bytes.len() > 0]
    ensures [
        1 <= out.2 <= bytes.len(),
        bytes@[0] < 32 ==> out == (CONTROL@[bytes@[0] as int], '\0', 1usize),
        bytes@[0] == 127 ==> out == (Backspace, '\0', 1usize),
        bytes@[0] >= 32 && bytes@[0] != 127 ==>
            out == if crate::lemmas_pglyph::decode_head(bytes@) == '\u{fffd}' { (Esc, '\0', 1usize) }
                else { (Rune, crate::lemmas_pglyph::decode_head(bytes@), crate::lemmas_ptext::scalar_step(bytes@) as usize) },
    ] {
        match bytes[0] {
            c @ 0..=31 => (CONTROL[c as usize], '\0', 1),
            127 => (Backspace, '\0', 1),
            _ => {
                let (c, n) = decode_scalar(bytes);
                if c == '\u{fffd}' { (Esc, '\0', 1) } else { (Rune, c, n) }
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn escape_key(input: &[u8]) -> [out: (EventType, char, usize, usize)]
    requires [!input.is_empty(), input@[0] == 27]
    ensures [
        1 <= out.2 && out.2 as int + out.3 <= input.len(),
        out.3 <= 1,
        out.0 == Alt ==> {
            let payload = input@.skip(out.3 as int + 1);
            out.1 == crate::lemmas_pglyph::decode_head(payload)
                && out.2 as int == 1 + crate::lemmas_ptext::scalar_step(payload)
        },
        input.len() == 1 ==> out == (Esc, '\0', 1usize, 0usize),
        input.len() >= 2 && input@[1] == 8 ==> out == (CtrlAltBackspace, '\0', 2usize, 0usize),
        input.len() >= 2 && 1 <= input@[1] <= 26 && input@[1] != 8 ==>
            out.0 == CtrlAlt && out.1 as int == input@[1] as int + 96 && out.2 == 2 && out.3 == 0,
        {
            let skipped = crate::lemmas_pglyph::escape_prefix(input@);
            let frame = input@.skip(skipped);
            let short = crate::lemmas_pglyph::short_escape(frame[2], 2 * skipped);
            frame.len() >= 3 && (frame[1] == b'[' || frame[1] == b'O') && short.is_some()
                ==> out == (short.unwrap(), '\0', 3usize, skipped as usize)
        },
    ] {
        if input.len() < 2 { return (Esc, '\0', 1, 0); }
        if let Some((end, _)) = offset_reply(input, false) { return (Invalid, '\0', end, 0); }
        if let Some((end, _)) = paste_reply(input) { return (Invalid, '\0', end, 0); }
        if input[1] == 8 { return (CtrlAltBackspace, '\0', 2, 0); }
        if (1..=26).contains(&input[1]) {
            return (CtrlAlt, (input[1] + b'a' - 1) as char, 2, 0);
        }
        let alt = input.len() > 2 && input[1] == 27;
        let skipped = alt as usize;
        let bytes = &input[skipped..];
        match bytes[1] {
            27 => return (Esc, '\0', 2, skipped),
            127 => return (AltBackspace, '\0', 2, skipped),
            b'[' | b'O' => {
                let Some(&third) = bytes.get(2) else { return (Invalid, '\0', 2, skipped); };
                let mut size = 3;
                let result = match third {
                    b'A'..=b'D' => Some(nav(third, if alt { 2 } else { 0 })),
                    b'H' => Some(Home),
                    b'F' => Some(End),
                    b'Z' => Some(ShiftTab),
                    b'P' => Some(F1),
                    b'Q' => Some(F2),
                    b'R' => Some(F3),
                    b'S' => Some(F4),
                    b'<' => Some(Mouse),
                    b'1'..=b'8' => numeric_key(bytes, third, &mut size),
                    _ => None,
                };
                if let Some(key) = result { return (key, '\0', size, skipped); }
                match csi_end(bytes) {
                    Ok(Some(end)) if end > 4 => return (Invalid, '\0', end, skipped),
                    _ => {}
                }
            }
            b']' | b'P' | b'_' => {
                match string_end(bytes) {
                    Some(end) if string_reply(bytes) => return (Invalid, '\0', end, skipped),
                    _ => {}
                }
            }
            _ => {}
        }
        let payload = &bytes[1..];
        let (c, n) = decode_scalar(payload);
        kernel_proof! { assert(payload@ =~= input@.skip(skipped as int + 1)); }
        (Alt, c, 1 + n, skipped)
    }
}

verified_kernel! {
    /// Reclassify overly long CSI replies without consuming any following key.
    #[inline]
    fn escape_frame(bytes: &[u8], kind: EventType, size: usize) -> [replacement: Option<usize>]
    requires [1 <= size <= bytes.len()]
    ensures [
        replacement.is_some() ==> 3 <= replacement.unwrap() <= bytes.len(),
        replacement.is_some() ==> crate::lemmas_pterm::csi_final(bytes@, replacement.unwrap() as int - 1),
    ] {
        if bytes.len() < 3 || !csi_introducer(bytes[1]) { return None; }
        match csi_end(bytes) {
            Ok(Some(end)) if end < size && kind == Invalid || end > 4 && end > size => Some(end),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_preserves_signed_pairs_and_invalid_component_fallbacks() {
        for a in 0..=255 {
            for b in 0..=255 {
                let pair = [a, b];
                let expected = str::from_utf8(&pair)
                    .ok()
                    .and_then(|s| i32::from_str_radix(s, 16).ok())
                    .unwrap_or(0);
                assert_eq!(hex_pair(a, b), expected, "{a:02x} {b:02x}");
            }
        }
        assert_eq!(parse_rgb(b"#ab09f0 ignored"), 0x1ab09f0);
        assert_eq!(sgr_color(0x1ab09f0, 48), SgrColor::Rgb(171, 9, 240));
        assert_eq!(sgr_color(7, 38), SgrColor::Direct(37));
        assert_eq!(sgr_color(15, 38), SgrColor::Direct(97));
        assert_eq!(sgr_color(15, 58), SgrColor::Indexed(15));
        assert_eq!(sgr_color(255, 48), SgrColor::Indexed(255));
        assert_eq!(sgr_color(256, 48), SgrColor::Unset);
        assert_eq!(sgr_color(-1, 38), SgrColor::Unset);
    }

    #[test]
    fn double_click_consumes_the_pair_and_ignores_stale_clicks() {
        let wheel = mouse_buttons(64 + 16 + 4 + 1);
        assert_eq!(wheel.scroll, -1);
        assert!(wheel.wheel && wheel.ctrl && wheel.shift && !wheel.alt);
        let drag = mouse_buttons(32 + 8);
        assert!(drag.drag && drag.left && drag.alt && !drag.wheel);
        let p = (2, 3);
        let state = click_update(None, None, false, true, false, true, p);
        assert_eq!(state, (None, Some(p), false));
        let state = click_update(state.0, state.1, true, true, false, true, p);
        assert_eq!(state, (Some(p), Some(p), false));
        assert_eq!(
            click_update(state.0, state.1, false, false, false, true, p),
            state
        );
        assert_eq!(
            click_update(state.0, state.1, true, true, true, true, p),
            (None, None, true)
        );
        assert_eq!(
            click_update(None, None, true, false, false, true, p),
            (None, None, false)
        );
    }

    #[test]
    fn decoders_leave_the_next_key_and_keep_go_fallbacks() {
        assert_eq!(ordinary_key(b"\x08rest"), (CtrlBackspace, '\0', 1));
        assert_eq!(ordinary_key("érest".as_bytes()), (Rune, 'é', 2));
        assert_eq!(ordinary_key("�rest".as_bytes()), (Esc, '\0', 1));
        assert_eq!(escape_key(b"\x1b\xffa"), (Alt, '\u{fffd}', 2, 0));
        assert_eq!(escape_key("\x1béa".as_bytes()), (Alt, 'é', 3, 0));
        assert_eq!(escape_key(b"\x1b\x1b[Ab"), (AltUp, '\0', 3, 1));
        assert_eq!(escape_key(b"\x1b[24~a"), (F12, '\0', 5, 0));
        assert_eq!(escape_key(b"\x1b[1;15Db"), (CtrlAltLeft, '\0', 7, 0));
        assert_eq!(escape_key(b"\x1b[5;2~b"), (ShiftPageUp, '\0', 6, 0));
        assert_eq!(escape_frame(b"\x1b[888~b", Invalid, 3), Some(6));
        assert_eq!(paste_reply(b"\x1b[?2004;4$yx"), Some((11, (4, 0))));
        assert!(string_reply(b"\x1b]11;rgb"));
        assert!(!string_reply(b"\x1b]11rgb"));
        assert!(csi_introducer(b'O'));
        assert!(!csi_introducer(b']'));
    }

    #[test]
    fn wrap_sign_keeps_one_column_and_exact_fit_does_not_wrap() {
        assert_eq!(continuation_columns(4, 5), 1);
        assert_eq!(continuation_columns(4, 2), 2);
        assert!(fits_cluster(2, 1, 2, 5));
        assert!(!fits_cluster(2, 1, 2, 4));
        assert_eq!(wrap_push(2, 1, 5, 2, 3), (2, 3, 5, None));
        assert_eq!(wrap_push(2, 1, 4, 2, 3), (0, 2, 3, Some(1)));
        assert_eq!(next_fill_row(2, 4), Some(3));
        assert_eq!(next_fill_row(3, 4), None);
    }
}
