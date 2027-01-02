use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use sif_tui::{Attr, Color};

use crate::kernels::{self, AnsiObserver, ColoredSpan, SgrStyle, ansi_strip, ansi_take, sgr_style};

const _: () = {
    assert!(Attr::BOLD.0 == kernels::SGR_BOLD);
    assert!(Attr::BLINK.0 == kernels::SGR_BLINK);
    assert!(Attr::REVERSE.0 == kernels::SGR_REVERSE);
    assert!(Attr::UNDERLINE.0 == kernels::SGR_UNDERLINE);
    assert!(Attr::DIM.0 == kernels::SGR_DIM);
    assert!(Attr::ITALIC.0 == kernels::SGR_ITALIC);
    assert!(Attr::STRIKE_THROUGH.0 == kernels::SGR_STRIKE);
    assert!(Attr::UNDERLINE_STYLE_SHIFT == kernels::SGR_UL_SHIFT);
    assert!(Attr::UNDERLINE_STYLE_MASK.0 == kernels::SGR_UL_MASK);
    assert!(Attr::UNDEFINED.0 == 0 && Color::DEFAULT.0 == -1);
};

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

pub type AnsiOffset = ColoredSpan<AnsiState>;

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

struct OscSearch;

impl crate::kernels::OscTerminator for OscSearch {
    #[inline]
    fn first(&mut self, bytes: &[u8]) -> Option<usize> {
        memchr::memchr2(7, 27, bytes)
    }
}

#[inline]
pub fn next_ansi_escape_sequence(s: &[u8]) -> Option<std::ops::Range<usize>> {
    crate::kernels::ansi_escape(&mut OscSearch, s).map(|(start, end)| start..end)
}

// Unused by sif: `interpret_code` runs in a verified body that calls the kernel directly. Kept for
// its Go test; see the note in `sif_util`.
pub fn parse_ansi_code(code: &[u8]) -> (i64, Option<u8>, &[u8]) {
    crate::kernels::sgr_number(code)
}

pub fn interpret_code(code: &[u8], previous: Option<&AnsiState>) -> AnsiState {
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
                // Match Go's hasControlChar: invalid UTF-8 can be a raw C1
                // sequence, so reject it as well as decoded control characters.
                let safe = |bytes| {
                    std::str::from_utf8(bytes).is_ok_and(|s| !s.chars().any(char::is_control))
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
    let style = sgr_style(
        &code[2..code.len() - 1],
        SgrStyle {
            fg: state.fg.0,
            bg: state.bg.0,
            ul: state.ul.0,
            attr: state.attr.0,
        },
    );
    (state.fg, state.bg, state.ul, state.attr) = (
        Color(style.fg),
        Color(style.bg),
        Color(style.ul),
        Attr(style.attr),
    );
    state
}

pub fn strip_ansi(text: &[u8]) -> Cow<'_, [u8]> {
    ansi_strip(&mut OscSearch, text).map_or(Cow::Borrowed(text), Cow::Owned)
}

pub type AnsiCallback<'a> = dyn FnMut(&[u8], Option<&AnsiState>) -> bool + 'a;

struct ColorObserver<'a, 'b>(Option<&'a mut AnsiCallback<'b>>);

impl AnsiObserver<AnsiState> for ColorObserver<'_, '_> {
    #[inline]
    fn rune_count(&self, bytes: &[u8]) -> usize {
        bytes
            .utf8_chunks()
            .map(|c| c.valid().chars().count() + c.invalid().len())
            .sum()
    }

    #[inline]
    fn fragment(&mut self, bytes: &[u8], state: Option<&AnsiState>) -> bool {
        self.0.as_mut().is_none_or(|proc| proc(bytes, state))
    }

    #[inline]
    fn transition(
        &self,
        code: &[u8],
        state: Option<&AnsiState>,
        newline: bool,
    ) -> Option<(Option<AnsiState>, Option<AnsiState>)> {
        let mut next = interpret_code(code, state);
        if !newline && !state.map_or_else(|| next.colored(), |s| next != *s) {
            return None;
        }
        let marker = if newline && next.lbg.0 >= 0 {
            let mut marker = next.clone();
            marker.attr |= Attr::FULL_BG;
            next.lbg = Color::DEFAULT;
            Some(marker)
        } else {
            None
        };
        Some((marker, next.colored().then_some(next)))
    }
}

pub fn extract_color<'a>(
    text: &'a [u8],
    state: Option<&AnsiState>,
    proc: Option<&mut AnsiCallback<'_>>,
) -> (Cow<'a, [u8]>, Vec<AnsiOffset>, Option<AnsiState>) {
    let mut bytes = Vec::new();
    let mut offsets = Vec::new();
    match ansi_take(
        &mut OscSearch,
        &mut ColorObserver(proc),
        text,
        state.cloned(),
        &mut bytes,
        &mut offsets,
    ) {
        None => (Cow::Borrowed(b""), Vec::new(), None),
        Some((owned, state)) => (
            if owned {
                Cow::Owned(bytes)
            } else {
                Cow::Borrowed(text)
            },
            offsets,
            state,
        ),
    }
}

/// The record builder retains the allocations, not the previous record's content.
pub(crate) fn extract_record_color<'a>(
    text: &'a [u8],
    state: Option<&AnsiState>,
    bytes: &'a mut Vec<u8>,
    offsets: &mut Vec<AnsiOffset>,
) -> (&'a [u8], bool, Option<AnsiState>) {
    let (owned, state) = ansi_take(
        &mut OscSearch,
        &mut ColorObserver(None),
        text,
        state.cloned(),
        bytes,
        offsets,
    )
    .expect("the record observer never cancels");
    (if owned { bytes } else { text }, owned, state)
}

#[cfg(test)]
#[path = "ansi_record_tests.rs"]
mod record_tests;

#[cfg(test)]
mod view_tests {
    use super::*;

    #[test]
    fn ansi_frames_can_join_individually_invalid_utf8_fragments() {
        let raw = b"\xc3\x1b[31m\xa9\n";
        let (plain, spans, state) = extract_color(raw, None, None);
        assert_eq!(plain.as_ref(), "é\n".as_bytes());
        assert_eq!(strip_ansi(raw).as_ref(), plain.as_ref());
        assert_eq!(
            spans.iter().map(|s| s.offset).collect::<Vec<_>>(),
            [[1, 2], [3, 3]]
        );
        assert_eq!(state.unwrap().fg, Color(1));
        assert!(matches!(strip_ansi(b"a\nb\n"), Cow::Borrowed(_)));
    }

    #[test]
    fn ansi_callback_cancel_discards_the_partial_result() {
        let mut visits = 0;
        let (text, spans, state) = extract_color(
            b"a\x1b[32mb\x1b[0mc",
            None,
            Some(&mut |_, _| {
                visits += 1;
                visits < 2
            }),
        );
        assert_eq!(visits, 2);
        assert!(text.is_empty());
        assert!(spans.is_empty());
        assert!(state.is_none());
    }
}
