#[cfg(test)]
#[path = "tests/preview_scroll.rs"]
mod scroll_tests;
#[cfg(test)]
#[path = "tests/preview_render.rs"]
mod tests;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use crate::kernels::{
    PreviewComponents, PreviewHeights, PreviewWidths, preview_bar, preview_expression,
    preview_expression_result, preview_header, preview_offset, preview_page, preview_wrap_rows,
};
use regex::bytes::Regex;
use sif_tui::{
    Attr, Color, ColorPair, FillReturn, LightRenderer, LightWindow, Renderer, TermSize, Window,
};
use sif_util::width::graphemes;

use crate::ansi::{AnsiState, extract_color, next_ansi_escape_sequence, strip_ansi};
use crate::options::PreviewOpts;

use super::Config;
use super::placeholder::{
    PlaceholderItem, PlusList, ReplacePlaceholderParams, replace_placeholder,
};
use super::preview::{PreviewPane, PreviewResult, Previewed};
use super::render::{TextMetrics, decode_runes};

#[derive(Clone, Copy)]
pub(super) struct ScrollPlaceholders<'a> {
    pub config: &'a Config,
    pub last_action: &'a crate::actions::Action,
    pub prompt: &'a str,
}

static PASS_BEGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1bPtmux;\x1b\x1b|\x1b(_G|P[0-9;]*q)|\x1b\]1337;").unwrap());
static PASS_END_TMUX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u:[^\x1b])\x1b\\").unwrap());
static SIXEL_BEGIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\x1bP[0-9;]*q").unwrap());
static SIXEL_WIDTH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\x1bP[0-9;]*q"[0-9]+;[0-9]+;([0-9]+)"#).unwrap());
static CURSOR_BACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[([0-9]*)D$").unwrap());
static OFFSET_COMPONENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([+-][0-9]+)|(-?/[1-9][0-9]*)").unwrap());
static OFFSET_TRIM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:[^0-9/+-])").unwrap());

#[derive(Clone, Copy)]
pub(super) struct PreviewContext {
    pub metrics: TextMetrics,
    pub term_size: TermSize,
    pub unicode: bool,
    pub colored: bool,
    pub tmux: bool,
    pub scrollbar: bool,
    pub info_color: ColorPair,
}

#[derive(Clone, Copy)]
pub(super) struct PreviewMeasure<'a> {
    pub context: PreviewContext,
    pub opts: &'a PreviewOpts,
    pub geometry: Option<(i32, i32)>,
    pub wrap_sign: &'a str,
    pub wrap_sign_width: i32,
    pub color: ColorPair,
}

pub(super) fn make_image_border(width: i32, top: bool, unicode: bool) -> String {
    let (left, right, horizontal, vertical) = if unicode {
        ('┌', '┐', '╌', '╎')
    } else {
        ('+', '+', '-', '|')
    };
    let inner = width.saturating_sub(2).max(0) as usize;
    if top {
        format!("{left}{}{right}", horizontal.to_string().repeat(inner))
    } else {
        format!("{vertical}{}{vertical}", " ".repeat(inner))
    }
}

pub(super) fn find_pass_through(line: &[u8]) -> Option<Range<usize>> {
    let begin = PASS_BEGIN.find(line)?;
    let after = &line[begin.end()..];
    let end = if line[begin.start()..].starts_with(b"\x1bPtmux") {
        PASS_END_TMUX.find(after)?.end()
    } else if line[begin.start()..].starts_with(b"\x1b]1337;") {
        after.iter().enumerate().find_map(|(i, &b)| match b {
            b'\x07' => Some(i + 1),
            b'\x1b' if after.get(i + 1) == Some(&b'\\') => Some(i + 2),
            _ => None,
        })?
    } else {
        let end = after.windows(2).position(|pair| pair == b"\x1b\\")? + 2;
        end + usize::from(after.get(end) == Some(&b'\r'))
    };
    Some(begin.start()..begin.end() + end)
}

pub(super) fn wrap_pass_through(pass_through: &[u8], tmux: bool) -> Cow<'_, [u8]> {
    if !tmux || !pass_through.starts_with(b"\x1b_G") {
        return Cow::Borrowed(pass_through);
    }
    let body = pass_through.strip_suffix(b"\r").unwrap_or(pass_through);
    let mut output = b"\x1bPtmux;".to_vec();
    for &byte in body {
        output.push(byte);
        if byte == 0x1b {
            output.push(byte);
        }
    }
    output.extend_from_slice(b"\x1b\\");
    output.extend_from_slice(&pass_through[body.len()..]);
    Cow::Owned(output)
}

