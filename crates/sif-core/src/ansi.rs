use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use sif_tui::{Attr, Color};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub uri: Vec<u8>,
    pub params: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct AnsiState {
    pub fg: Color,
    pub bg: Color,
    pub ul: Color,
    pub attr: Attr,
    pub lbg: Color,
    pub url: Option<Arc<Url>>,
}

impl Default for AnsiState {
    fn default() -> Self {
        Self {
            fg: Color::DEFAULT,
            bg: Color::DEFAULT,
            ul: Color::DEFAULT,
            attr: Attr::UNDEFINED,
            lbg: Color::DEFAULT,
            url: None,
        }
    }
}

impl AnsiState {
    pub fn colored(&self) -> bool {
        self.fg != Color::DEFAULT
            || self.bg != Color::DEFAULT
            || self.ul != Color::DEFAULT
            || self.attr.0 > 0
            || self.lbg.0 >= 0
            || self.url.is_some()
    }
}

impl PartialEq for AnsiState {
    fn eq(&self, other: &Self) -> bool {
        self.fg == other.fg
            && self.bg == other.bg
            && self.ul == other.ul
            && self.attr == other.attr
            && self.lbg == other.lbg
            && match (&self.url, &other.url) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
impl Eq for AnsiState {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsiOffset {
    pub offset: [i32; 2],
    pub color: AnsiState,
}

impl AnsiState {
    /// Append the ANSI representation, keeping OSC 8 parameters and URI byte-exact.
    pub fn write_ansi(&self, out: &mut Vec<u8>) {
        if !self.colored() {
            return;
        }
        if let Some(url) = &self.url {
            out.extend_from_slice(b"\x1b]8;");
            out.extend_from_slice(&url.params);
            out.push(b';');
            out.extend_from_slice(&url.uri);
            out.extend_from_slice(b"\x1b\\");
        }
        let mut codes = Vec::new();
        let underline = match self.attr.underline_style() {
            Attr::UL_STYLE_DOUBLE => "4:2",
            Attr::UL_STYLE_CURLY => "4:3",
            Attr::UL_STYLE_DOTTED => "4:4",
            Attr::UL_STYLE_DASHED => "4:5",
            _ => "4",
        };
        for (attr, code) in [
            (Attr::BOLD | Attr::BOLD_FORCE, "1"),
            (Attr::DIM, "2"),
            (Attr::ITALIC, "3"),
            (Attr::UNDERLINE, underline),
            (Attr::BLINK, "5"),
            (Attr::REVERSE, "7"),
            (Attr::STRIKE_THROUGH, "9"),
        ] {
            if self.attr.intersects(attr) {
                codes.push(code.to_owned());
            }
        }
        let rgb = |offset, col: i32| {
            format!(
                "{offset};2;{};{};{}",
                (col >> 16) & 255,
                (col >> 8) & 255,
                col & 255
            )
        };
        for (Color(col), offset) in [(self.fg, 30), (self.bg, 40)] {
            codes.push(match col {
                -1 => (offset + 9).to_string(),
                ..8 => (offset + col).to_string(),
                8..16 => (offset + 52 + col).to_string(),
                16..256 => format!("{};5;{col}", offset + 8),
                16777216.. => rgb(offset + 8, col),
                _ => String::new(),
            });
        }
        if self.ul.0 >= 1 << 24 {
            codes.push(rgb(58, self.ul.0));
        } else if self.ul.0 >= 0 {
            codes.push(format!("58;5;{}", self.ul.0));
        }
        out.extend_from_slice(b"\x1b[");
        out.extend_from_slice(codes.join(";").as_bytes());
        out.push(b'm');
        if self.url.is_some() {
            out.extend_from_slice(b"\x1b]8;;\x1b");
        }
    }
}

impl fmt::Display for AnsiState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = Vec::new();
        self.write_ansi(&mut bytes);
        f.write_str(&String::from_utf8_lossy(&bytes))
    }
}

fn first_rune_len(bytes: &[u8]) -> usize {
    bytes[..bytes.len().min(4)]
        .utf8_chunks()
        .next()
        .and_then(|c| c.valid().chars().next())
        .map_or(1, char::len_utf8)
}

fn last_rune_len(bytes: &[u8]) -> usize {
    let i = bytes.len();
    let Some(start) = (i.saturating_sub(4)..i)
        .rev()
        .find(|&i| bytes[i] & 0xc0 != 0x80)
    else {
        return 1;
    };
    std::str::from_utf8(&bytes[start..]).map_or(1, str::len)
}

pub fn next_ansi_escape_sequence(s: &[u8]) -> Option<std::ops::Range<usize>> {
    for (i, &b) in s.iter().enumerate() {
        match b {
            b'\n' | 0x0e | 0x0f => return Some(i..i + 1),
            8 if i > 0 && s[i - 1] != b'\n' => return Some(i - last_rune_len(&s[..i])..i + 1),
            27 if i + 1 < s.len() => {
                let tail = &s[i + 2..];
                if matches!(s[i + 1], b'\\' | b'[' | b'(' | b')') {
                    let n = tail
                        .iter()
                        .take_while(|b| b.is_ascii_digit() || matches!(b, b';' | b':' | b'?'))
                        .count();
                    if tail
                        .get(n)
                        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'@')
                    {
                        return Some(i..i + n + 3);
                    }
                }
                if s[i + 1] == b']' && i + 5 < s.len() {
                    let n = tail.iter().take_while(|b| b.is_ascii_digit()).count();
                    if n > 0
                        && matches!(tail.get(n), Some(b';' | b':'))
                        && tail.get(n + 1).is_some_and(|&b| b >= 32)
                        && let Some(j) = memchr::memchr2(7, 27, &tail[n + 2..])
                    {
                        let end = i + 2 + n + 2 + j;
                        if s[end] == 7 {
                            return Some(i..end + 1);
                        }
                        if s.get(end + 1) == Some(&b'\\') {
                            return Some(i..end + 2);
                        }
                        if &s[i..=end] == b"\x1b]8;;\x1b" {
                            return Some(i..end + 1);
                        }
                    }
                }
                if s[i + 1] != b'\n' {
                    return Some(i..i + 1 + first_rune_len(&s[i + 1..]));
                }
            }
            _ => (),
        }
    }
    None
}

