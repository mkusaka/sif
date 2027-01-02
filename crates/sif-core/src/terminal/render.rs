#[cfg(test)]
#[path = "tests/render.rs"]
mod tests;

use std::collections::VecDeque;
use std::sync::Arc;

use sif_tui::{
    Attr, BorderShape, ColorAttr, ColorPair, ColorTheme, LightRenderer, LightWindow, Palette,
    Renderer, Window,
};
use sif_util::slab::Slab;
use sif_util::util::{
    constrain, runes_width_with, string_width_with, strings_width_with, truncate_with,
};
use sif_util::width::{AmbiguousWidth, graphemes};

use crate::ansi::{Url, extract_color};
use crate::options::{InfoStyle, LayoutType, Options};
use crate::pattern::Pattern;
use crate::result::{ColorOffset, Offset, color_offsets};
use crate::tokenizer::{get_last_delimiter, tokenize, transform};
use crate::{Delimiter, Item, ItemRef, Range, Token};

use super::layout::{LabelPrinter, WindowId, ansi_label_printer};
use super::list::{ItemLine, LineMeasure, ListCache, ListState, OwnedItemRef, item_runes};
use super::{InputState, LockedState, State};

#[derive(Clone, Copy)]
pub(super) struct TextMetrics {
    pub tabstop: i32,
    pub ambiguous: AmbiguousWidth,
}

impl TextMetrics {
    pub fn new(tabstop: i32, ambidouble: bool) -> Self {
        Self {
            tabstop,
            ambiguous: if ambidouble {
                AmbiguousWidth::Wide
            } else {
                AmbiguousWidth::Narrow
            },
        }
    }

    pub fn display_width(self, runes: &[char]) -> i32 {
        self.display_width_with_limit(runes, 0, i32::MAX)
    }

    pub fn display_width_with_prefix(self, text: &[u8], prefix_width: i32) -> i32 {
        strings_width_with(text, prefix_width, self.tabstop, i32::MAX, self.ambiguous).0
    }

    pub fn display_width_without_escapes(self, text: &[u8], prefix_width: i32) -> i32 {
        let (_, text, _) = super::preview_render::extract_pass_throughs(text);
        let (text, _, _) = extract_color(&text, None, None);
        self.display_width_with_prefix(&text, prefix_width)
    }

    pub fn trim_right(self, runes: &[char], width: i32) -> (&[char], bool) {
        self.trim_right_from(runes, 0, width)
    }

    pub fn trim_right_from(self, runes: &[char], prefix_width: i32, width: i32) -> (&[char], bool) {
        let (_, overflow) =
            runes_width_with(runes, prefix_width, self.tabstop, width, self.ambiguous);
        overflow.map_or((runes, false), |index| (&runes[..index], true))
    }

    pub fn display_width_with_limit(self, runes: &[char], prefix_width: i32, limit: i32) -> i32 {
        runes_width_with(runes, prefix_width, self.tabstop, limit, self.ambiguous).0
    }

    pub fn trim_left(self, runes: &[char], width: i32, ellipsis_width: i32) -> (&[char], usize) {
        let (mut encoded, mut queue) = (String::new(), VecDeque::new());
        self.trim_left_reusing(runes, width, ellipsis_width, &mut encoded, &mut queue)
    }

    fn trim_left_reusing<'a>(
        self,
        runes: &'a [char],
        width: i32,
        ellipsis_width: i32,
        encoded: &mut String,
        queue: &mut VecDeque<(usize, i32)>,
    ) -> (&'a [char], usize) {
        let limit = width.max(0) - ellipsis_width;
        encoded.clear();
        encoded.extend(runes);
        if encoded.bytes().all(|b| (b' '..=b'~').contains(&b)) {
            let trimmed = runes.len().saturating_sub(limit.max(0) as usize);
            return (&runes[trimmed..], trimmed);
        }
        queue.clear();
        let mut running = 0;
        let mut adjusted = 0;
        let mut queued_width = 0;
        let mut pending = 0;
        let mut trimmed = 0;
        let process =
            |queue: &mut VecDeque<(usize, i32)>, adjusted: &mut i32, trimmed: &mut usize| {
                while *adjusted > limit {
                    let Some((len, width)) = queue.pop_front() else {
                        break;
                    };
                    *adjusted -= width;
                    *trimmed += len;
                }
            };
        // Removing a cell before the next tab can increase the tab's width.
        // Hold up to one tab stop before committing the segment widths.
        for (cluster, width) in graphemes(encoded.as_bytes(), self.ambiguous) {
            let tab = cluster == b"\t";
            let width = if tab {
                self.tabstop - running % self.tabstop
            } else {
                cell_width(cluster, width)
            };
            running += width;
            adjusted += width;
            queue.push_back((scalar_count(cluster), width));
            queued_width += width;
            if queued_width >= self.tabstop || tab {
                if tab {
                    let len = queue.len();
                    for (_, w) in queue.iter_mut().skip(pending).take(len - pending - 1) {
                        *w = 0;
                    }
                    queue.back_mut().unwrap().1 = self.tabstop;
                }
                process(queue, &mut adjusted, &mut trimmed);
                pending = queue.len();
                queued_width = 0;
            }
        }
        process(queue, &mut adjusted, &mut trimmed);
        (&runes[trimmed..], trimmed)
    }

    pub fn overflow(self, runes: &[char], max: i32) -> bool {
        self.display_width_with_limit(runes, 0, max) > max
    }

    pub fn process_tabs_str(self, input: &[u8], prefix_width: i32) -> (Vec<u8>, i32) {
        let mut out = Vec::with_capacity(input.len());
        let mut width = prefix_width;
        for (cluster, w) in graphemes(input, self.ambiguous) {
            if cluster == b"\t" {
                let padding = self.tabstop - width % self.tabstop;
                out.extend(std::iter::repeat_n(b' ', padding as usize));
                width += padding;
            } else {
                out.extend_from_slice(cluster);
                width += cell_width(cluster, w);
            }
        }
        (out, width)
    }

    pub fn process_tabs(self, runes: &[char], prefix_width: i32) -> (Vec<u8>, i32) {
        self.process_tabs_str(runes.iter().collect::<String>().as_bytes(), prefix_width)
    }

    pub fn trim_message(self, message: &[u8], max_width: i32) -> Vec<u8> {
        if max_width >= 0 && message.len() <= max_width as usize {
            return message.to_vec();
        }
        let runes = decode_runes(message);
        let (runes, _) = self.trim_right(&runes, max_width - 2);
        let mut text = runes.iter().collect::<String>().into_bytes();
        text.extend(std::iter::repeat_n(b'.', max_width.clamp(0, 2) as usize));
        text
    }
}

fn cell_width(cluster: &[u8], width: i32) -> i32 {
    match cluster {
        b"\r\n" => 2,
        b"\r" | b"\n" => 1,
        _ => width,
    }
}

fn scalar_count(utf8: &[u8]) -> usize {
    utf8.iter().filter(|&&byte| byte & 0xc0 != 0x80).count()
}

pub(super) fn decode_runes(input: &[u8]) -> Vec<char> {
    input
        .utf8_chunks()
        .flat_map(|chunk| {
            chunk
                .valid()
                .chars()
                .chain(std::iter::repeat_n('\u{fffd}', chunk.invalid().len()))
        })
        .collect()
}

/// Larger gaps look the same, as no more than one item fits on the screen.
/// The bound keeps sums of row counts within `i32`.
pub(super) const MAX_GAP: i32 = 16383;

pub(super) struct Decorations {
    pub wrap: bool,
    pub wrap_word: bool,
    pub wrap_sign: String,
    pub wrap_sign_width: i32,
    pub multi_line: bool,
    pub keep_right: bool,
    pub hscroll: bool,
    pub hscroll_off: i32,
    pub scroll_off: i32,
    pub cycle: bool,
    pub highlight_line: bool,
    pub gap: i32,
    pub gap_line: Option<LabelPrinter>,
    pub separator: Option<LabelPrinter>,
    pub separator_auto: bool,
    pub ellipsis: String,
    pub scrollbar: String,
    pub pointer: String,
    pub pointer_len: i32,
    pub pointer_empty: String,
    pub pointer_empty_raw: String,
    pub gutter_reverse: bool,
    pub gutter_raw_reverse: bool,
    pub marker: String,
    pub marker_len: i32,
    pub marker_empty: String,
    pub marker_multi_line: [String; 3],
    pub freeze_left: i32,
    pub freeze_right: i32,
    pub nth_attr: Attr,
    delimiter: Delimiter,
}