pub(super) fn is_safe_pass_through(pass_through: &[u8]) -> bool {
    let sequence = pass_through.strip_suffix(b"\r").unwrap_or(pass_through);
    let mut decoded = Vec::new();
    let sequence = if let Some(inner) = sequence.strip_prefix(b"\x1bPtmux;") {
        let mut bytes = inner
            .strip_suffix(b"\x1b\\")
            .unwrap_or(inner)
            .iter()
            .copied();
        decoded.reserve(bytes.len());
        while let Some(b) = bytes.next() {
            if b == 0x1b && bytes.next() != Some(0x1b) {
                return false;
            }
            decoded.push(b);
        }
        &decoded
    } else {
        sequence
    };
    let body = if let Some(inner) = sequence.strip_prefix(b"\x1b_G") {
        inner.strip_suffix(b"\x1b\\")
    } else if SIXEL_BEGIN.is_match(sequence) {
        sequence[2..].strip_suffix(b"\x1b\\")
    } else if let Some(inner) = sequence.strip_prefix(b"\x1b]1337;") {
        inner
            .strip_suffix(b"\x07")
            .or_else(|| inner.strip_suffix(b"\x1b\\"))
    } else {
        None
    };
    body.is_some_and(|body| body.iter().all(|b| (0x20..=0x7e).contains(b)))
}

pub(super) fn is_image_pass_through(pass_through: &[u8]) -> bool {
    let sequence = pass_through
        .strip_prefix(b"\x1bPtmux;")
        .map_or(pass_through, |inner| {
            if inner.starts_with(b"\x1b\x1b") {
                &inner[1..]
            } else {
                inner
            }
        });
    if let Some(keys) = sequence.strip_prefix(b"\x1b_G") {
        keys.split(|&b| matches!(b, b';' | 0x1b))
            .next()
            .unwrap_or_default()
            .split(|&b| b == b',')
            .any(|key| matches!(key, b"a=T" | b"a=p"))
    } else if let Some(args) = sequence.strip_prefix(b"\x1b]1337;") {
        args.starts_with(b"File=") || args.starts_with(b"MultipartFile=")
    } else {
        SIXEL_BEGIN.is_match(sequence)
    }
}

pub(super) fn has_visible_content(mut line: &[u8]) -> bool {
    let nonblank = |text: &[u8]| {
        text.utf8_chunks().any(|chunk| {
            !chunk.invalid().is_empty() || chunk.valid().chars().any(|c| !c.is_whitespace())
        })
    };
    if !line.iter().any(|&b| matches!(b, 0x1b | 0x0e | 0x0f | 0x08)) {
        return nonblank(line);
    }
    if find_pass_through(line).is_some() {
        return true;
    }
    while let Some(range) = next_ansi_escape_sequence(line) {
        if nonblank(&line[..range.start]) {
            return true;
        }
        line = &line[range.end..];
    }
    nonblank(line)
}

pub(super) fn contains_image(lines: &[Arc<[u8]>]) -> bool {
    for line in lines {
        let mut line = line.as_ref();
        while let Some(range) = find_pass_through(line) {
            let end = range.end;
            if is_image_pass_through(&line[range]) {
                return true;
            }
            line = &line[end..];
        }
    }
    false
}

pub(super) fn image_columns(pass_through: &[u8], term_size: TermSize) -> i32 {
    let seq = pass_through
        .strip_prefix(b"\x1bPtmux;\x1b")
        .unwrap_or(pass_through);
    let cols = if let Some(keys) = seq.strip_prefix(b"\x1b_G") {
        keys.split(|&b| matches!(b, b';' | 0x1b))
            .next()
            .unwrap_or_default()
            .split(|&b| b == b',')
            .filter_map(|key| key.strip_prefix(b"c="))
            .next_back()
    } else if let Some(args) = seq.strip_prefix(b"\x1b]1337;") {
        let args = args
            .split(|&b| matches!(b, b':' | 0x07 | 0x1b))
            .next()
            .unwrap_or_default();
        args.strip_prefix(b"File=")
            .or_else(|| args.strip_prefix(b"MultipartFile="))
            .unwrap_or(args)
            .split(|&b| b == b';')
            .filter_map(|arg| arg.strip_prefix(b"width="))
            .next_back()
    } else {
        if term_size.px_width > 0
            && let Some(caps) = SIXEL_WIDTH.captures(seq)
        {
            let px = i128::from(parse_int(&caps[1]));
            let numerator = px * i128::from(term_size.columns) + i128::from(term_size.px_width - 1);
            return (numerator / i128::from(term_size.px_width)).clamp(1, i128::from(i32::MAX))
                as i32;
        }
        None
    };
    cols.map_or(1, |cols| {
        parse_int(cols).clamp(1, i64::from(i32::MAX)) as i32
    })
}

pub(super) fn image_rows(sequence: &[u8], height: i32, term_size: TermSize) -> (i32, bool) {
    let sequence = sequence.strip_prefix(b"\x1bPtmux;\x1b").unwrap_or(sequence);
    if SIXEL_BEGIN.is_match(sequence) {
        if term_size.px_height > 0 {
            let rows = sequence.iter().filter(|&&b| b == b'-').count() as f64;
            return (
                (rows * 6.0 * f64::from(term_size.lines) / f64::from(term_size.px_height)).ceil()
                    as i32,
                true,
            );
        }
        return (height, true);
    }
    if sequence.starts_with(b"\x1b]1337;") {
        (height, true)
    } else {
        (0, false)
    }
}

