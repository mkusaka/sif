#[cfg(test)]
#[path = "tests/preview_scroll.rs"]
mod scroll_tests;
#[cfg(test)]
#[path = "tests/preview_render.rs"]
mod tests;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use regex::bytes::Regex;
use sif_tui::{
    Attr, ColorPair, FillReturn, LightRenderer, LightWindow, Renderer, TermSize, Window,
};
use sif_util::util::constrain;

use crate::ansi::next_ansi_escape_sequence;
use crate::options::PreviewOpts;

use super::Config;
use super::preview::{PreviewPane, PreviewResult, Previewed};
use super::render::TextMetrics;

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
    todo!("findPassThrough")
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
    todo!("isSafePassThrough")
}

pub(super) fn is_image_pass_through(pass_through: &[u8]) -> bool {
    todo!("isImagePassThrough")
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
    todo!("imageColumns")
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
    todo!("parsePreviewLine")
}

/// IND moves a row down while retaining the column; split those rows while
/// recreating their indentation. A preceding CUB subtracts from the column.
pub(super) fn split_on_ind(line: &[u8], metrics: TextMetrics) -> Option<Vec<Vec<u8>>> {
    todo!("splitOnIND")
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
        constrain(
            offset,
            self.header_lines,
            self.header_lines + self.body_lines - 1,
        )
    }

    pub fn scrollable(self, offset: i32) -> bool {
        self.body_lines > 0 && (self.bottom > self.header_lines || offset > self.header_lines)
    }

    pub fn scrollbar(self, offset: i32) -> (i32, i32) {
        let span = self.bottom - self.header_lines;
        if span == 0 {
            return (0, 0);
        }
        let length = (self.body_rows * (self.body_lines - span) / self.body_lines).max(1);
        (
            length,
            (self.body_rows - length) * constrain(offset - self.header_lines, 0, span) / span,
        )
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
        let mut rows = 0;
        for line in &lines[..n as usize] {
            rows += self.preview_line_height(line).0;
            if rows >= height {
                return (0, 0);
            }
        }
        if contains_image(&lines[..n as usize]) {
            (0, 0)
        } else {
            (n, rows)
        }
    }

    pub fn measure_preview_scroll(self, lines: &[Arc<[u8]>], content_end: usize) -> PreviewScroll {
        todo!("measurePreviewScroll")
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
        todo!("previewPageLines")
    }

    pub fn preview_line_height(self, line: &[u8]) -> (i32, bool) {
        todo!("previewLineHeight")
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
        todo!("wordWrapAnsiLine")
    }

    pub fn evaluate_scroll_offset(
        self,
        placeholders: ScrollPlaceholders<'_>,
        result: &PreviewResult,
    ) -> (i32, bool) {
        todo!("evaluateScrollOffset")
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
    fn link_begin(&mut self, uri: &str, params: &str);
    fn link_end(&mut self);
}

struct Surface<'a> {
    renderer: &'a mut LightRenderer,
    window: &'a mut LightWindow,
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
    fn link_begin(&mut self, uri: &str, params: &str) {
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
    todo!("renderPreviewText")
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
        todo!("previewScroll")
    }

    pub fn update_preview_scroll(
        &mut self,
        context: PreviewContext,
        placeholders: ScrollPlaceholders<'_>,
        previous: &PreviewOpts,
        resume_follow: bool,
    ) {
        todo!("updatePreviewScroll")
    }

    fn render_preview_spinner(&mut self, renderer: &mut LightRenderer, context: PreviewContext) {
        todo!("renderPreviewSpinner")
    }

    fn render_preview_area(
        &mut self,
        renderer: &mut LightRenderer,
        context: PreviewContext,
        delayed: bool,
    ) {
        todo!("renderPreviewArea")
    }

    fn render_preview_scrollbar(
        &mut self,
        renderer: &mut LightRenderer,
        yoff: i32,
        bar_length: i32,
        bar_start: i32,
    ) {
        todo!("renderPreviewScrollbar")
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