pub fn parse_ansi_code(code: &[u8]) -> (i64, Option<u8>, &[u8]) {
    let end = memchr::memchr2(b';', b':', code).unwrap_or(code.len());
    let mut number = 0i64;
    for &b in &code[..end] {
        if !b.is_ascii_digit() {
            number = -1;
            break;
        }
        number = number.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
    }
    (
        if end == 0 { -1 } else { number },
        code.get(end).copied(),
        code.get(end + 1..).unwrap_or_default(),
    )
}

pub fn interpret_code(mut code: &[u8], previous: Option<&AnsiState>) -> AnsiState {
    let mut state = previous.cloned().unwrap_or_default();
    if code == b"\n" {
        return state;
    }
    if !(code.starts_with(b"\x1b[") && code.ends_with(b"m")) {
        if previous.is_some() && (code.ends_with(b"0K") || code.ends_with(b"[K")) {
            state.lbg = state.bg;
        } else if let Some(link) = code.strip_prefix(b"\x1b]8;").and_then(|code| {
            code.strip_suffix(b"\x1b\\")
                .or_else(|| code.strip_suffix(b"\x07"))
        }) {
            if link == b";" {
                state.url = None;
            } else if let Some(sep) = memchr::memchr(b';', link) {
                let (params, uri) = (&link[..sep], &link[sep + 1..]);
                // Go's rune iteration sees malformed bytes as replacement characters,
                // not controls. Inspect only decoded scalars and retain the original bytes.
                let safe = |bytes: &[u8]| {
                    bytes
                        .utf8_chunks()
                        .all(|chunk| !chunk.valid().chars().any(char::is_control))
                };
                if safe(params) && safe(uri) {
                    state.url = Some(Arc::new(Url {
                        params: params.to_vec(),
                        uri: uri.to_vec(),
                    }));
                }
            }
        }
        return state;
    }
    fn reset(state: &mut AnsiState) {
        state.fg = Color::DEFAULT;
        state.bg = Color::DEFAULT;
        state.ul = Color::DEFAULT;
        state.attr = Attr::UNDEFINED;
    }
    code = &code[2..code.len() - 1];
    let mut mode = 0;
    let mut target = 38;
    let mut count = 0;
    fn color(s: &mut AnsiState, target: i64) -> &mut Color {
        match target {
            38 => &mut s.fg,
            48 => &mut s.bg,
            _ => &mut s.ul,
        }
    }
    while !code.is_empty() {
        let (num, sep, rest) = parse_ansi_code(code);
        code = rest;
        if num == -1 {
            continue;
        }
        count += 1;
        let n = num as i32;
        match mode {
            1 => {
                mode = match num {
                    2 => 10,
                    5 => 2,
                    _ => 0,
                }
            }
            2 => {
                *color(&mut state, target) = Color(n);
                mode = 0;
            }
            10 => {
                *color(&mut state, target) = Color((1 << 24) | n.wrapping_shl(16));
                mode = 11;
            }
            11 => {
                color(&mut state, target).0 |= n.wrapping_shl(8);
                mode = 12;
            }
            12 => {
                color(&mut state, target).0 |= n;
                mode = 0;
            }
            _ => match num {
                38 | 48 | 58 => {
                    target = num;
                    mode = 1;
                }
                39 | 49 | 59 => *color(&mut state, num - 1) = Color::DEFAULT,
                1 => state.attr |= Attr::BOLD,
                2 => state.attr |= Attr::DIM,
                3 => state.attr |= Attr::ITALIC,
                4 if sep == Some(b':') => {
                    let (sub, _, rest) = parse_ansi_code(code);
                    code = rest;
                    state.attr &= !Attr::UNDERLINE_STYLE_MASK;
                    if sub == 0 {
                        state.attr &= !Attr::UNDERLINE;
                    } else {
                        state.attr |= Attr::UNDERLINE
                            | match sub {
                                2 => Attr::UL_STYLE_DOUBLE,
                                3 => Attr::UL_STYLE_CURLY,
                                4 => Attr::UL_STYLE_DOTTED,
                                5 => Attr::UL_STYLE_DASHED,
                                _ => Attr::UNDEFINED,
                            };
                    }
                }
                4 => state.attr |= Attr::UNDERLINE,
                5 => state.attr |= Attr::BLINK,
                7 => state.attr |= Attr::REVERSE,
                9 => state.attr |= Attr::STRIKE_THROUGH,
                22 => state.attr &= !(Attr::BOLD | Attr::DIM),
                23 => state.attr &= !Attr::ITALIC,
                24 => state.attr &= !(Attr::UNDERLINE | Attr::UNDERLINE_STYLE_MASK),
                25 => state.attr &= !Attr::BLINK,
                27 => state.attr &= !Attr::REVERSE,
                29 => state.attr &= !Attr::STRIKE_THROUGH,
                0 => reset(&mut state),
                30..=37 => state.fg = Color(n - 30),
                40..=47 => state.bg = Color(n - 40),
                90..=97 => state.fg = Color(n - 82),
                100..=107 => state.bg = Color(n - 92),
                _ => (),
            },
        }
    }
    if count == 0 {
        reset(&mut state);
    }
    if mode > 0 {
        *color(&mut state, target) = Color::DEFAULT;
    }
    state
}