pub(super) fn extract_pass_throughs(line: &[u8]) -> (Vec<&[u8]>, Cow<'_, [u8]>, Option<usize>) {
    let Some(first) = find_pass_through(line) else {
        return (Vec::new(), Cow::Borrowed(line), None);
    };
    let offset = first.start;
    let mut sequences = vec![&line[first.clone()]];
    let mut text = line[..offset].to_vec();
    let mut rest = &line[first.end..];
    while let Some(range) = find_pass_through(rest) {
        text.extend_from_slice(&rest[..range.start]);
        let end = range.end;
        sequences.push(&rest[range]);
        rest = &rest[end..];
    }
    text.extend_from_slice(rest);
    (sequences, Cow::Owned(text), Some(offset))
}

pub(super) struct PreviewLine<'a> {
    pub text: Cow<'a, [u8]>,
    pub sequences: Vec<&'a [u8]>,
    pub indent: i32,
    pub image_rows: i32,
    pub image: bool,
}

impl PreviewLine<'_> {
    pub fn has_text(&self) -> bool {
        self.sequences.is_empty()
            || !self.text.is_empty() && (self.image_rows == 0 || has_visible_content(&self.text))
    }
}

pub(super) fn parse_preview_line(
    line: &[u8],
    max_width: i32,
    height: i32,
    term_size: TermSize,
) -> PreviewLine<'_> {
    let (mut sequences, text, first) = extract_pass_throughs(line);
    let mut start = 0;
    let mut indent = 0;
    if let Some(first) = first.filter(|&n| n > 0)
        && is_image_pass_through(sequences[0])
        && is_safe_pass_through(sequences[0])
    {
        let prefix = strip_ansi(&text[..first]);
        if !prefix.is_empty() && prefix.iter().all(|&b| b == b' ') {
            if (prefix.len() as i32) < max_width {
                indent = (prefix.len() as i32)
                    .min(max_width - image_columns(sequences[0], term_size))
                    .max(0);
            }
            start = first;
        }
    }
    sequences.retain(|seq| is_safe_pass_through(seq));
    let end = text[start..]
        .iter()
        .rposition(|&b| !matches!(b, b'\r' | b'\n'))
        .map_or(start, |i| start + i + 1);
    start += text[start..end].iter().take_while(|&&b| b == b'\r').count();
    let text = match text {
        Cow::Borrowed(text) => Cow::Borrowed(&text[start..end]),
        Cow::Owned(mut text) => {
            text.truncate(end);
            text.drain(..start);
            Cow::Owned(text)
        }
    };
    let mut p = PreviewLine {
        text,
        sequences,
        indent,
        image_rows: 0,
        image: false,
    };
    for seq in &p.sequences {
        let (rows, image) = image_rows(seq, height, term_size);
        p.image_rows = p.image_rows.max(rows);
        p.image |= image;
    }
    p
}

fn parse_int(bytes: &[u8]) -> i64 {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// IND moves a row down while retaining the column; split those rows while
/// recreating their indentation. A preceding CUB subtracts from the column.
pub(super) fn split_on_ind(line: &[u8], metrics: TextMetrics) -> Option<Vec<Vec<u8>>> {
    let mut breaks = line
        .windows(2)
        .enumerate()
        .filter_map(|(i, pair)| (pair == b"\x1bD").then_some(i))
        .peekable();
    breaks.peek()?;
    let mut lines = Vec::new();
    let mut col = 0;
    let mut start = 0;
    for end in breaks {
        let chunk = &line[start..end];
        let mut row = vec![b' '; col as usize];
        row.extend_from_slice(chunk);
        row.push(b'\n');
        lines.push(row);
        col += metrics.display_width_without_escapes(chunk, col);
        if let Some(m) = CURSOR_BACK.captures(chunk) {
            let back = if m[1].is_empty() { 1 } else { parse_int(&m[1]) };
            col = (i64::from(col) - back).max(0) as i32;
        }
        start = end + 2;
    }
    let mut last = vec![b' '; col as usize];
    last.extend_from_slice(&line[start..]);
    lines.push(last);
    Some(lines)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PreviewScroll {
    pub header_lines: i32,
    pub header_rows: i32,
    pub body_lines: i32,
    pub body_rows: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PreviewScrollKey {
    pub version: i64,
    pub num_lines: usize,
    pub width: i32,
    pub height: i32,
    pub term_size: TermSize,
    pub header_lines: i32,
    pub wrap: bool,
    pub wrap_word: bool,
}

impl PreviewScroll {
    pub fn constrain(self, offset: i32) -> i32 {
        preview_offset(offset, self.header_lines, self.body_lines)
    }

    pub fn scrollable(self, offset: i32) -> bool {
        self.body_lines > 0 && (self.bottom > self.header_lines || offset > self.header_lines)
    }

    pub fn scrollbar(self, offset: i32) -> (i32, i32) {
        preview_bar(
            self.body_rows,
            self.body_lines,
            self.header_lines,
            self.bottom,
            offset,
        )
    }
}

struct MeasuredPreviewLines<'a> {
    measure: PreviewMeasure<'a>,
    lines: &'a [Arc<[u8]>],
}

impl PreviewHeights for MeasuredPreviewLines<'_> {
    #[inline]
    fn line_height(&mut self, index: usize) -> i32 {
        self.measure.preview_line_height(&self.lines[index]).0
    }
}

struct PreviewClusters<I>(I);

impl<'a, I: Iterator<Item = (&'a [u8], i32)>> PreviewWidths for PreviewClusters<I> {
    #[inline]
    fn next_width(&mut self) -> Option<i32> {
        self.0
            .next()
            .map(|(cluster, width)| if cluster == b"\r" { 1 } else { width })
    }
}