impl Decorations {
    pub fn new(opts: &Options, metrics: TextMetrics, palette: &Palette) -> Self {
        let width = |text: &str| string_width_with(text, metrics.ambiguous);
        let unicode = opts.unicode;
        let (wrap_sign, wrap_sign_width) = metrics.process_tabs_str(
            opts.wrap_sign
                .as_deref()
                .unwrap_or(if unicode { "↳ " } else { "> " })
                .as_bytes(),
            0,
        );
        let pointer = opts.pointer.clone().expect("postprocessed pointer");
        let pointer_len = width(&pointer);
        let marker = opts.marker.clone().expect("postprocessed marker");
        let marker_len = width(&marker);
        let empty = |gutter: &str| {
            if pointer_len == 0 {
                String::new()
            } else {
                format!("{gutter}{}", " ".repeat((pointer_len - 1) as usize))
            }
        };
        let separator = opts
            .separator
            .as_deref()
            .unwrap_or(if unicode { "─" } else { "-" });
        let scrollbar = opts
            .scrollbar
            .as_deref()
            .unwrap_or(if unicode && width("│") == 1 {
                "│"
            } else {
                "|"
            });
        Self {
            wrap: opts.wrap,
            wrap_word: opts.wrap_word,
            wrap_sign: String::from_utf8(wrap_sign).expect("tab expansion preserves UTF-8"),
            wrap_sign_width,
            multi_line: opts.read_zero && opts.multi_line,
            keep_right: opts.keep_right,
            hscroll: opts.hscroll,
            hscroll_off: opts.hscroll_off,
            scroll_off: opts.scroll_off,
            cycle: opts.cycle,
            highlight_line: opts.cursor_line,
            gap: opts.gap.min(MAX_GAP),
            gap_line: (opts.gap > 0)
                .then(|| {
                    ansi_label_printer(
                        opts.gap_line.as_deref().unwrap_or_default().as_bytes(),
                        palette.col_gap_line,
                        true,
                        metrics,
                    )
                })
                .flatten(),
            separator: ansi_label_printer(
                separator.as_bytes(),
                palette.col_separator,
                true,
                metrics,
            ),
            separator_auto: opts.separator.is_none(),
            ellipsis: opts
                .ellipsis
                .clone()
                .unwrap_or_else(|| if unicode { "··" } else { ".." }.into()),
            scrollbar: scrollbar
                .chars()
                .next()
                .map_or_else(String::new, |c| c.to_string()),
            pointer_empty: empty(opts.gutter.as_deref().unwrap_or(if unicode {
                "▌"
            } else {
                " "
            })),
            pointer_empty_raw: empty(opts.gutter_raw.as_deref().unwrap_or(if unicode {
                "▖"
            } else {
                ":"
            })),
            pointer,
            pointer_len,
            gutter_reverse: opts.gutter.is_none() && !unicode,
            gutter_raw_reverse: false,
            marker,
            marker_len,
            marker_empty: " ".repeat(marker_len as usize),
            marker_multi_line: opts
                .marker_multi
                .clone()
                .expect("postprocessed multiline marker"),
            freeze_left: opts.freeze_left,
            freeze_right: opts.freeze_right,
            delimiter: opts.delimiter.clone(),
            nth_attr: opts
                .theme
                .as_ref()
                .map_or(Attr::UNDEFINED, |theme| theme.nth.attr),
        }
    }

    pub fn can_span_multi_lines(&self) -> bool {
        self.wrap || self.multi_line || self.gap > 0
    }

    pub fn item_lines(
        &self,
        item: ItemRef<'_>,
        at_most: usize,
        wrap_cols: i32,
        metrics: TextMetrics,
    ) -> (Vec<Vec<char>>, bool) {
        let mut scratch = Vec::new();
        let text = item_runes(item, &mut scratch);
        let mut lines = Vec::new();
        let (_, overflow) = self
            .line_measure(wrap_cols, metrics)
            .visit_lines(text, at_most, |r| lines.push(text[r].to_vec()));
        (lines, overflow)
    }

    fn line_measure(&self, wrap_cols: i32, metrics: TextMetrics) -> LineMeasure {
        LineMeasure {
            wrap: wrap_cols > 0,
            wrap_word: self.wrap_word,
            wrap_cols,
            multi_line: self.multi_line,
            gap: self.gap,
            wrap_sign_width: self.wrap_sign_width,
            tabstop: metrics.tabstop,
            ambiguous: metrics.ambiguous,
        }
    }
}

pub(super) struct Prompt {
    pub item: Item,
    pub width: i32,
}

pub(super) fn parse_prompt(prompt: &str, color: ColorPair, metrics: TextMetrics) -> Prompt {
    let prompt = prompt.split('\n').next().unwrap_or_default();
    let (text, mut offsets, _) = extract_color(prompt.as_bytes(), None, None);
    let mut end = text.len();
    while end > 0 && matches!(text[end - 1], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        end -= 1;
    }
    let blank_start = offsets.last().map_or(end as i32, |last| last.offset[1]);
    if blank_start < text.len() as i32 {
        let state = crate::AnsiState {
            fg: color.fg(),
            bg: color.bg(),
            attr: Attr::CLEAR,
            ..crate::AnsiState::default()
        };
        offsets.push(crate::AnsiOffset {
            offset: [blank_start, text.len() as i32],
            color: state,
        });
    }
    let width = metrics.process_tabs_str(&text, 0).1;
    let mut item = Item::new(&text, 0);
    item.colors = (!offsets.is_empty()).then(|| offsets.into());
    Prompt { item, width }
}

#[derive(Clone, Copy)]
pub(super) enum MarkerClass {
    Single,
    Top,
    Middle,
    Bottom,
}

/// Shared data for a draw, separate from the terminal's mutable output.
pub(super) struct DrawStyle<'a> {
    pub theme: &'a ColorTheme,
    pub palette: &'a Palette,
    pub decorations: &'a Decorations,
    pub metrics: TextMetrics,
    pub layout: LayoutType,
    pub nth: &'a [Range],
    pub delimiter: &'a Delimiter,
    pub wrap_cols: i32,
    pub bar_col: i32,
    rows: DrawRows,
}

#[derive(Clone, Copy)]
struct DrawRows {
    target: WindowId,
    prompt: i32,
    header: i32,
    header_start: i32,
}

impl DrawRows {
    fn move_to(
        self,
        renderer: &mut LightRenderer,
        window: &mut LightWindow,
        layout: LayoutType,
        y: i32,
        x: i32,
        clear: bool,
    ) {
        move_to(
            renderer,
            window,
            self.target,
            layout,
            self.prompt,
            self.header,
            y,
            x,
            clear,
        );
    }
}

pub(super) struct HighlightMatch {
    pub offsets: Vec<Offset>,
    pub positions: Option<Vec<usize>>,
    pub nth_tokens: Vec<Token>,
}

pub(super) fn match_for_display(
    item: ItemRef<'_>,
    pattern: Option<&Pattern>,
    nth: &[Range],
    slab: &mut Slab,
    _scratch: &mut Item,
) -> HighlightMatch {
    let Some(pattern) = pattern.filter(|p| !p.is_empty()) else {
        return HighlightMatch {
            offsets: Vec::new(),
            positions: None,
            nth_tokens: Vec::new(),
        };
    };
    // The matcher caches transformed tokens on the chunk, not on the item.
    // Matching directly on the immutable item does not consult that cache.
    let matched = pattern.match_item(item.item, true, slab);
    let nth_tokens = if pattern.options.nth == nth && !nth.is_empty() {
        pattern.transform_input(item.item)
    } else {
        Vec::new()
    };
    let (offsets, positions) = matched.map_or_else(
        || (Vec::new(), None),
        |matched| (matched.offsets, matched.positions),
    );
    HighlightMatch {
        offsets,
        positions,
        nth_tokens,
    }
}

/// Replace `withWindow`'s temporary pointer alias with a scoped borrow.
pub(super) fn with_window<T>(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    draw: impl FnOnce(&mut LightRenderer, &mut LightWindow) -> T,
) -> T {
    draw(renderer, window)
}

pub(super) fn move_to(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    target: WindowId,
    layout: LayoutType,
    prompt_lines: i32,
    header_lines: i32,
    y: i32,
    x: i32,
    clear: bool,
) {
    let height = window.height();
    let y = match layout {
        LayoutType::Default => height - y - 1,
        LayoutType::ReverseList if !in_list_window(target) && target != WindowId::HeaderLines => {
            height - y - 1
        }
        LayoutType::ReverseList if y < prompt_lines + header_lines => height - y - 1,
        LayoutType::ReverseList => y - prompt_lines - header_lines,
        LayoutType::Reverse => y,
    };
    if clear {
        window.move_and_clear(renderer, y, x);
    } else {
        window.move_to(renderer, y, x);
    }
}

pub(super) fn print_colored_string(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    text: &[char],
    offsets: &[ColorOffset],
    base: ColorPair,
    prefix_width: i32,
    metrics: TextMetrics,
) {
    print_spans(
        renderer,
        window,
        text,
        offsets
            .iter()
            .map(|span| (span.offset, span.color, span.url.as_deref())),
        base,
        prefix_width,
        metrics,
        &mut TextBuffer::default(),
    );
}

#[derive(Default)]
struct TextBuffer {
    encoded: String,
    expanded: Vec<u8>,
}

