use sif_tui::{
    Attr, BorderShape, ColorAttr, ColorPair, ColorTheme, LightRenderer, LightWindow, Palette,
    Renderer, Window,
};
use sif_util::slab::Slab;
use sif_util::util::{runes_width_with, string_width_with, strings_width_with};
use sif_util::width::{AmbiguousWidth, graphemes};

use crate::ansi::extract_color;
use crate::options::{LayoutType, Options};
use crate::pattern::Pattern;
use crate::result::{ColorOffset, Offset};
use crate::{Delimiter, Item, ItemRef, Range, Token};

use super::layout::{LabelPrinter, WindowId, ansi_label_printer};
use super::list::{ItemLine, ListState};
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
        todo!("trimLeft")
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
                width += w;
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
            gap: opts.gap,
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
        item.text.lines(
            self.multi_line,
            at_most,
            wrap_cols,
            self.wrap_sign_width,
            metrics.tabstop,
            self.wrap_word,
        )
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
    scratch: &mut Item,
) -> HighlightMatch {
    let Some(pattern) = pattern else {
        return HighlightMatch {
            offsets: Vec::new(),
            positions: None,
            nth_tokens: Vec::new(),
        };
    };
    *scratch = item.uncached_copy();
    let matched = pattern.match_item(scratch, true, slab);
    let nth_tokens = if pattern.options.nth == nth && !nth.is_empty() {
        pattern.transform_input(scratch)
    } else {
        Vec::new()
    };
    *scratch = Item::default();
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
    todo!("printColoredString")
}

type PreTask<'a> = dyn FnMut(&mut LightRenderer, &mut LightWindow, MarkerClass) -> i32 + 'a;
type PostTask<'a> =
    dyn FnMut(&mut LightRenderer, &mut LightWindow, i32, i32, bool, bool, ColorPair) + 'a;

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
    todo!("printHighlighted")
}

pub(super) fn print_header_impl(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    style: &DrawStyle<'_>,
    target: WindowId,
    shape: BorderShape,
    lines1: &[String],
    lines2: &[Item],
    indent: i32,
) {
    todo!("printHeaderImpl")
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
        let palette = self.style.palette;
        let deco = self.style.decorations;
        let raw = self.list.raw;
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
        self.window.cprint(self.renderer, color, gutter.as_bytes());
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
        let has_bar = (bar_range[0]..bar_range[1]).contains(&line);
        let width = self.window.width();
        let scrollbar = &self.style.decorations.scrollbar;
        if (has_bar != self.prev_lines[line as usize].has_bar || force_redraw)
            && width > 0
            && !scrollbar.is_empty()
        {
            move_to(
                self.renderer,
                self.window,
                WindowId::List,
                self.style.layout,
                self.prompt_lines,
                self.header_lines,
                line,
                width - 1,
                true,
            );
            if has_bar {
                self.window.cprint(
                    self.renderer,
                    self.style.palette.col_scrollbar,
                    scrollbar.as_bytes(),
                );
            }
        }
        has_bar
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
        todo!("printItem")
    }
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

    pub fn print_prompt(&mut self) {
        todo!("printPrompt")
    }

    fn info_message(&self) -> String {
        use std::fmt::Write;
        if let Some(failed) = &self.info.failed
            && self.info.count == 0
        {
            return format!("[Command failed: {failed}]");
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
        output
    }

    fn print_info_impl(&mut self, output: &[u8], transformed: bool) {
        todo!("printInfoImpl")
    }

    pub fn print_header(&mut self, delimiter: &Delimiter) {
        todo!("printHeader")
    }

    pub fn print_footer(&mut self, delimiter: &Delimiter) {
        todo!("printFooter")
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
        todo!("printList")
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
                self.print_info_impl(message.as_bytes(), false);
            } else {
                let command = self.info.command.clone();
                let output = self.execute_command(
                    &command,
                    false,
                    true,
                    true,
                    true,
                    Some(message.as_bytes()),
                );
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