impl PreviewMeasure<'_> {
    pub fn preview_header_size(self, lines: &[Arc<[u8]>]) -> (i32, i32) {
        let Some((_, height)) = self.geometry else {
            return (0, 0);
        };
        let n = self.opts.header_lines;
        if n == 0 || n as usize >= lines.len() {
            return (0, 0);
        }
        let Some(rows) = preview_header(
            &mut MeasuredPreviewLines {
                measure: self,
                lines,
            },
            n,
            height,
        ) else {
            return (0, 0);
        };
        if contains_image(&lines[..n as usize]) {
            (0, 0)
        } else {
            (n, rows)
        }
    }

    pub fn measure_preview_scroll(self, lines: &[Arc<[u8]>], content_end: usize) -> PreviewScroll {
        let (header_lines, header_rows) = self.preview_header_size(lines);
        // A final image may be followed by blank rows and cursor controls.
        let len = if content_end > header_lines as usize
            && content_end < lines.len()
            && lines[content_end - 1].contains(&0x1b)
            && self.preview_line_height(&lines[content_end - 1]).1
        {
            content_end as i32
        } else {
            lines.len() as i32
        };
        let mut scroll = PreviewScroll {
            header_lines,
            header_rows,
            body_lines: len - header_lines,
            body_rows: self.geometry.map_or(0, |(_, h)| h) - header_rows,
            bottom: header_lines,
        };
        if scroll.body_rows > 0 && scroll.body_lines > 0 {
            scroll.bottom =
                len - self.preview_page_lines(lines, scroll, len - 1, -1, scroll.body_rows, false);
        }
        scroll
    }

    pub fn preview_page_lines(
        self,
        lines: &[Arc<[u8]>],
        scroll: PreviewScroll,
        start: i32,
        direction: i32,
        rows: i32,
        cycle: bool,
    ) -> i32 {
        preview_page(
            &mut MeasuredPreviewLines {
                measure: self,
                lines,
            },
            scroll.header_lines,
            scroll.body_lines,
            start,
            direction,
            rows,
            cycle,
        )
    }

    pub fn preview_line_height(self, line: &[u8]) -> (i32, bool) {
        if !self.opts.wrap && !line.contains(&0x1b) {
            return (1, false);
        }
        let (max_width, height) = self.geometry.unwrap_or_default();
        let p = parse_preview_line(line, max_width, height, self.context.term_size);
        if !p.has_text() {
            return (p.image_rows, p.image_rows > 0);
        }
        if !self.opts.wrap || max_width <= 0 {
            return (p.image_rows + 1, false);
        }
        let mut total = p.image_rows;
        let mut prefix_width = p.indent;
        let metrics = self.context.metrics;
        for sub in self.preview_text_lines(&p, max_width) {
            let text = strip_ansi(sub);
            let text = if text.contains(&b'\t') {
                Cow::Owned(metrics.process_tabs_str(&text, prefix_width).0)
            } else {
                text
            };
            // Count with the same ambiguous character width as word wrapping
            // and tab expansion. A clipped wide glyph can leave a column unused.
            total = preview_wrap_rows(
                &mut PreviewClusters(graphemes(&text, metrics.ambiguous)),
                total,
                prefix_width,
                max_width,
                self.wrap_sign_width,
            );
            prefix_width = self.wrap_sign_width;
        }
        (total, false)
    }

    pub fn preview_text_lines<'a>(
        self,
        line: &'a PreviewLine<'_>,
        max_width: i32,
    ) -> Vec<&'a [u8]> {
        if self.opts.wrap_word {
            self.word_wrap_ansi_line(&line.text, max_width, line.indent)
        } else {
            vec![&line.text]
        }
    }

    pub fn word_wrap_ansi_line(self, line: &[u8], max_width: i32, indent: i32) -> Vec<&[u8]> {
        if max_width <= 0 {
            return vec![line];
        }
        let tabstop = self.context.metrics.tabstop;
        let mut result = Vec::new();
        let mut line_start = 0;
        let mut width = indent;
        let mut last_space = None;
        let mut max = max_width;
        let mut pos = 0;
        while pos < line.len() {
            let escape = next_ansi_escape_sequence(&line[pos..]);
            let printable_end = escape.as_ref().map_or(line.len(), |seq| pos + seq.start);
            let mut offset = pos;
            for (cluster, mut w) in
                graphemes(&line[pos..printable_end], self.context.metrics.ambiguous)
            {
                let start = offset;
                offset += cluster.len();
                if cluster == b"\t" {
                    w = tabstop - width % tabstop;
                }
                width += w;
                if matches!(cluster, b" " | b"\t") {
                    last_space = Some((start, offset, width));
                }
                if width > max
                    && let Some((start, end, used)) = last_space.take()
                {
                    result.push(&line[line_start..start]);
                    line_start = end;
                    width -= used;
                    max = max_width - self.wrap_sign_width;
                }
            }
            pos = escape.map_or(line.len(), |seq| pos + seq.end);
        }
        result.push(&line[line_start..]);
        result
    }

    pub fn evaluate_scroll_offset(
        self,
        placeholders: ScrollPlaceholders<'_>,
        result: &PreviewResult,
    ) -> (i32, bool) {
        if self.opts.scroll.is_empty() {
            return (0, false);
        }
        let Some((_, height)) = self.geometry else {
            return (0, true);
        };
        let config = placeholders.config;
        let items = PlusList {
            current: result.item.clone().map(PlaceholderItem::Item),
            ..PlusList::default()
        };
        let expanded = replace_placeholder(ReplacePlaceholderParams {
            template: &self.opts.scroll,
            strip_ansi: config.ansi,
            delimiter: &config.delimiter,
            print_sep: &config.print_sep,
            force_plus: false,
            query: "",
            all_items: &items,
            last_action: placeholders.last_action,
            prompt: placeholders.prompt,
            executor: &config.executor,
        });
        // A failed placeholder expansion cannot provide a numeric offset.
        let Ok(expanded) = expanded else {
            return (0, false);
        };
        crate::functions::remove_files(&expanded.temp_files);
        let expression = OFFSET_TRIM.replace_all(expanded.command.as_encoded_bytes(), &b""[..]);
        struct Components<I>(I);
        impl<I: Iterator<Item = (bool, i64)>> PreviewComponents for Components<I> {
            #[inline]
            fn next_component(&mut self) -> Option<(bool, i64)> {
                self.0.next()
            }
        }
        let parts = OFFSET_COMPONENT.find_iter(&expression).map(|component| {
            let bytes = component.as_bytes();
            if let Some(denom) = bytes
                .strip_prefix(b"-/")
                .or_else(|| bytes.strip_prefix(b"/"))
            {
                (true, parse_int(denom))
            } else {
                (false, parse_int(bytes))
            }
        });
        let (base, denominator) = preview_expression(&mut Components(parts));
        let denominator = denominator.unwrap_or(0);
        let (body_rows, pending_header) = if denominator == 0 {
            (0, false)
        } else {
            let (_, header_rows) = self.preview_header_size(&result.lines);
            (
                height - header_rows,
                result.lines.len() <= self.opts.header_lines as usize,
            )
        };
        let offset = preview_expression_result(base, body_rows, denominator);
        (
            offset,
            !result.spinner.is_empty() && (pending_header || result.lines.len() <= offset as usize),
        )
    }
}