impl TextBuffer {
    fn print(
        &mut self,
        renderer: &mut LightRenderer,
        window: &mut LightWindow,
        color: ColorPair,
        text: &[char],
        prefix: i32,
        metrics: TextMetrics,
    ) -> i32 {
        self.encoded.clear();
        self.encoded.extend(text);
        let mut width = prefix;
        let has_tabs = self.encoded.as_bytes().contains(&b'\t');
        if has_tabs {
            self.expanded.clear();
        }
        for (cluster, w) in graphemes(self.encoded.as_bytes(), metrics.ambiguous) {
            if cluster == b"\t" {
                let padding = metrics.tabstop - width % metrics.tabstop;
                self.expanded
                    .resize(self.expanded.len() + padding as usize, b' ');
                width += padding;
            } else {
                if has_tabs {
                    self.expanded.extend_from_slice(cluster);
                }
                width += cell_width(cluster, w);
            }
        }
        window.cprint(
            renderer,
            color,
            if has_tabs {
                &self.expanded
            } else {
                self.encoded.as_bytes()
            },
        );
        width
    }
}

#[allow(clippy::too_many_arguments)]
fn print_spans<'a>(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    text: &[char],
    spans: impl IntoIterator<Item = (Offset, ColorPair, Option<&'a Url>)>,
    base: ColorPair,
    mut prefix: i32,
    metrics: TextMetrics,
    buffer: &mut TextBuffer,
) {
    let mut index = 0;
    let mut url = None;
    let end = text.len() as i32;
    for (offset, color, next_url) in spans {
        let [b, e] = offset.map(|offset| constrain(offset, index, end));
        if let Some(current) = url
            && !next_url.is_some_and(|next| std::ptr::eq(current, next))
        {
            window.link_end(renderer);
            url = None;
        }
        prefix = buffer.print(
            renderer,
            window,
            base,
            &text[index as usize..b as usize],
            prefix,
            metrics,
        );
        if b < e {
            if url.is_none()
                && let Some(next) = next_url
            {
                window.link_begin(renderer, &next.uri, &next.params);
                url = Some(next);
            }
            prefix = buffer.print(
                renderer,
                window,
                color,
                &text[b as usize..e as usize],
                prefix,
                metrics,
            );
        }
        index = e;
        if index >= end {
            break;
        }
    }
    if url.is_some() {
        window.link_end(renderer);
    }
    if index < end {
        buffer.print(
            renderer,
            window,
            base,
            &text[index as usize..],
            prefix,
            metrics,
        );
    }
}

#[derive(Default)]
pub(super) struct HighlightBuffer {
    item: Vec<char>,
    lines: Vec<std::ops::Range<usize>>,
    chars: Vec<Offset>,
    nth: Vec<Offset>,
    colors: Vec<ColorOffset>,
    line_colors: Vec<(usize, Offset)>,
    parts: PartBuffers,
    encoded: String,
    print: TextBuffer,
}

#[derive(Default)]
struct PartBuffers {
    parts: [LinePart; 3],
    encoded: String,
    queue: VecDeque<(usize, i32)>,
    ellipsis: Vec<char>,
}

#[derive(Default)]
struct LinePart {
    trimmed: Vec<char>,
    clipped: bool,
    visible: bool,
    shift: i32,
    prefix: i32,
}

type PreTask<'a> = dyn FnMut(&mut LightRenderer, &mut LightWindow, MarkerClass) -> i32 + 'a;
type PostTask<'a> =
    dyn FnMut(&mut LightRenderer, &mut LightWindow, i32, i32, bool, bool, ColorPair) + 'a;