fn rune_count(s: &[u8]) -> i32 {
    s.utf8_chunks()
        .map(|c| c.valid().chars().count() + c.invalid().len())
        .sum::<usize>() as i32
}

pub fn strip_ansi(text: &[u8]) -> Cow<'_, [u8]> {
    let mut rest = text;
    let mut output = Vec::new();
    while let Some(seq) = next_ansi_escape_sequence(rest) {
        if rest[seq.clone()] != *b"\n" {
            output.reserve(text.len().saturating_sub(output.len()));
            output.extend_from_slice(&text[..text.len() - rest.len() + seq.start]);
            rest = &rest[seq.end..];
            while let Some(seq) = next_ansi_escape_sequence(rest) {
                output.extend_from_slice(&rest[..seq.start]);
                if rest[seq.clone()] == *b"\n" {
                    output.push(b'\n');
                }
                rest = &rest[seq.end..];
            }
            output.extend_from_slice(rest);
            return Cow::Owned(output);
        }
        rest = &rest[seq.end..];
    }
    Cow::Borrowed(text)
}

pub type AnsiCallback<'a> = dyn FnMut(&[u8], Option<&AnsiState>) -> bool + 'a;

pub fn extract_color<'a>(
    text: &'a [u8],
    state: Option<&AnsiState>,
    mut proc: Option<&mut AnsiCallback<'_>>,
) -> (Cow<'a, [u8]>, Vec<AnsiOffset>, Option<AnsiState>) {
    let mut offsets = Vec::new();
    let mut state = state.cloned();
    if let Some(s) = &state {
        offsets.push(AnsiOffset {
            offset: [0, 0],
            color: s.clone(),
        });
    }
    let mut output = None;
    let mut rest = text;
    let mut count = 0;
    while let Some(seq) = next_ansi_escape_sequence(rest) {
        let before = &rest[..seq.start];
        if proc.as_mut().is_some_and(|p| !p(before, state.as_ref())) {
            return (Cow::Borrowed(b""), Vec::new(), None);
        }
        let buf = output.get_or_insert_with(|| Vec::with_capacity(text.len()));
        buf.extend_from_slice(before);
        count += rune_count(before);
        let newline = rest[seq.clone()] == *b"\n";
        let mut next = interpret_code(&rest[seq.clone()], state.as_ref());
        rest = &rest[seq.end..];
        if newline
            || state
                .as_ref()
                .map_or_else(|| next.colored(), |s| next != *s)
        {
            if state.is_some() {
                offsets.last_mut().unwrap().offset[1] = count;
            }
            if newline {
                buf.push(b'\n');
                count += 1;
                if next.lbg.0 >= 0 {
                    let mut marker = next.clone();
                    marker.attr |= Attr::FULL_BG;
                    offsets.push(AnsiOffset {
                        offset: [count, count],
                        color: marker,
                    });
                    next.lbg = Color::DEFAULT;
                }
            }
            state = next.colored().then(|| {
                offsets.push(AnsiOffset {
                    offset: [count, count],
                    color: next.clone(),
                });
                next
            });
        }
    }
    if let Some(p) = proc {
        p(rest, state.as_ref());
    }
    if state.is_some() {
        offsets.last_mut().unwrap().offset[1] = count + rune_count(rest);
    }
    (
        output.map_or(Cow::Borrowed(text), |mut buf| {
            buf.extend_from_slice(rest);
            Cow::Owned(buf)
        }),
        offsets,
        state,
    )
}