/// Only operations used in text drawing. The adapter borrows disjoint window
/// and renderer fields; preview tests can record fills and raw pass-throughs.
pub(super) trait PreviewSurface {
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    fn x(&self) -> i32;
    fn y(&self) -> i32;
    fn move_to(&mut self, y: i32, x: i32);
    fn move_and_clear(&mut self, y: i32, x: i32);
    fn fill(&mut self, text: &[u8]) -> FillReturn;
    fn cfill(&mut self, color: ColorPair, text: &[u8]) -> FillReturn;
    fn pass_through(&mut self, bytes: &[u8]);
    fn redraw_spinner(&mut self);
    fn link_begin(&mut self, uri: &[u8], params: &[u8]);
    fn link_end(&mut self);
}

#[derive(Clone, Copy)]
struct PreviewSpinner<'a> {
    text: &'a str,
    color: ColorPair,
    info: bool,
    scrollable: bool,
    offset: i32,
    num_lines: usize,
}

impl PreviewSpinner<'_> {
    fn draw(self, window: &mut LightWindow, renderer: &mut LightRenderer, context: PreviewContext) {
        if self.text.is_empty() && !self.scrollable {
            return;
        }
        let mut width = window.width();
        if !self.scrollable || !self.info {
            if width > 0 {
                window.move_to(renderer, 0, width - 1);
                window.cprint(renderer, self.color, self.text.as_bytes());
            }
        } else {
            let offset = format!("{}/{}", self.offset + 1, self.num_lines);
            let spin = !self.text.is_empty();
            if spin {
                width -= 2;
            }
            let offset = &offset.as_bytes()[..offset.len().min(width.max(0) as usize)];
            window.move_to(renderer, 0, width - offset.len() as i32);
            if width > 0 {
                if spin {
                    window.cprint(renderer, self.color, format!("{} ", self.text).as_bytes());
                }
                window.cprint(
                    renderer,
                    context.info_color.with_attr(Attr::REVERSE),
                    offset,
                );
            }
        }
    }
}

struct Surface<'a> {
    renderer: &'a mut LightRenderer,
    window: &'a mut LightWindow,
    spinner: PreviewSpinner<'a>,
    context: PreviewContext,
}