#[allow(clippy::too_many_arguments)]
pub(super) fn print_highlighted(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    result: ItemRef<'_>,
    highlights: Option<HighlightMatch>,
    col_base: ColorPair,
    col_match: ColorPair,
    match_bg: ColorAttr,
    current: bool,
    hidden: bool,
    line: i32,
    max_line: i32,
    force_redraw: bool,
    pre_task: &mut PreTask<'_>,
    post_task: Option<&mut PostTask<'_>>,
    nth_overlay: Attr,
) -> i32 {
    draw_highlighted(
        renderer,
        window,
        style,
        result,
        highlights,
        col_base,
        col_match,
        match_bg,
        current,
        hidden,
        line,
        max_line,
        force_redraw,
        pre_task,
        post_task,
        nth_overlay,
        &mut HighlightBuffer::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_highlighted(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    result: ItemRef<'_>,
    highlights: Option<HighlightMatch>,
    mut base: ColorPair,
    matched: ColorPair,
    match_bg: ColorAttr,
    current: bool,
    hidden: bool,
    mut line: i32,
    max_line: i32,
    force_redraw: bool,
    pre_task: &mut PreTask<'_>,
    mut post_task: Option<&mut PostTask<'_>>,
    nth_overlay: Attr,
    buffer: &mut HighlightBuffer,
) -> i32 {
    let deco = style.decorations;
    let metrics = style.metrics;
    let wrap = style.wrap_cols > 0;
    let HighlightMatch {
        offsets,
        mut positions,
        mut nth_tokens,
    } = highlights.unwrap_or_else(|| HighlightMatch {
        offsets: Vec::new(),
        positions: None,
        nth_tokens: Vec::new(),
    });
    let chars = &mut buffer.chars;
    chars.clear();
    let text = item_runes(result, &mut buffer.item);
    if let Some(positions) = &mut positions
        && !positions.is_empty()
    {
        positions.sort_unstable();
        let bytes = if let Some(bytes) = result.text.bytes() {
            bytes
        } else {
            buffer.encoded.clear();
            buffer.encoded.extend(text);
            buffer.encoded.as_bytes()
        };
        let (mut index, mut byte) = (0, 0);
        for &pos in positions.iter() {
            for ch in &text[index..pos] {
                byte += ch.len_utf8();
            }
            index = pos;
            // Highlight the complete grapheme starting at a matched scalar.
            let len = graphemes(&bytes[byte..], metrics.ambiguous)
                .next()
                .map_or(1, |(cluster, _)| scalar_count(cluster));
            chars.push([pos as i32, (pos + len) as i32]);
        }
    }
    let char_offsets = if positions.is_some() {
        chars.as_slice()
    } else {
        &offsets
    };
    let nth = &mut buffer.nth;
    nth.clear();
    if post_task.is_some() {
        let whole = style.nth.is_empty() || style.nth.iter().any(|range| range.is_full());
        if whole && deco.nth_attr.intersects(Attr::REGULAR) {
            base = base.with_new_attr(
                style
                    .palette
                    .col_normal
                    .attr()
                    .merge(deco.nth_attr)
                    .merge(nth_overlay),
            );
        }
        if !whole && deco.nth_attr != Attr::UNDEFINED {
            if nth_tokens.is_empty() {
                nth_tokens = transform(
                    &tokenize(result.text.to_str().as_bytes(), style.delimiter),
                    style.nth,
                );
            }
            nth.extend(nth_tokens.iter().map(|token| {
                let start = token.prefix_length;
                [
                    start,
                    start + (token.text.len() - token.text.trailing_whitespaces()) as i32,
                ]
            }));
            nth.sort_unstable();
        }
    }
    let colors = &mut buffer.colors;
    colors.clear();
    if result.colors().is_empty() && nth.is_empty() {
        colors.extend(char_offsets.iter().map(|&offset| ColorOffset {
            offset,
            color: matched,
            matched: true,
            url: None,
        }));
    } else {
        colors.extend(color_offsets(
            result.item,
            char_offsets,
            nth,
            style.theme,
            base,
            matched,
            style.palette.col_normal.attr(),
            deco.nth_attr,
            nth_overlay,
            hidden,
        ));
    }
    let text_base = if hidden {
        base.with_fg(style.theme.nomatch)
    } else {
        base
    };
    let (freeze_left, freeze_right) = frozen_offsets(style, result);

    // Headers and footers in windows of their own show the first line of an item.
    let spans_lines =
        style.rows.target == WindowId::List && (wrap || deco.multi_line || deco.gap > 0);
    let max_lines = if spans_lines { max_line - line + 1 } else { 1 } as usize;
    let measure = deco.line_measure(style.wrap_cols, metrics);
    let lines = &mut buffer.lines;
    lines.clear();
    let (num_lines, overflow) = measure.visit_lines(text, max_lines, |range| lines.push(range));
    let mut skip = 0;
    let mut wrapped = false;
    if spans_lines
        && style.layout == LayoutType::Default
        && !current
        && max_lines == num_lines
        && overflow
    {
        lines.clear();
        measure.visit_lines(text, usize::MAX, |range| lines.push(range));
        skip = lines.len() - max_lines;
        let previous = &lines[skip - 1];
        wrapped = !text[previous.start..previous.end].ends_with(&['\n']);
    }
    let total_lines = lines.len();
    let mut final_line = line;
    let mut from = 0;
    let mut next = 0;
    for (offset, range) in lines.iter().enumerate() {
        let text = &text[range.start..range.end];
        if line > max_line && max_line != 0 {
            break;
        }
        final_line = line;
        let end = from + text.len() as i32;
        let mut lbg = ColorPair::default();
        buffer.line_colors.clear();
        while next < colors.len() {
            let [start, finish] = colors[next].offset;
            if start >= end {
                if colors[next].is_full_bg_marker(end) {
                    lbg = colors[next].color;
                }
                break;
            }
            if start < from {
                next += 1;
                continue;
            }
            if finish >= end {
                if colors
                    .get(next + 1)
                    .is_some_and(|span| span.is_full_bg_marker(end))
                {
                    lbg = colors[next + 1].color;
                    colors.swap(next, next + 1);
                    next += 1;
                }
                buffer.line_colors.push((next, [start - from, end]));
                colors[next].offset[0] = end;
                break;
            }
            buffer
                .line_colors
                .push((next, [start - from, finish - from]));
            next += 1;
        }
        let left = if freeze_left > from && freeze_left < end {
            (freeze_left - from) as usize
        } else {
            0
        };
        let right = if freeze_right >= from && freeze_right < end {
            (freeze_right - from) as usize
        } else {
            text.len()
        };
        from = end;
        if offset < skip {
            continue;
        }
        let visible_offset = offset - skip;
        let row = if style.layout == LayoutType::Default {
            line + num_lines as i32 - 2 * visible_offset as i32 - 1
        } else {
            line
        };
        style.rows.move_to(
            renderer,
            window,
            style.layout,
            row,
            0,
            force_redraw && post_task.is_none(),
        );
        let marker = match (num_lines, visible_offset, skip > 0, overflow) {
            (1, _, _, false) => MarkerClass::Single,
            (1, _, true, _) => MarkerClass::Bottom,
            (1, _, _, _) | (_, 0, false, _) => MarkerClass::Top,
            (count, i, cutoff, overflow) if i == count - 1 && (cutoff || !overflow) => {
                MarkerClass::Bottom
            }
            _ => MarkerClass::Middle,
        };
        let indent = pre_task(renderer, window, marker);
        let mut max_width = window.width() - indent - style.bar_col;
        let was_wrapped = wrapped;
        if was_wrapped {
            if max_width < deco.wrap_sign_width {
                let (sign, _) = truncate_with(&deco.wrap_sign, max_width, metrics.ambiguous);
                buffer.encoded.clear();
                buffer.encoded.extend(sign);
                window.cprint(
                    renderer,
                    base.with_attr(Attr::DIM),
                    buffer.encoded.as_bytes(),
                );
                max_width = 0;
            } else {
                window.cprint(
                    renderer,
                    base.with_attr(Attr::DIM),
                    deco.wrap_sign.as_bytes(),
                );
                max_width -= deco.wrap_sign_width;
            }
        }
        let text = if offset + 1 < total_lines
            && let Some(text) = text.strip_suffix(&['\n'])
        {
            wrapped = false;
            text
        } else {
            wrapped = true;
            text
        };
        let right = right.min(text.len());
        let (middle, frozen_right) = if right >= left {
            (&text[left..right], &text[right..])
        } else {
            (&text[left..], &text[..0])
        };
        let parts = [&text[..left], frozen_right, middle];
        let max_end = buffer
            .line_colors
            .iter()
            .filter(|&&(i, _)| colors[i].matched)
            .map(|&(_, [_, end])| end)
            .max()
            .unwrap_or(0);
        // As in fzf, the end of the match is only relative to a part if the line has any color
        // span. It decides which side of an overlong part is cut.
        let shifts = if buffer.line_colors.is_empty() {
            [0; 3]
        } else {
            [0, right as i32, left as i32]
        };
        let width = buffer.parts.trim(
            style,
            parts,
            shifts,
            max_width,
            max_end,
            positions.is_some(),
        );
        // Measure the frozen right segment before the middle, but print it last.
        for index in [0, 2, 1] {
            let part = &buffer.parts.parts[index];
            if !part.visible {
                continue;
            }
            let text = if part.clipped {
                &part.trimmed
            } else {
                parts[index]
            };
            let spans = buffer.line_colors.iter().map(|&(i, offset)| {
                let span = &colors[i];
                let color = if span.matched && match_bg.color.0 >= 0 {
                    span.color.with_bg(ColorAttr {
                        color: match_bg.color,
                        attr: Attr::UNDEFINED,
                    })
                } else {
                    span.color
                };
                (
                    offset.map(|col| col - part.shift),
                    color,
                    span.url.as_deref(),
                )
            });
            print_spans(
                renderer,
                window,
                text,
                spans,
                text_base,
                part.prefix,
                metrics,
                &mut buffer.print,
            );
        }
        if let Some(post) = &mut post_task {
            post(renderer, window, row, width, was_wrapped, force_redraw, lbg);
        }
        line += 1;
    }
    final_line
}

fn frozen_offsets(style: &DrawStyle<'_>, item: ItemRef<'_>) -> (i32, i32) {
    let deco = style.decorations;
    if !deco.hscroll || style.wrap_cols > 0 || deco.freeze_left == 0 && deco.freeze_right == 0 {
        return (-1, -1);
    }
    let tokens = tokenize(item.text.to_str().as_bytes(), style.delimiter);
    let mut left = -1;
    let mut right = -1;
    if deco.freeze_left > 0 && !tokens.is_empty() {
        let token = &tokens[(deco.freeze_left as usize).min(tokens.len()) - 1];
        left = token.prefix_length + (token.text.len() - token.text.trailing_whitespaces()) as i32;
    }
    if deco.freeze_right > 0 {
        let index = (deco.freeze_left - 1).max(tokens.len() as i32 - deco.freeze_right - 1);
        if index < 0 {
            right = 0;
        } else if index >= deco.freeze_left {
            let token = &tokens[index as usize];
            let text = token.text.to_str();
            let delimiter = get_last_delimiter(text.as_bytes(), style.delimiter);
            let delimiter = std::str::from_utf8(delimiter).expect("delimiter matched decoded text");
            right = token.prefix_length + token.text.len() as i32
                - delimiter
                    .trim_start_matches(char::is_whitespace)
                    .chars()
                    .count() as i32;
        }
        right = right.max(left);
    }
    (left, right)
}

impl PartBuffers {
    fn trim(
        &mut self,
        style: &DrawStyle<'_>,
        parts: [&[char]; 3],
        shifts: [i32; 3],
        mut max_width: i32,
        max_end: i32,
        has_positions: bool,
    ) -> i32 {
        let deco = style.decorations;
        let metrics = style.metrics;
        let mut width_sum = 0;
        let mut left_width = 0;
        for (index, part) in self.parts.iter_mut().enumerate() {
            let runes = parts[index];
            part.visible = false;
            if runes.is_empty() {
                continue;
            }
            part.shift = shifts[index];
            part.prefix = if index == 2 { left_width } else { 0 };
            part.clipped = false;
            self.ellipsis.clear();
            let mut ellipsis_width = 0;
            for (cluster, width) in graphemes(deco.ellipsis.as_bytes(), metrics.ambiguous) {
                let width = cell_width(cluster, width);
                if ellipsis_width + width > max_width {
                    break;
                }
                ellipsis_width += width;
                self.ellipsis
                    .extend(std::str::from_utf8(cluster).unwrap().chars());
            }
            // Frozen parts leave room for the middle ellipsis.
            let adjusted_width = max_width - if index < 2 { ellipsis_width } else { 0 };
            let mut width = metrics.display_width_with_limit(runes, part.prefix, adjusted_width);
            if style.wrap_cols == 0 && width > adjusted_width {
                let max_end = constrain(
                    max_end - part.shift + (max_width / 2 - ellipsis_width).min(deco.hscroll_off),
                    0,
                    runes.len() as i32,
                ) as usize;
                part.clipped = true;
                part.trimmed.clear();
                if deco.hscroll && (index == 1 || index == 2 && deco.keep_right && !has_positions) {
                    let (suffix, diff) = metrics.trim_left_reusing(
                        runes,
                        max_width,
                        ellipsis_width,
                        &mut self.encoded,
                        &mut self.queue,
                    );
                    part.trimmed.extend(&self.ellipsis);
                    part.trimmed.extend(suffix);
                    part.shift += diff as i32 - self.ellipsis.len() as i32;
                } else if !deco.hscroll
                    || index == 0
                    || !metrics.overflow(&runes[..max_end], max_width - ellipsis_width)
                {
                    part.trimmed
                        .extend(metrics.trim_right(runes, max_width - ellipsis_width).0);
                    part.trimmed.extend(&self.ellipsis);
                } else {
                    let add_right = metrics.overflow(&runes[max_end..], ellipsis_width);
                    let proposed = if add_right {
                        part.trimmed.extend(&runes[..max_end]);
                        part.trimmed.extend(&self.ellipsis);
                        &part.trimmed
                    } else {
                        runes
                    };
                    let (suffix, diff) = metrics.trim_left_reusing(
                        proposed,
                        max_width,
                        ellipsis_width,
                        &mut self.encoded,
                        &mut self.queue,
                    );
                    let kept = suffix.len();
                    if add_right {
                        part.trimmed.copy_within(diff.., 0);
                        part.trimmed.truncate(kept);
                    } else {
                        part.trimmed.extend(&runes[diff..]);
                    }
                    let ellipsis_len = self.ellipsis.len();
                    part.trimmed.resize(kept + ellipsis_len, '\0');
                    part.trimmed.copy_within(..kept, ellipsis_len);
                    part.trimmed[..ellipsis_len].copy_from_slice(&self.ellipsis);
                    part.shift += diff as i32 - ellipsis_len as i32;
                }
                width = metrics.display_width_with_limit(&part.trimmed, 0, max_width);
            }
            width_sum += width;
            if index == 0 {
                left_width = width;
            }
            if max_width <= 0 {
                for part in &mut self.parts[index + 1..] {
                    part.visible = false;
                }
                break;
            }
            part.visible = true;
            max_width -= width;
        }
        width_sum
    }
}

pub(super) fn print_header_impl(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    target: WindowId,
    _shape: BorderShape,
    lines1: &[String],
    lines2: &[Item],
    indent: i32,
) {
    draw_section(
        renderer,
        window,
        style,
        lines1,
        lines2,
        indent,
        style.palette.col_header,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_section(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    lines1: &[String],
    lines2: &[Item],
    indent: i32,
    color: ColorPair,
    footer: bool,
) {
    let indent_text = vec![b' '; indent as usize];
    let mut ansi = None;
    let mut buffer = HighlightBuffer::default();
    let max = window.height().max(0) as usize;
    let static_lines = if footer {
        &lines1[..lines1.len().min(max)]
    } else {
        lines1
    };
    for idx in 0..static_lines.len() + lines2.len() {
        let line = if style.layout != LayoutType::Reverse && idx < static_lines.len() {
            static_lines.len() - idx - 1
        } else {
            idx
        } as i32
            + style.rows.header_start;
        if line >= window.height() {
            continue;
        }
        let parsed;
        let item = if let Some(text) = static_lines.get(idx) {
            let (bytes, colors, state) = extract_color(text.as_bytes(), ansi.as_ref(), None);
            ansi = state;
            parsed = Item {
                colors: (!colors.is_empty()).then(|| colors.into()),
                ..Item::new(&bytes, 0)
            };
            &parsed
        } else {
            &lines2[idx - static_lines.len()]
        };
        draw_highlighted(
            renderer,
            window,
            style,
            ItemRef {
                item,
                rank: Default::default(),
            },
            None,
            color,
            color,
            ColorAttr::new(),
            false,
            false,
            line,
            line,
            true,
            &mut |renderer, window, _| {
                window.print(renderer, &indent_text);
                indent
            },
            None,
            Attr::UNDEFINED,
            &mut buffer,
        );
    }
}

pub(super) fn in_list_window(target: WindowId) -> bool {
    target == WindowId::List
}

pub(super) fn mark_empty_line(lines: &mut [ItemLine], target: WindowId, line: i32) {
    if in_list_window(target) {
        lines[line as usize] = ItemLine {
            valid: true,
            first_line: line,
            empty: true,
            ..ItemLine::default()
        };
    }
}

pub(super) fn mark_other_line(lines: &mut [ItemLine], target: WindowId, line: i32) {
    if in_list_window(target) {
        lines[line as usize] = ItemLine {
            valid: true,
            first_line: line,
            other: true,
            ..ItemLine::default()
        };
    }
}

#[derive(Default)]
pub(super) struct ListDrawBuffers {
    highlights: HighlightBuffer,
    spaces: Vec<u8>,
    jump_label: String,
}

pub(super) struct ListDraw<'a> {
    pub renderer: &'a mut LightRenderer,
    pub window: &'a mut LightWindow,
    pub style: DrawStyle<'a>,
    pub list: &'a ListState,
    pub prev_lines: &'a mut [ItemLine],
    pub pattern: Option<&'a Pattern>,
    pub slab: &'a mut Slab,
    pub scratch: &'a mut Item,
    pub prompt_lines: i32,
    pub header_lines: i32,
    pub bar_needed: bool,
    pub jump_labels: &'a str,
    pub jumping: super::JumpMode,
    measure: LineMeasure,
    cache: &'a mut ListCache,
    buffer: &'a mut HighlightBuffer,
    query_len: usize,
    spaces: &'a [u8],
    jump_label: &'a mut String,
}

impl ListDraw<'_> {
    fn render_bar(&mut self, line: i32, bar_range: [i32; 2]) {
        if self.style.decorations.can_span_multi_lines() {
            let has_bar = self.print_bar(line, true, bar_range);
            self.prev_lines[line as usize].has_bar = has_bar;
        }
    }

    fn render_empty_line(&mut self, line: i32, bar_range: [i32; 2]) {
        move_to(
            self.renderer,
            self.window,
            WindowId::List,
            self.style.layout,
            self.prompt_lines,
            self.header_lines,
            line,
            0,
            true,
        );
        mark_empty_line(self.prev_lines, WindowId::List, line);
        self.render_bar(line, bar_range);
    }

    fn gutter(&mut self, current: bool, alt: bool) {
        draw_gutter(
            self.renderer,
            self.window,
            &self.style,
            self.list.raw,
            current,
            alt,
        );
    }

    fn render_gap_line(&mut self, line: i32, bar_range: [i32; 2], draw_line: bool) {
        move_to(
            self.renderer,
            self.window,
            WindowId::List,
            self.style.layout,
            self.prompt_lines,
            self.header_lines,
            line,
            0,
            false,
        );
        self.gutter(false, false);
        let deco = self.style.decorations;
        self.window
            .print(self.renderer, deco.marker_empty.as_bytes());
        let x = deco.pointer_len + deco.marker_len;
        let width = self.window.width() - x - 1;
        if let Some(label) = deco.gap_line.as_ref().filter(|_| draw_line) {
            label.draw(
                self.renderer,
                self.window,
                self.style.metrics,
                &deco.ellipsis,
                width,
            );
        } else {
            move_to(
                self.renderer,
                self.window,
                WindowId::List,
                self.style.layout,
                self.prompt_lines,
                self.header_lines,
                line,
                x,
                true,
            );
        }
        mark_other_line(self.prev_lines, WindowId::List, line);
        self.render_bar(line, bar_range);
        self.prev_lines[line as usize].width = width;
    }

    fn print_bar(&mut self, line: i32, force_redraw: bool, bar_range: [i32; 2]) -> bool {
        draw_bar(
            self.renderer,
            self.window,
            &self.style,
            line,
            self.prev_lines[line as usize].has_bar,
            force_redraw,
            bar_range,
        )
    }

    fn print_item(
        &mut self,
        result: ItemRef<'_>,
        line: i32,
        max_line: i32,
        index: usize,
        current: bool,
        bar_range: [i32; 2],
    ) -> i32 {
        let mut result = result;
        let mut merger = self.list.merger.as_ref();
        let mut matched = true;
        if self.list.raw {
            if let Some(rank) = self.list.match_map.get(&result.index()) {
                merger = &self.list.result_merger;
                result = rank.resolve(&merger.chunks);
            } else {
                matched = false;
            }
        }
        let selected = self.list.selected.contains(result.index());
        let deco = self.style.decorations;
        let theme = self.style.theme;
        let palette = self.style.palette;
        let mut alt_bg = theme.alt_bg;
        let mut alt = false;
        let mut extra_width = 0;
        let mut label = "";
        if self.jumping != super::JumpMode::Disabled {
            if let Some(&key) = self.jump_labels.as_bytes().get(index) {
                if alt_bg.is_color_defined() {
                    alt = index % 2 == 1;
                } else {
                    alt_bg = theme.dark_bg;
                    alt = index.is_multiple_of(2);
                }
                self.jump_label.clear();
                self.jump_label.push(char::from(key));
                self.jump_label.extend(std::iter::repeat_n(
                    ' ',
                    (deco.pointer_len - 1).max(0) as usize,
                ));
                label = self.jump_label;
                extra_width = i32::from(deco.pointer_len == 0);
            }
        } else {
            if current {
                label = &deco.pointer;
            }
            let selected_bg = selected && theme.selected_bg != theme.list_bg;
            alt = !selected_bg && alt_bg.is_color_defined() && index % 2 == 1;
        }
        let (num_lines, _) = self
            .cache
            .num_item_lines(result, max_line - line + 1, self.measure);
        let prev = &self.prev_lines[line as usize];
        let force_redraw = !prev.valid || prev.other || prev.first_line != line;
        if !force_redraw
            && prev.hidden == !matched
            && prev.num_lines == num_lines
            && prev.current == current
            && prev.selected == selected
            && prev.label == label
            && prev.query_len == self.query_len
            && prev.result.as_ref().is_some_and(|prev| {
                let prev = prev.as_ref();
                std::ptr::eq(prev.item, result.item) && prev.rank.points == result.rank.points
            })
        {
            self.prev_lines[line as usize].has_bar = self.print_bar(line, false, bar_range);
            return line + num_lines - 1;
        }

        let indent = deco.pointer_len + deco.marker_len;
        let max_width = self.window.width() - indent - self.style.bar_col;
        let style = &self.style;
        let raw = self.list.raw;
        let mut pre = |renderer: &mut LightRenderer, window: &mut LightWindow, marker| {
            let available = window.width() - deco.pointer_len;
            if available < 0 {
                return indent;
            }
            if label.is_empty() {
                draw_gutter(
                    renderer,
                    window,
                    style,
                    raw,
                    current,
                    !current && index % 2 == 1,
                );
            } else {
                let color = if current {
                    palette.col_current_pointer
                } else {
                    palette.col_pointer
                };
                window.cprint(renderer, color, label.as_bytes());
            }
            if available < deco.marker_len {
                return indent;
            }
            if selected {
                let marker = match marker {
                    MarkerClass::Single => &deco.marker,
                    MarkerClass::Top => &deco.marker_multi_line[0],
                    MarkerClass::Middle => &deco.marker_multi_line[1],
                    MarkerClass::Bottom => &deco.marker_multi_line[2],
                };
                let color = if current {
                    palette.col_current_marker
                } else {
                    palette.col_marker
                };
                window.cprint(renderer, color, marker.as_bytes());
            } else if current {
                window.cprint(
                    renderer,
                    palette.col_current_selected_empty,
                    deco.marker_empty.as_bytes(),
                );
            } else {
                window.print(renderer, deco.marker_empty.as_bytes());
            }
            indent
        };
        let mut retained = Some(OwnedItemRef::new(merger, result));
        let mut post = |renderer: &mut LightRenderer,
                        window: &mut LightWindow,
                        row: i32,
                        width: i32,
                        wrapped: bool,
                        force: bool,
                        lbg: ColorPair| {
            let width = width + extra_width;
            let prev = &mut self.prev_lines[row as usize];
            let sign = if wrapped { deco.wrap_sign_width } else { 0 };
            let full_bg = lbg.is_full_bg_marker();
            let new_width = if (current || selected || alt) && deco.highlight_line || full_bg {
                let color = if full_bg {
                    lbg
                } else if current {
                    palette.col_current
                } else if alt {
                    palette.col_selected.with_bg(alt_bg)
                } else {
                    palette.col_selected
                };
                let fill = max_width - width - sign;
                if fill > 0 {
                    window.cprint(renderer, color, &self.spaces[..fill as usize]);
                }
                max_width
            } else {
                let fill = (if force { max_width } else { prev.width }) - width - sign;
                if fill > 0 {
                    window.print(renderer, &self.spaces[..fill as usize]);
                }
                width + sign
            };
            let bar = draw_bar(
                renderer,
                window,
                style,
                row,
                prev.has_bar,
                force || width == 0,
                bar_range,
            );
            // Only the first row is used to identify a cached item. The other
            // rows still carry the geometry needed for mouse hit testing.
            let mut old_label = std::mem::take(&mut prev.label);
            old_label.clear();
            if row == line {
                old_label.push_str(label);
            }
            *prev = ItemLine {
                valid: true,
                first_line: line,
                num_lines,
                cy: index as i32 + self.list.offset,
                current,
                selected,
                label: old_label,
                query_len: self.query_len,
                width: new_width,
                has_bar: bar,
                result: if row == line { retained.take() } else { None },
                hidden: !matched,
                ..ItemLine::default()
            };
        };
        let (base, match_color, match_bg, nth_overlay) = if current {
            let overlay = if selected {
                theme.nth_selected_attr.merge(theme.nth_current_attr)
            } else {
                theme.nth_current_attr
            };
            let base = if selected {
                palette.col_current.with_new_attr(
                    palette
                        .col_normal
                        .attr()
                        .merge(theme.nth_selected_attr)
                        .merge(theme.nth_current_attr),
                )
            } else {
                palette.col_current
            };
            (
                base,
                palette.col_current_match,
                theme.current_match_bg,
                overlay,
            )
        } else {
            let (mut base, mut match_color, bg, overlay) = if selected {
                (
                    palette.col_selected,
                    palette.col_selected_match,
                    theme.selected_match_bg,
                    theme.nth_selected_attr,
                )
            } else {
                (
                    palette.col_normal,
                    palette.col_match,
                    theme.match_bg,
                    Attr::UNDEFINED,
                )
            };
            if alt {
                base = base.with_bg(alt_bg);
                match_color = match_color.with_bg(alt_bg);
            }
            (base, match_color, bg, overlay)
        };
        let highlights =
            match_for_display(result, self.pattern, style.nth, self.slab, self.scratch);
        let mut final_row = draw_highlighted(
            self.renderer,
            self.window,
            style,
            result,
            Some(highlights),
            base,
            match_color,
            match_bg,
            current,
            !matched,
            line,
            max_line,
            force_redraw,
            &mut pre,
            Some(&mut post),
            nth_overlay,
            self.buffer,
        );
        for gap in 0..deco.gap {
            if final_row >= max_line {
                break;
            }
            final_row += 1;
            self.render_gap_line(final_row, bar_range, gap == deco.gap - 1);
        }
        final_row
    }
}

fn draw_gutter(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    raw: bool,
    current: bool,
    alt: bool,
) {
    let palette = style.palette;
    let deco = style.decorations;
    let reverse = if raw {
        deco.gutter_raw_reverse
    } else {
        deco.gutter_reverse
    };
    let color = if current {
        palette.col_current_pointer_empty
    } else {
        match (alt, reverse) {
            (true, true) => palette.col_alt_pointer_empty,
            (false, true) => palette.col_pointer_empty,
            (true, false) => palette.col_alt_pointer_empty_char,
            (false, false) => palette.col_pointer_empty_char,
        }
    };
    let gutter = if raw {
        &deco.pointer_empty_raw
    } else {
        &deco.pointer_empty
    };
    window.cprint(renderer, color, gutter.as_bytes());
}

fn draw_bar(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    line: i32,
    had_bar: bool,
    force: bool,
    range: [i32; 2],
) -> bool {
    let has_bar = (range[0]..range[1]).contains(&line);
    let width = window.width();
    let scrollbar = &style.decorations.scrollbar;
    if (has_bar != had_bar || force) && width > 0 && !scrollbar.is_empty() {
        style
            .rows
            .move_to(renderer, window, style.layout, line, width - 1, true);
        if has_bar {
            window.cprint(renderer, style.palette.col_scrollbar, scrollbar.as_bytes());
        }
    }
    has_bar
}

impl InputState {
    pub fn update_prompt_offset(&mut self, width: i32, metrics: TextMetrics) -> (&[char], &[char]) {
        let width = (width - self.prompt.width - 1).max(1);
        let (_, min_offset) = metrics.trim_left(&self.text[..self.cx], width, 0);
        let max_offset = min_offset + (width.min(self.cx as i32) / 2) as usize;
        self.xoffset = self.xoffset.clamp(min_offset, max_offset);
        let (before, _) = metrics.trim_left(&self.text[self.xoffset..self.cx], width, 0);
        let before_len = metrics.display_width(before);
        let (after, _) = metrics.trim_right(&self.text[self.cx..], width - before_len);
        self.query_len = [before_len, metrics.display_width(after)];
        (before, after)
    }
}

impl State {
    pub fn place_cursor(&mut self) {
        if self.input.inputless {
            return;
        }
        let x = self.input.prompt.width + self.input.query_len[0];
        let prompt_lines = self.prompt_lines();
        let header_lines = self.visible_header_lines_in_list();
        let target = self.windows.input_id();
        let window = self.windows.get_mut(target);
        let x = x.min(window.width() - 1);
        if target == WindowId::Input {
            let y = if self.layout.kind == LayoutType::Reverse {
                0
            } else {
                window.height() - 1
            };
            window.move_to(&mut self.renderer, y, x);
        } else {
            move_to(
                &mut self.renderer,
                window,
                target,
                self.layout.kind,
                prompt_lines,
                header_lines,
                0,
                x,
                false,
            );
        }
    }

    fn draw_rows(&self, target: WindowId) -> DrawRows {
        DrawRows {
            target,
            prompt: self.prompt_lines(),
            header: self.visible_header_lines_in_list(),
            header_start: 0,
        }
    }

    pub fn print_prompt(&mut self) {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_prompt");
        if self.input.inputless {
            return;
        }
        let target = self.windows.input_id();
        let style = DrawStyle {
            theme: &self.theme,
            palette: &self.palette,
            decorations: &self.decorations,
            metrics: self.metrics,
            layout: self.layout.kind,
            nth: &[],
            delimiter: &self.decorations.delimiter,
            wrap_cols: 0,
            bar_col: self.bar_col(),
            rows: self.draw_rows(target),
        };
        let blocked = self.tracking.blocked || self.wait_feedback();
        let window = self.windows.get_mut(target);
        if window.height() == 0 {
            return;
        }
        let palette = &self.palette;
        print_highlighted(
            &mut self.renderer,
            window,
            &style,
            ItemRef {
                item: &self.input.prompt.item,
                rank: Default::default(),
            },
            None,
            palette.col_prompt,
            palette.col_prompt,
            ColorAttr::new(),
            false,
            false,
            0,
            0,
            true,
            &mut |_, _, _| 1,
            None,
            Attr::UNDEFINED,
        );
        mark_other_line(&mut self.list_cache.prev_lines, target, 0);
        let width = window.width();
        let color = if self.input.paused {
            palette.col_disabled
        } else if blocked {
            palette.col_input.with_attr(Attr::DIM)
        } else {
            palette.col_input
        };
        let has_ghost = !self.input.ghost.is_empty();
        let (before, after) = self.input.update_prompt_offset(width, self.metrics);
        if before.is_empty() && after.is_empty() && has_ghost {
            let max_width = (width - self.input.prompt.width - 1).max(1);
            let ghost: Vec<_> = self.input.ghost.chars().collect();
            let (ghost, _) = self.metrics.trim_right(&ghost, max_width);
            let ghost: String = ghost.iter().collect();
            window.cprint(&mut self.renderer, palette.col_ghost, ghost.as_bytes());
        } else {
            let mut text: String = before.iter().collect();
            window.cprint(&mut self.renderer, color, text.as_bytes());
            text.clear();
            text.extend(after);
            window.cprint(&mut self.renderer, color, text.as_bytes());
        }
    }

    fn info_message(&self) -> Vec<u8> {
        use std::fmt::Write;
        if let Some(failed) = &self.info.failed
            && self.info.count == 0
        {
            let mut message = b"[Command failed: ".to_vec();
            message.extend_from_slice(failed.as_encoded_bytes());
            message.push(b']');
            return message;
        }
        let found = self.list.result_merger.len();
        let mut output = format!("{found}/{}", found.max(self.info.count));
        if self.selection.multi > 0 {
            if self.selection.multi == crate::constants::MAX_MULTI as usize {
                write!(output, " ({})", self.list.selected.len()).unwrap();
            } else {
                write!(
                    output,
                    " ({}/{})",
                    self.list.selected.len(),
                    self.selection.multi
                )
                .unwrap();
            }
        }
        if self.search.toggle_sort {
            output.push_str(if self.search.sort { " +S" } else { " -S" });
        }
        let track = self.tracking.track;
        if track.global() || track.current() {
            output.push_str(if track.global() { " +T" } else { " +t" });
            if self.tracking.blocked {
                output.push('*');
            }
        }
        if self.wait_feedback() {
            output.push_str(" (..)");
        }
        if (1..100).contains(&self.info.progress) {
            write!(output, " ({}%)", self.info.progress).unwrap();
        }
        output.into_bytes()
    }

    fn print_info_impl(&mut self, output: &[u8], transformed: bool) {
        let target = self.windows.input_id();
        let rows = self.draw_rows(target);
        let layout = self.layout.kind;
        let separator_len = self.separator_length(Some(self.previews.primary().active_opts()));
        let renderer = &mut self.renderer;
        let window = self.windows.get_mut(target);
        let metrics = self.metrics;
        let palette = &self.palette;
        let width = window.width();
        let height = window.height();
        let prev = &mut self.list_cache.prev_lines;
        let mut move_row = |renderer: &mut LightRenderer, window: &mut LightWindow, y, x, clear| {
            if !(0..height).contains(&y) {
                return false;
            }
            rows.move_to(renderer, window, layout, y, x, clear);
            mark_other_line(prev, target, y);
            true
        };
        let spinner_width = self.info.spinner_width;
        let spaces = vec![b' '; width.max(spinner_width) as usize];
        let print_separator =
            |renderer: &mut LightRenderer, window: &mut LightWindow, len: i32, pad| {
                if let Some(separator) = self
                    .decorations
                    .separator
                    .as_ref()
                    .filter(|_| separator_len > 0)
                {
                    separator.draw(renderer, window, metrics, &self.decorations.ellipsis, len);
                    window.print(renderer, b" ");
                } else if pad {
                    window.print(renderer, &spaces[..(len + 1).max(0) as usize]);
                }
            };
        let style = self.info.style;
        if style == InfoStyle::Hidden {
            if separator_len > 0 && move_row(renderer, window, 1, 0, false) {
                print_separator(renderer, window, width - 1, false);
            }
            return;
        }

        let output_printer = transformed
            .then(|| ansi_label_printer(output, palette.col_info, false, metrics))
            .flatten();
        let mut output_len = if transformed {
            output_printer.as_ref().map_or(0, |out| out.width)
        } else {
            output.len() as i32
        };
        let print_output = |renderer: &mut LightRenderer, window: &mut LightWindow, max_width| {
            if let Some(printer) = &output_printer {
                printer.draw(
                    renderer,
                    window,
                    metrics,
                    &self.decorations.ellipsis,
                    max_width,
                );
            } else {
                window.cprint(
                    renderer,
                    palette.col_info,
                    &metrics.trim_message(output, max_width),
                );
            }
        };
        let spinner_len = if spinner_width > 0 {
            spinner_width + 1
        } else {
            0
        };
        let print_spinner = |renderer: &mut LightRenderer, window: &mut LightWindow| {
            if self.info.reading {
                let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
                let frame = now.as_nanos() / crate::constants::SPINNER_DURATION.as_nanos();
                let index = (frame % self.info.spinner.len() as u128) as usize;
                window.cprint(
                    renderer,
                    palette.col_spinner,
                    self.info.spinner[index].as_bytes(),
                );
            } else {
                window.print(renderer, &spaces[..spinner_width as usize]);
            }
        };
        let prefix = &self.info.prefix;
        let prefix_width = string_width_with(prefix, metrics.ambiguous);
        let print_prefix = |renderer: &mut LightRenderer, window: &mut LightWindow, pos: i32| {
            let max_width = width - pos;
            let trimmed;
            let text = if prefix_width > max_width {
                let runes: Vec<_> = prefix.chars().collect();
                trimmed = metrics
                    .trim_right(&runes, max_width)
                    .0
                    .iter()
                    .collect::<String>();
                &trimmed
            } else {
                prefix
            };
            let color = if self.info.reading {
                palette.col_spinner
            } else {
                palette.col_prompt
            };
            window.cprint(renderer, color, text.as_bytes());
            pos + prefix_width.min(max_width)
        };
        let shift = self.input.query_len.iter().sum::<i32>() + 1;
        let shift = if shift == 1 && !self.input.ghost.is_empty() {
            string_width_with(&self.input.ghost, metrics.ambiguous)
        } else {
            shift
        };
        let mut pos;
        match style {
            InfoStyle::Hidden => unreachable!(),
            InfoStyle::Default => {
                if !move_row(renderer, window, 1, 0, separator_len == 0) {
                    return;
                }
                if spinner_len > 0 {
                    print_spinner(renderer, window);
                    window.print(renderer, b" ");
                }
                pos = spinner_len;
            }
            InfoStyle::Right => {
                if !move_row(renderer, window, 1, 0, false) {
                    return;
                }
                let spinning = self.info.reading && spinner_len > 0;
                let max_width = width - 1 - if spinning { spinner_len } else { 0 };
                let trimmed = output_printer
                    .is_none()
                    .then(|| metrics.trim_message(output, max_width));
                let fill = width
                    - trimmed
                        .as_ref()
                        .map_or(output_len, |text| text.len() as i32)
                    - 2;
                if spinning {
                    if fill >= spinner_len {
                        print_separator(renderer, window, fill - spinner_len, true);
                    }
                    print_spinner(renderer, window);
                    window.print(renderer, b" ");
                } else if fill >= 0 {
                    print_separator(renderer, window, fill, true);
                }
                if let Some(text) = trimmed {
                    window.cprint(renderer, palette.col_info, &text);
                } else {
                    print_output(renderer, window, max_width - 1);
                }
                if fill >= 0 {
                    window.print(renderer, b" ");
                }
                return;
            }
            InfoStyle::Inline => {
                pos = self.input.prompt.width + shift;
                move_row(renderer, window, 0, pos, separator_len == 0);
                pos = print_prefix(renderer, window, pos);
            }
            InfoStyle::InlineRight => {
                pos = self.input.prompt.width + shift;
                move_row(renderer, window, 0, pos, false);
                let prefix_len = if prefix.is_empty() {
                    spinner_len
                } else {
                    prefix_width
                };
                let right = pos.max(width - output_len - prefix_len - 1);
                window.print(renderer, &spaces[..(right - pos) as usize]);
                pos = right;
                if !prefix.is_empty() {
                    move_row(renderer, window, 0, pos, separator_len == 0);
                    pos = print_prefix(renderer, window, pos);
                } else if spinner_len > 0 && pos + spinner_width <= width {
                    print_spinner(renderer, window);
                    pos += spinner_width;
                    if pos < width - 1 {
                        window.print(renderer, b" ");
                        pos += 1;
                    }
                }
            }
        }
        let max_width = width - pos - 1;
        print_output(renderer, window, max_width);
        if style == InfoStyle::Inline
            && self.info.reading
            && spinner_len > 0
            && output_len + spinner_width < max_width
        {
            window.print(renderer, b" ");
            print_spinner(renderer, window);
            output_len += spinner_len;
        }
        if style == InfoStyle::InlineRight {
            if separator_len > 0 && move_row(renderer, window, 1, 0, false) {
                print_separator(renderer, window, width - 1, false);
            }
            return;
        }
        let fill = max_width - output_len - 1;
        if fill > 0 {
            window.cprint(renderer, palette.col_separator, b" ");
            print_separator(renderer, window, fill, false);
        }
    }

    pub fn print_header(&mut self, delimiter: &Delimiter) {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_header");
        if !self.sections.header_visible {
            return;
        }
        let (separate_lines, lines_shape) = self.measure_layout().determine_header_lines_shape();
        let header_shape = self.borders.header;
        if header_shape != BorderShape::Inline || self.windows.header.is_some() {
            let target = if self.windows.header.is_some() {
                WindowId::Header
            } else {
                WindowId::List
            };
            self.draw_header(delimiter, target, header_shape, true, !separate_lines);
        }
        if separate_lines
            && (lines_shape != BorderShape::Inline || self.windows.header_lines.is_some())
        {
            let target = if self.windows.header_lines.is_some() {
                WindowId::HeaderLines
            } else {
                WindowId::List
            };
            self.draw_header(delimiter, target, lines_shape, false, true);
        }
    }

    fn draw_header(
        &mut self,
        delimiter: &Delimiter,
        target: WindowId,
        shape: BorderShape,
        static_header: bool,
        item_header: bool,
    ) {
        let lines = if static_header {
            self.sections.header0.as_slice()
        } else {
            &[]
        };
        let items = if item_header {
            self.sections.header.as_slice()
        } else {
            &[]
        };
        let mut rows = self.draw_rows(target);
        let indent = if target == WindowId::List {
            if !self.sections.header_first {
                rows.header_start = rows.prompt;
            }
            self.decorations.pointer_len + self.decorations.marker_len
        } else {
            self.header_indent(shape)
        };
        let style = DrawStyle {
            theme: &self.theme,
            palette: &self.palette,
            decorations: &self.decorations,
            metrics: self.metrics,
            layout: self.layout.kind,
            nth: &[],
            delimiter,
            wrap_cols: 0,
            bar_col: self.bar_col(),
            rows,
        };
        let window = self.windows.get_mut(target);
        print_header_impl(
            &mut self.renderer,
            window,
            &style,
            target,
            shape,
            lines,
            items,
            indent,
        );
        if target == WindowId::List {
            let end = (rows.header_start + (lines.len() + items.len()) as i32).min(window.height());
            for row in rows.header_start..end {
                mark_other_line(&mut self.list_cache.prev_lines, target, row);
            }
        }
    }

    pub fn print_footer(&mut self, delimiter: &Delimiter) {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_footer");
        if self.sections.footer.is_empty() {
            return;
        }
        let target = WindowId::Footer;
        let indent = self.header_indent(self.borders.footer);
        let style = DrawStyle {
            theme: &self.theme,
            palette: &self.palette,
            decorations: &self.decorations,
            metrics: self.metrics,
            layout: self.layout.kind,
            nth: &[],
            delimiter,
            wrap_cols: 0,
            bar_col: self.bar_col(),
            rows: self.draw_rows(target),
        };
        let window = self.windows.get_mut(target);
        draw_section(
            &mut self.renderer,
            window,
            &style,
            &self.sections.footer,
            &[],
            indent,
            self.palette.col_footer,
            true,
        );
    }

    pub fn header_indent(&self, border_shape: BorderShape) -> i32 {
        self.header_indent_impl(
            self.decorations.pointer_len + self.decorations.marker_len,
            border_shape,
        )
    }

    pub fn header_indent_impl(&self, base: i32, border_shape: BorderShape) -> i32 {
        let list_left = self.borders.list.has_left();
        let width = 1 + self.borders.width;
        let indent = base + i32::from(list_left) * width;
        if border_shape.has_left() || border_shape == BorderShape::Inline && list_left {
            (indent - width).max(0)
        } else {
            indent
        }
    }

    pub fn print_list(&mut self, delimiter: &Delimiter) {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_list");
        let held = self.list_held();
        if held {
            let Some(last) = &mut self.last_list else {
                return;
            };
            std::mem::swap(last, &mut self.list);
        }
        self.constrain();
        let (bar_length, bar_start) = self.get_scrollbar();
        self.last_list_height = self.max_items();
        let rows = self.draw_rows(WindowId::List);
        let start = rows.prompt + rows.header;
        let max_line = start + self.last_list_height - 1;
        let bar_range = [start + bar_start, start + bar_start + bar_length];
        let measure = self.line_measure();
        let style = DrawStyle {
            theme: &self.theme,
            palette: &self.palette,
            decorations: &self.decorations,
            metrics: self.metrics,
            layout: self.layout.kind,
            nth: &self.search.nth_current,
            delimiter,
            wrap_cols: measure.wrap_cols,
            bar_col: self.bar_col(),
            rows,
        };
        let window = self.windows.get_mut(WindowId::List);
        let mut buffers = std::mem::take(&mut self.list_cache.draw);
        buffers.spaces.resize(window.width().max(0) as usize, b' ');
        let mut prev_lines = std::mem::take(&mut self.list_cache.prev_lines);
        if prev_lines.len() < window.height().max(0) as usize {
            prev_lines.resize_with(window.height() as usize, ItemLine::default);
        }
        let mut draw = ListDraw {
            renderer: &mut self.renderer,
            window,
            style,
            list: &self.list,
            prev_lines: &mut prev_lines,
            pattern: self.list.display_pattern.as_deref(),
            slab: &mut self.search.slab,
            scratch: &mut self.search.match_scratch,
            prompt_lines: rows.prompt,
            header_lines: rows.header,
            bar_needed: bar_length > 0,
            jump_labels: &self.binding.jump_labels,
            jumping: self.binding.jumping,
            measure,
            cache: &mut self.list_cache,
            buffer: &mut buffers.highlights,
            query_len: self.input.text.len(),
            spaces: &buffers.spaces,
            jump_label: &mut buffers.jump_label,
        };
        let mut index = 0;
        let mut line = start;
        while line <= max_line {
            let position = index + self.list.offset as usize;
            if let Some(item) = self.list.merger.get(position) {
                line = draw.print_item(
                    item,
                    line,
                    max_line,
                    index,
                    position as i32 == self.list.cy,
                    bar_range,
                );
            } else if !draw.prev_lines[line as usize].empty {
                draw.render_empty_line(line, bar_range);
            }
            line += 1;
            index += 1;
        }
        self.list_cache.prev_lines = prev_lines;
        self.list_cache.draw = buffers;
        if held {
            std::mem::swap(self.last_list.as_mut().unwrap(), &mut self.list);
            self.clear_num_lines_cache();
        } else if let Some(last) = &mut self.last_list {
            // Cursor-only redraws do not need to copy the match and selection maps.
            if Arc::ptr_eq(&last.merger, &self.list.merger)
                && Arc::ptr_eq(&last.result_merger, &self.list.result_merger)
                && last.raw == self.list.raw
                && self.list_cache.snapshot_version == self.selection.version
            {
                last.cy = self.list.cy;
                last.offset = self.list.offset;
                last.display_pattern.clone_from(&self.list.display_pattern);
            } else {
                last.clone_from(&self.list);
            }
        } else {
            self.last_list = Some(self.list.clone());
        }
        if !held {
            self.list_cache.snapshot_version = self.selection.version;
        }
    }

    pub fn flush(&mut self) {
        self.place_cursor();
        if !self.suppress {
            // LightRenderer flushes output; it does not inspect the windows.
            self.renderer.refresh_windows(&[]);
        }
    }
}

impl LockedState<'_> {
    pub fn print_info(&mut self) {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("render_info");
        if self.input.inputless {
            return;
        }
        let window = self.windows.get(self.windows.input_id());
        if window.width() <= 1 || window.height() == 0 {
            return;
        }
        if self.info.style == crate::options::InfoStyle::Hidden {
            self.print_info_impl(b"", false);
        } else {
            let message = self.info_message();
            if self.info.command.is_empty() {
                self.print_info_impl(&message, false);
            } else {
                let command = self.info.command.clone();
                let output =
                    self.execute_command(&command, false, true, true, true, Some(&message));
                self.print_info_impl(&output, true);
            }
        }
    }

    pub fn print_all(&mut self, screen_cleared: bool) {
        let config = &self.shared.config;
        let delimiter = &config.delimiter;
        self.resize_windows(config, None, screen_cleared);
        self.print_list(delimiter);
        self.print_prompt();
        self.print_info();
        self.print_header(delimiter);
        self.print_footer(delimiter);
        let context = self.preview_context(self.shared.config.tmux);
        self.print_previews(context);
    }
}