impl PreviewSurface for Surface<'_> {
    fn width(&self) -> i32 {
        self.window.width()
    }
    fn height(&self) -> i32 {
        self.window.height()
    }
    fn x(&self) -> i32 {
        self.window.x()
    }
    fn y(&self) -> i32 {
        self.window.y()
    }
    fn move_to(&mut self, y: i32, x: i32) {
        self.window.move_to(self.renderer, y, x);
    }
    fn move_and_clear(&mut self, y: i32, x: i32) {
        self.window.move_and_clear(self.renderer, y, x);
    }
    fn fill(&mut self, text: &[u8]) -> FillReturn {
        self.window.fill(self.renderer, text)
    }
    fn cfill(&mut self, color: ColorPair, text: &[u8]) -> FillReturn {
        self.window.cfill(
            self.renderer,
            color.fg(),
            color.bg(),
            color.ul(),
            color.attr(),
            text,
        )
    }
    fn pass_through(&mut self, bytes: &[u8]) {
        self.renderer.pass_through(bytes);
    }
    fn redraw_spinner(&mut self) {
        self.spinner.draw(self.window, self.renderer, self.context);
    }
    fn link_begin(&mut self, uri: &[u8], params: &[u8]) {
        self.window.link_begin(self.renderer, uri, params);
    }
    fn link_end(&mut self) {
        self.window.link_end(self.renderer);
    }
}

pub(super) fn render_preview_text(
    surface: &mut impl PreviewSurface,
    measure: PreviewMeasure<'_>,
    rendered: &mut Previewed,
    height: i32,
    lines: &[Arc<[u8]>],
    line_no: i32,
    unchanged: bool,
) {
    let max_width = surface.width();
    let metrics = measure.context.metrics;
    let wrap = measure.opts.wrap;
    let colored = measure.context.colored;
    let print_wrap_sign = |surface: &mut _| print_preview_wrap_sign(surface, measure);
    let mut ansi: Option<AnsiState> = None;
    let mut spinner_redraw = surface.y() == 0;
    let mut wiped = false;
    let mut image = false;
    let mut wireframe = false;
    let mut line_no = line_no;
    'lines: for line in lines {
        let mut lbg = Color::DEFAULT;
        if let Some(ansi) = &mut ansi {
            ansi.lbg = Color::DEFAULT;
        }
        if line_no >= height || surface.y() == height - 1 && surface.x() > 0 {
            rendered.filled = true;
            break;
        }
        if line_no < 0 {
            line_no += 1;
            continue;
        }
        let p = parse_preview_line(line, max_width, height, measure.context.term_size);
        let (x, y) = (surface.x(), surface.y());
        if spinner_redraw && line_no > 0 {
            spinner_redraw = false;
            surface.redraw_spinner();
            surface.move_to(y, x);
        }
        if !p.sequences.is_empty() {
            rendered.wipe |= p.image;
            // Draw a wireframe if the entire image does not fit on this page.
            if y + p.image_rows > height {
                for row in y..height {
                    surface.move_and_clear(row, 0);
                    let border = make_image_border(max_width, row == y, measure.context.unicode);
                    surface.cfill(
                        ColorPair::new(measure.color.fg(), measure.color.bg(), Attr::REGULAR),
                        border.as_bytes(),
                    );
                }
                wireframe = true;
                rendered.filled = true;
                break;
            }
            if (rendered.wireframe || p.image && !rendered.image) && !wiped {
                wiped = true;
                for row in y + 1..height {
                    surface.move_and_clear(row, 0);
                }
            }
            image |= p.image;
            surface.move_and_clear(y, x);
            for (idx, seq) in p.sequences.iter().enumerate() {
                if idx > 0 || p.indent > 0 {
                    surface.move_to(y, x + p.indent);
                }
                surface.pass_through(&wrap_pass_through(seq, measure.context.tmux));
            }
            if p.image_rows > 0 {
                if y + p.image_rows == height {
                    surface.move_to(height - 1, max_width - 1);
                    rendered.filled = true;
                    break;
                }
                surface.move_and_clear(y + p.image_rows, 0);
            }
            if !p.has_text() {
                // A standalone Kitty command leaves the cursor on the same row.
                if p.image_rows == 0 && p.indent > 0 {
                    surface.move_to(y, 0);
                }
                if !p.text.is_empty() {
                    ansi = extract_color(&p.text, ansi.as_ref(), None).2;
                }
                continue;
            }
            if p.image_rows > 0 && p.indent > 0 {
                surface.move_to(y + p.image_rows, x + p.indent);
            }
        }

        let mut fill = FillReturn::Continue;
        for (i, sub) in measure
            .preview_text_lines(&p, max_width)
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                if fill == FillReturn::Continue && surface.fill(b"\n") == FillReturn::Suspend {
                    rendered.filled = true;
                    break 'lines;
                }
                print_wrap_sign(surface);
                fill = FillReturn::Continue;
            }
            let mut prefix_width = surface.x();
            let mut link = false;
            ansi = extract_color(
                sub,
                ansi.as_ref(),
                Some(&mut |text, ansi| {
                    if !text.is_empty() && fill == FillReturn::NextLine {
                        print_wrap_sign(surface);
                        fill = FillReturn::Continue;
                    }
                    // Track the width from the beginning of the logical line, even
                    // if a color boundary coincides with a wrap boundary.
                    let (bytes, width, trimmed) = if wrap {
                        let (bytes, width) = metrics.process_tabs_str(text, prefix_width);
                        (bytes, width, false)
                    } else {
                        let runes = decode_runes(text);
                        let (runes, trimmed) =
                            metrics.trim_right_from(&runes, prefix_width, max_width - prefix_width);
                        let (bytes, width) = metrics.process_tabs(runes, prefix_width);
                        (bytes, width, trimmed)
                    };
                    if let Some(url) = ansi.and_then(|ansi| ansi.url.as_deref()) {
                        if !link {
                            surface.link_begin(&url.uri, &url.params);
                            link = true;
                        }
                    } else if link {
                        surface.link_end();
                        link = false;
                    }
                    lbg = ansi.map_or(Color::DEFAULT, |ansi| ansi.lbg);
                    if width > prefix_width {
                        prefix_width = width;
                        let ansi = ansi.filter(|ansi| ansi.colored());
                        let pair = if let Some(ansi) = ansi.filter(|_| colored) {
                            ColorPair::new(ansi.fg, ansi.bg, ansi.attr).with_ul(ansi.ul)
                        } else {
                            ColorPair::new(
                                measure.color.fg(),
                                measure.color.bg(),
                                ansi.map_or(Attr::REGULAR, |ansi| ansi.attr),
                            )
                        };
                        fill = surface.cfill(pair, &bytes);
                    }
                    !trimmed
                        && (fill == FillReturn::Continue || wrap && fill == FillReturn::NextLine)
                }),
            )
            .2;
            if link {
                surface.link_end();
            }
            if fill == FillReturn::Suspend {
                rendered.filled = true;
                break 'lines;
            }
        }
        if fill == FillReturn::NextLine {
            continue;
        }
        if unchanged && line_no == 0 {
            break;
        }
        fill = if colored && lbg.0 >= 0 {
            let mut tail = vec![b' '; (max_width - surface.x()).max(0) as usize];
            tail.push(b'\n');
            surface.cfill(ColorPair::new(Color::DEFAULT, lbg, Attr::REGULAR), &tail)
        } else {
            surface.fill(b"\n")
        };
        if fill == FillReturn::Suspend {
            rendered.filled = true;
            break;
        }
        line_no += 1;
    }
    rendered.image = image;
    rendered.wireframe = wireframe;
}

fn print_preview_wrap_sign(surface: &mut impl PreviewSurface, measure: PreviewMeasure<'_>) {
    let pair = ColorPair::new(measure.color.fg(), measure.color.bg(), Attr::DIM);
    if surface.cfill(pair, measure.wrap_sign.as_bytes()) == FillReturn::NextLine {
        surface.move_to(surface.y() - 1, surface.width());
    }
}

impl PreviewPane {
    pub fn measure(&self, context: PreviewContext) -> PreviewMeasure<'_> {
        PreviewMeasure {
            context,
            opts: self.active_opts(),
            geometry: self.window.as_ref().map(|w| (w.width(), w.height())),
            wrap_sign: &self.wrap_sign,
            wrap_sign_width: self.wrap_sign_width,
            color: self.color,
        }
    }

    pub fn preview_scroll(&mut self, context: PreviewContext) -> PreviewScroll {
        let opts = self.active_opts();
        let (width, height) = self
            .window
            .as_ref()
            .map_or((0, 0), |w| (w.width(), w.height()));
        let key = PreviewScrollKey {
            version: self.output.result.version,
            num_lines: self.output.result.lines.len(),
            width,
            height,
            term_size: context.term_size,
            header_lines: opts.header_lines,
            wrap: opts.wrap,
            wrap_word: opts.wrap_word,
        };
        if self.output.scroll_key != Some(key) {
            let old = self.output.scroll_key;
            let start = old
                .filter(|old| old.version == key.version && old.num_lines <= key.num_lines)
                .map_or_else(
                    || {
                        self.output.content_end = 0;
                        0
                    },
                    |old| old.num_lines,
                );
            if let Some(i) = self.output.result.lines[start..]
                .iter()
                .rposition(|line| has_visible_content(line))
            {
                self.output.content_end = start + i + 1;
            }
            self.output.scroll = self
                .measure(context)
                .measure_preview_scroll(&self.output.result.lines, self.output.content_end);
            self.output.scroll_key = Some(key);
        }
        self.output.scroll
    }

    pub fn update_preview_scroll(
        &mut self,
        context: PreviewContext,
        placeholders: ScrollPlaceholders<'_>,
        previous: &PreviewOpts,
        resume_follow: bool,
    ) {
        let follow = self.active_opts().follow;
        if resume_follow || previous.follow != follow {
            self.output.following.force(follow);
        }
        let previous_scroll = if previous.follow && !follow {
            ""
        } else {
            &previous.scroll
        };
        if previous_scroll != self.active_opts().scroll {
            self.output.offset_pending = true;
        }
        if !self.has_preview_window() || self.output.result.lines.is_empty() {
            return;
        }
        if self.output.following.enabled() {
            self.output.offset_pending = false;
            self.output.offset = self.preview_scroll(context).bottom;
        } else if self.output.offset_pending {
            let (offset, pending) = self
                .measure(context)
                .evaluate_scroll_offset(placeholders, &self.output.result);
            self.output.offset = offset.min(self.output.result.lines.len() as i32 - 1);
            self.output.offset_pending = pending;
        }
    }

    fn render_preview_spinner(&mut self, renderer: &mut LightRenderer, context: PreviewContext) {
        let spinner = PreviewSpinner {
            text: &self.output.result.spinner,
            color: self.spinner_color,
            info: self.active_opts().info,
            scrollable: self.rendered.scrollable,
            offset: self.rendered.offset,
            num_lines: self.output.result.lines.len(),
        };
        spinner.draw(
            self.window.as_mut().expect("preview window"),
            renderer,
            context,
        );
    }

    fn render_preview_area(
        &mut self,
        renderer: &mut LightRenderer,
        context: PreviewContext,
        delayed: bool,
    ) {
        let scroll = self.preview_scroll(context);
        let offset = scroll.constrain(self.output.offset);
        let mut body = self.output.result.lines.as_ref();
        let unchanged = delayed
            || (self.rendered.filled || body.len() == self.rendered.num_lines)
                && self.output.result.version == self.rendered.version
                && offset == self.rendered.offset;
        self.rendered.offset = offset;
        self.rendered.scrollable = !delayed && scroll.scrollable(offset);
        let info = self.active_opts().info;
        let opts = self.active_variant.select(&self.opts);
        let window = self.window.as_mut().expect("preview window");
        let height = window.height();
        if self.rendered.wipe && self.rendered.version != self.output.result.version {
            self.rendered.wipe = false;
            self.rendered.filled = false;
            window.erase(renderer);
        } else if unchanged {
            window.move_and_clear(renderer, 0, 0);
        } else {
            self.rendered.filled = false;
            if !window.erase_maybe(renderer) {
                window.draw_border(renderer);
                window.move_to(renderer, 0, 0);
            }
        }
        let measure = PreviewMeasure {
            context,
            opts,
            geometry: Some((window.width(), height)),
            wrap_sign: &self.wrap_sign,
            wrap_sign_width: self.wrap_sign_width,
            color: self.color,
        };
        let spinner = PreviewSpinner {
            text: &self.output.result.spinner,
            color: self.spinner_color,
            info,
            scrollable: self.rendered.scrollable,
            offset,
            num_lines: body.len(),
        };
        let mut surface = Surface {
            renderer,
            window,
            spinner,
            context,
        };
        if scroll.header_lines > 0 {
            let header;
            (header, body) = body.split_at(scroll.header_lines as usize);
            render_preview_text(
                &mut surface,
                measure,
                &mut self.rendered,
                height,
                header,
                0,
                false,
            );
            surface.move_and_clear(surface.y(), 0);
        }
        render_preview_text(
            &mut surface,
            measure,
            &mut self.rendered,
            height,
            body,
            scroll.header_lines - offset,
            unchanged,
        );
        if !unchanged {
            surface.window.finish_fill(surface.renderer);
        }
        if context.scrollbar {
            let (length, start) = scroll.scrollbar(offset);
            self.render_preview_scrollbar(renderer, scroll.header_rows, length, start);
        }
    }

    fn render_preview_scrollbar(
        &mut self,
        renderer: &mut LightRenderer,
        yoff: i32,
        bar_length: i32,
        bar_start: i32,
    ) {
        let window = self.window.as_ref().expect("preview window");
        let border = self.border.as_mut().expect("preview border");
        let height = window.height() as usize;
        let redraw = self.rendered.bar.len() != height
            || self.rendered.version != self.output.result.version;
        if redraw {
            self.rendered.bar.clear();
            self.rendered.bar.resize(height, false);
        }
        let x = window.left() + window.width() - border.left();
        let yshift = window.top() - border.top();
        for (i, previous) in self.rendered.bar.iter_mut().enumerate() {
            let row = i as i32;
            let bar = (yoff + bar_start..yoff + bar_start + bar_length).contains(&row);
            if !redraw && bar == *previous && !renderer.need_scrollbar_redraw() {
                continue;
            }
            *previous = bar;
            border.move_to(renderer, row + yshift, x);
            border.cprint(
                renderer,
                self.scrollbar_color,
                if bar { self.scrollbar.as_bytes() } else { b" " },
            );
        }
    }

    pub fn print_preview(&mut self, renderer: &mut LightRenderer, context: PreviewContext) {
        if self
            .window
            .as_ref()
            .is_none_or(|window| window.height() == 0)
        {
            return;
        }
        self.render_preview_area(renderer, context, false);
        self.render_preview_spinner(renderer, context);
        self.rendered.num_lines = self.output.result.lines.len();
        self.rendered.version = self.output.result.version;
    }

    pub fn print_preview_delayed(&mut self, renderer: &mut LightRenderer, context: PreviewContext) {
        if !self.has_preview_window() {
            return;
        }
        self.render_preview_area(renderer, context, true);
        let window = self.window.as_mut().unwrap();
        let message = context.metrics.trim_message(b"Loading ..", window.width());
        window.move_to(renderer, 0, window.width() - message.len() as i32);
        window.cprint(
            renderer,
            context.info_color.with_attr(Attr::REVERSE),
            &message,
        );
    }
}
