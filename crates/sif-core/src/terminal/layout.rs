#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;

use std::borrow::Borrow;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex, OnceLock};

use sif_tui::{
    Attr, BorderShape, ColorPair, HeightFn, LightRenderer, LightWindow, Palette, Renderer,
    SectionEdge, Window, WindowType, make_border_style,
};
use sif_util::util::{constrain, repeat_to_fill_with, string_width_with, truncate_with};

use crate::ansi::extract_color;
use crate::options::{
    HeightSpec, InfoStyle, LabelOpts, LayoutType, Options, PreviewOpts, SizeSpec, WindowPosition,
};

use super::preview::{PaneId, PreviewVariant};
use crate::result::{ColorOffset, color_offsets};

use super::preview_render::ScrollPlaceholders;
use super::render::{TextMetrics, decode_runes, print_colored_string};
use super::{Config, State, Terminal};

const MIN_WIDTH: i32 = 4;
const MIN_HEIGHT: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowId {
    List,
    Input,
    Header,
    HeaderLines,
    Footer,
}

#[derive(Default)]
pub(super) struct Windows {
    pub outer_border: Option<LightWindow>,
    pub list: Option<LightWindow>,
    pub list_border: Option<LightWindow>,
    pub input: Option<LightWindow>,
    pub input_border: Option<LightWindow>,
    pub header: Option<LightWindow>,
    pub header_border: Option<LightWindow>,
    pub header_lines: Option<LightWindow>,
    pub header_lines_border: Option<LightWindow>,
    pub footer: Option<LightWindow>,
    pub footer_border: Option<LightWindow>,
}

impl Windows {
    pub fn get(&self, id: WindowId) -> &LightWindow {
        self.content(id).as_ref().expect("window has been laid out")
    }

    pub fn get_mut(&mut self, id: WindowId) -> &mut LightWindow {
        self.content_mut(id)
            .as_mut()
            .expect("window has been laid out")
    }

    fn content(&self, id: WindowId) -> &Option<LightWindow> {
        match id {
            WindowId::List => &self.list,
            WindowId::Input => &self.input,
            WindowId::Header => &self.header,
            WindowId::HeaderLines => &self.header_lines,
            WindowId::Footer => &self.footer,
        }
    }

    fn content_mut(&mut self, id: WindowId) -> &mut Option<LightWindow> {
        match id {
            WindowId::List => &mut self.list,
            WindowId::Input => &mut self.input,
            WindowId::Header => &mut self.header,
            WindowId::HeaderLines => &mut self.header_lines,
            WindowId::Footer => &mut self.footer,
        }
    }

    pub fn input_id(&self) -> WindowId {
        if self.input.is_some() {
            WindowId::Input
        } else {
            WindowId::List
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Borders {
    pub outer: BorderShape,
    pub list: BorderShape,
    pub input: BorderShape,
    pub header: BorderShape,
    pub header_lines: BorderShape,
    pub footer: BorderShape,
    pub width: i32,
}

impl Borders {
    pub fn new(opts: &Options, fullscreen: bool, metrics: TextMetrics) -> Self {
        use BorderShape::{Bottom, Inline, Line, None, Top};
        let inline_supported =
            opts.list_border_shape.has_top() && opts.list_border_shape.has_bottom();
        let resolve = |shape, edge| match shape {
            Inline if !inline_supported => edge,
            Line => edge,
            shape => shape,
        };
        Self {
            outer: match opts.border_shape {
                Line if fullscreen => None,
                Line => Top,
                shape => shape,
            },
            list: opts.list_border_shape,
            input: resolve_input_border_shape(opts.layout, opts.input_border_shape),
            header: resolve(
                opts.header_border_shape,
                if opts.layout == LayoutType::Reverse {
                    Bottom
                } else {
                    Top
                },
            ),
            header_lines: resolve(
                opts.header_lines_shape,
                if opts.layout == LayoutType::Default {
                    Top
                } else {
                    Bottom
                },
            ),
            footer: resolve(
                opts.footer_border_shape,
                if opts.layout == LayoutType::Reverse {
                    Top
                } else {
                    Bottom
                },
            ),
            width: if opts.unicode {
                string_width_with("│", metrics.ambiguous)
            } else {
                1
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct LayoutState {
    pub kind: LayoutType,
    pub margin: [SizeSpec; 4],
    pub padding: [SizeSpec; 4],
    pub unicode: bool,
    pub fullscreen: bool,
    pub zoomed: bool,
    pub area_lines: i32,
    pub area_columns: i32,
    pub list_row_reserved: bool,
}

impl LayoutState {
    pub fn new(opts: &Options) -> Self {
        Self {
            kind: opts.layout,
            margin: opts.margin,
            padding: opts.padding,
            unicode: opts.unicode,
            fullscreen: !opts.height.auto
                && (opts.height.size == 0.0 || opts.height.percent && opts.height.size == 100.0),
            zoomed: false,
            area_lines: 0,
            area_columns: 0,
            list_row_reserved: false,
        }
    }
}

/// Inputs of the layout calculations, also copied for the adaptive-height
/// callback (which cannot borrow the renderer or the state).
pub(super) struct LayoutMeasure<P> {
    pub layout: LayoutState,
    pub borders: Borders,
    pub primary: P,
    pub has_previewer: bool,
    pub inputless: bool,
    pub info_style: InfoStyle,
    pub separator_auto: bool,
    pub separator_len: i32,
    pub scrollbar: bool,
    pub header_visible: bool,
    pub header_first: bool,
    pub header_lines: i32,
    pub header0_lines: i32,
    pub footer_lines: i32,
    pub needs_list_row: bool,
}

pub(super) struct Labels {
    pub outer: BorderLabel,
    pub list: BorderLabel,
    pub input: BorderLabel,
    pub header: BorderLabel,
    pub footer: BorderLabel,
}

impl Labels {
    pub fn new(opts: &Options, palette: &Palette, metrics: TextMetrics) -> Self {
        let make = |opts: &LabelOpts, color| BorderLabel::new(opts.clone(), color, metrics);
        Self {
            outer: make(&opts.border_label, palette.col_border_label),
            list: make(&opts.list_label, palette.col_list_label),
            input: make(&opts.input_label, palette.col_input_label),
            header: make(&opts.header_label, palette.col_header_label),
            footer: make(&opts.footer_label, palette.col_footer_label),
        }
    }
}

pub(super) struct BorderLabel {
    pub opts: LabelOpts,
    pub printer: Option<LabelPrinter>,
}

impl BorderLabel {
    pub fn new(opts: LabelOpts, color: ColorPair, metrics: TextMetrics) -> Self {
        let printer = ansi_label_printer(opts.label.as_bytes(), color, false, metrics);
        Self { opts, printer }
    }
}

pub(super) struct LabelPrinter {
    pub text: Vec<u8>,
    pub runes: Vec<char>,
    offsets: Option<Arc<[crate::AnsiOffset]>>,
    colors: OnceLock<Vec<ColorOffset>>,
    pub color: ColorPair,
    pub fill: bool,
    pub width: i32,
    pub plain: bool,
}

pub(super) fn ansi_label_printer(
    text: &[u8],
    color: ColorPair,
    fill: bool,
    metrics: TextMetrics,
) -> Option<LabelPrinter> {
    let text = text.split(|&b| b == b'\n').next().unwrap_or_default();
    let (text, offsets, _) = extract_color(text, None, None);
    let plain = offsets.is_empty() && !text.contains(&b'\t');
    let width = if plain {
        string_width_with(&text, metrics.ambiguous)
    } else {
        metrics.display_width_with_prefix(&text, 0)
    };
    (width > 0).then(|| LabelPrinter {
        runes: decode_runes(&text),
        text: text.into_owned(),
        offsets: (!offsets.is_empty()).then(|| offsets.into()),
        colors: OnceLock::new(),
        color,
        fill,
        width,
        plain,
    })
}

impl LabelPrinter {
    pub fn draw(
        &self,
        renderer: &mut LightRenderer,
        window: &mut LightWindow,
        metrics: TextMetrics,
        ellipsis: &str,
        limit: i32,
    ) {
        if self.plain {
            if self.width > limit {
                let (ellipsis, width) = if self.fill {
                    (Vec::new(), 0)
                } else {
                    truncate_with(ellipsis, limit, metrics.ambiguous)
                };
                let (runes, _) = metrics.trim_right(&self.runes, limit - width);
                let text: String = runes.iter().copied().chain(ellipsis).collect();
                window.cprint(renderer, self.color, text.as_bytes());
            } else if self.fill {
                let decoded;
                let text = match std::str::from_utf8(&self.text) {
                    Ok(text) => text,
                    Err(_) => {
                        decoded = self.runes.iter().collect::<String>();
                        &decoded
                    }
                };
                let text = repeat_to_fill_with(text, self.width, limit, metrics.ambiguous);
                window.cprint(renderer, self.color, text.as_bytes());
            } else {
                window.cprint(renderer, self.color, &self.text);
            }
            return;
        }

        let offsets = self.colors.get_or_init(|| {
            let item = crate::Item {
                colors: self.offsets.clone(),
                ..crate::Item::default()
            };
            color_offsets(
                &item,
                &[],
                &[],
                renderer.theme(),
                self.color,
                self.color,
                Attr::UNDEFINED,
                Attr::UNDEFINED,
                Attr::UNDEFINED,
                false,
            )
        });
        let mut remaining = limit;
        while remaining > 0 {
            let runes = if self.width > remaining {
                metrics.trim_right(&self.runes, remaining).0
            } else {
                &self.runes
            };
            print_colored_string(renderer, window, runes, offsets, self.color, 0, metrics);
            if !self.fill {
                break;
            }
            remaining -= self.width;
        }
    }
}

pub(super) fn border_lines(shape: BorderShape) -> i32 {
    i32::from(shape.has_top()) + i32::from(shape.has_bottom())
}

pub(super) fn border_columns(shape: BorderShape, border_width: i32) -> i32 {
    (1 + border_width) * (i32::from(shape.has_left()) + i32::from(shape.has_right()))
}

pub(super) fn resolve_input_border_shape(layout: LayoutType, shape: BorderShape) -> BorderShape {
    match shape {
        BorderShape::Line if layout == LayoutType::Reverse => BorderShape::Bottom,
        BorderShape::Line => BorderShape::Top,
        _ => shape,
    }
}

pub(super) fn input_border_faces_list(layout: LayoutType, shape: BorderShape) -> bool {
    let shape = resolve_input_border_shape(layout, shape);
    if layout == LayoutType::Reverse {
        shape.has_bottom()
    } else {
        shape.has_top()
    }
}

fn no_separator_for(style: InfoStyle, separator: bool) -> bool {
    match style {
        InfoStyle::Inline => true,
        InfoStyle::Hidden | InfoStyle::InlineRight => !separator,
        InfoStyle::Default | InfoStyle::Right => false,
    }
}

pub(super) fn evaluate_height(height: HeightSpec, min_height: i32, term_height: i32) -> i32 {
    if height.percent {
        let size = if height.inverse {
            100.0 - height.size
        } else {
            height.size
        };
        ((size * f64::from(term_height) / 100.0) as i32).max(min_height)
    } else if height.inverse {
        (f64::from(term_height) - height.size) as i32
    } else {
        height.size as i32
    }
}

pub(super) fn initial_height_fn(
    opts: &Options,
    primary_previewer: bool,
    fullscreen: bool,
) -> HeightFn {
    if fullscreen {
        return Box::new(|height| height);
    }
    let (height, min_height) = (opts.height, opts.min_height);
    let mut effective_min = MIN_HEIGHT + border_lines(opts.border_shape);
    if primary_previewer && opts.preview.above_or_below() {
        effective_min += 1 + border_lines(opts.preview.border(opts.layout));
    }
    let sep = opts.separator.as_ref().map_or_else(
        || !input_border_faces_list(opts.layout, opts.input_border_shape),
        |separator| !separator.is_empty(),
    );
    if opts.inputless || no_separator_for(opts.info_style, sep) {
        effective_min -= 1;
    }
    Box::new(move |limit| limit.min(evaluate_height(height, min_height, limit).max(effective_min)))
}

pub(super) fn calculate_size(base: i32, size: SizeSpec, occupied: i32, min_size: i32) -> i32 {
    let max_size = (base - occupied).max(min_size);
    let size = if size.percent {
        (f64::from(base) * 0.01 * size.size) as i32
    } else {
        (size.size as i32).saturating_add(min_size - 1)
    };
    constrain(size, min_size, max_size)
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LayoutSize {
    pub margin: [i32; 4],
    pub padding: [i32; 4],
    pub width: i32,
    pub height: i32,
    pub min_list_height: i32,
    pub min_preview_height: i32,
}

impl<P: Borrow<PreviewOpts>> LayoutMeasure<P> {
    pub fn primary_opts(&self) -> &PreviewOpts {
        self.primary.borrow()
    }
    fn visible_header_lines(&self) -> i32 {
        if self.header_visible {
            self.header0_lines.saturating_add(self.header_lines)
        } else {
            0
        }
    }

    fn extra_lines(&self, active: Option<&PreviewOpts>) -> i32 {
        // Inline sections reserve one divider even though they have no border lines.
        let section_lines = |shape| match shape {
            BorderShape::Inline => 1,
            shape => border_lines(shape),
        };
        let mut extra = self.input_height(active) + border_lines(self.borders.list);
        if self.header_visible {
            if self.has_header_window() {
                extra += section_lines(self.borders.header);
            }
            extra = extra.saturating_add(self.visible_header_lines());
            let (has_header_lines, shape) = self.determine_header_lines_shape();
            if has_header_lines {
                extra = extra.saturating_add(section_lines(shape));
            }
        }
        if self.footer_lines > 0 {
            extra = extra.saturating_add(
                section_lines(self.borders.footer).saturating_add(self.footer_lines),
            );
        }
        extra
    }

    pub fn adaptive_height(&self, width: i32, items: i32, limit: i32) -> i32 {
        let height_for = |opts: Option<&PreviewOpts>| {
            // Use the initial item count for the content and the margins so
            // that a redraw after a reload cannot change the adaptive height.
            let layout = self.fit_layout(width, limit, opts, self.input_height(opts), items > 0);
            let mut height = items.saturating_add(self.extra_lines(opts));
            if let Some(opts) = opts.filter(|opts| opts.size.size > 0.0) {
                let border = border_lines(opts.border(self.layout.kind));
                if !opts.above_or_below() {
                    height = height.max(1 + border);
                } else if opts.size.percent {
                    let scaled = f64::from(height) * 100.0 / (100.0 - opts.size.size);
                    height = height.saturating_add(1 + border).max(scaled as i32);
                } else {
                    height = height
                        .saturating_add(opts.size.size as i32)
                        .saturating_add(border);
                }
            }
            limit.min(height.saturating_add(limit - layout.height))
        };

        let primary = self.primary_opts();
        if !self.has_previewer || primary.command.is_empty() || !primary.visible() {
            return height_for(None);
        }
        let height = height_for(Some(primary));
        let uses_primary = |h| self.window_layout(width, h, true).0 == PreviewVariant::Main;
        let Some(alternative) = primary.alternative.as_deref() else {
            return height;
        };
        if uses_primary(height) {
            return height;
        }
        let alternative = height_for(Some(alternative));
        if alternative > height && primary.above_or_below() && uses_primary(alternative) {
            // Growing to fit the alternative can reactivate the primary.
            // Stop at the first height where the primary layout applies.
            let (mut low, mut high) = (height, alternative);
            while low < high {
                let mid = low + (high - low) / 2;
                if uses_primary(mid) {
                    high = mid;
                } else {
                    low = mid + 1;
                }
            }
            return low;
        }
        alternative
    }

    pub fn separator_length(&self, active: Option<&PreviewOpts>) -> i32 {
        if self.separator_auto && self.separated_by_border(active) {
            0
        } else {
            self.separator_len
        }
    }

    pub fn separated_by_border(&self, active: Option<&PreviewOpts>) -> bool {
        if input_border_faces_list(self.layout.kind, self.borders.input) {
            return true;
        }
        let primary = self.primary_opts();
        let mut variants = std::iter::successors(Some(primary), |opts| opts.alternative.as_deref());
        if self.has_previewer
            && variants
                .clone()
                .any(|opts| opts.position == WindowPosition::Next)
        {
            // An action can still show a one-off preview without a command.
            if primary.command.is_empty() {
                return false;
            }
            // Only rely on a border common to every layout. Keep counting
            // the old separator border when testing the threshold, but not
            // when drawing the hidden layout itself.
            return variants.all(|opts| {
                let hidden = opts.hidden
                    && (!opts.was_separator || active.is_some_and(|a| std::ptr::eq(a, opts)));
                opts.position == WindowPosition::Next
                    && !hidden
                    && opts.size.size != 0.0
                    && self.border_facing_input(opts.border(self.layout.kind))
            });
        }
        let (has_header_lines, header_lines_shape) = self.determine_header_lines_shape();
        let has_header = self.has_header_window();
        // With no previewer, only the primary position can split the input
        // into its own window.
        if !(primary.position == WindowPosition::Next
            || self.borders.input.visible()
            || has_header
            || has_header_lines)
        {
            return false;
        }
        // Empty header windows occupy no space. Inline headers are inside
        // the list border, so they are handled by the later branches.
        if has_header
            && self.visible_header_lines() > 0
            && !self.header_first
            && self.borders.header != BorderShape::Inline
        {
            return self.border_facing_input(self.borders.header);
        }
        if has_header_lines
            && self.layout.kind != LayoutType::ReverseList
            && (has_header || !self.header_first)
        {
            return self.border_facing_input(header_lines_shape);
        }
        self.border_facing_input(self.borders.list)
    }

    pub fn border_facing_input(&self, shape: BorderShape) -> bool {
        shape == BorderShape::Inline
            || if self.layout.kind == LayoutType::Reverse {
                shape.has_top()
            } else {
                shape.has_bottom()
            }
    }

    pub fn min_preview_size(&self, opts: &PreviewOpts) -> (i32, i32) {
        let border = opts.border(self.layout.kind);
        let bar = matches!(opts.position, WindowPosition::Left | WindowPosition::Right)
            && self.scrollbar
            && !border.has_right();
        (
            1 + border_columns(border, self.borders.width) + i32::from(bar),
            1 + border_lines(border),
        )
    }

    pub fn input_height(&self, active: Option<&PreviewOpts>) -> i32 {
        if self.inputless {
            0
        } else {
            2 + border_lines(self.borders.input)
                - i32::from(no_separator_for(
                    self.info_style,
                    self.separator_length(active) > 0,
                ))
        }
    }

    pub fn compute_preview_size(
        &self,
        opts: &PreviewOpts,
        size: SizeSpec,
        layout: LayoutSize,
    ) -> (i32, i32) {
        if opts.above_or_below() {
            return (
                calculate_size(
                    layout.height,
                    size,
                    layout.min_list_height,
                    layout.min_preview_height,
                ),
                layout.min_preview_height,
            );
        }
        let (minimum, _) = self.min_preview_size(opts);
        let min_list_width = MIN_WIDTH
            + 2 * i32::from(self.borders.list.has_left())
            + i32::from(self.borders.list.has_right());
        (
            calculate_size(layout.width, size, min_list_width, minimum),
            minimum,
        )
    }

    pub fn fit_layout(
        &self,
        screen_width: i32,
        screen_height: i32,
        preview: Option<&PreviewOpts>,
        input_height: i32,
        reserve_list_row: bool,
    ) -> LayoutSize {
        // Top, right, bottom, left. Percentages are relative to the screen,
        // not the area remaining after subtracting borders or padding.
        let resolve = |specs: [SizeSpec; 4]| {
            std::array::from_fn(|i| {
                let dimension = if i % 2 == 0 {
                    screen_height
                } else {
                    screen_width
                };
                if specs[i].percent {
                    (f64::from(dimension) * specs[i].size * 0.01) as i128
                } else {
                    specs[i].size as i64 as i128
                }
            })
        };
        let mut margin: [i128; 4] = resolve(self.layout.margin);
        let mut padding: [i128; 4] = resolve(self.layout.padding);
        let side = 1 + self.borders.width;
        let fixed = match self.borders.outer {
            BorderShape::Horizontal => [1, 0, 1, 0],
            BorderShape::Vertical => [0, side, 0, side],
            BorderShape::Top => [1, 0, 0, 0],
            BorderShape::Right => [0, side, 0, 0],
            BorderShape::Bottom => [0, 0, 1, 0],
            BorderShape::Left => [0, 0, 0, side],
            BorderShape::Rounded
            | BorderShape::Sharp
            | BorderShape::Bold
            | BorderShape::Block
            | BorderShape::ThinBlock
            | BorderShape::Double
            | BorderShape::Dashed => [1, side, 1, side],
            _ => [0; 4],
        };
        let mut adjust = |first: usize, maximum: i32, minimum: i32| {
            let second = first + 2;
            // Only the user-specified space can shrink; the outer border is fixed.
            let desired = i128::from((maximum - minimum - fixed[first] - fixed[second]).max(0));
            let total = margin[first] + margin[second] + padding[first] + padding[second];
            for i in [first, second] {
                if total > desired {
                    padding[i] = desired * padding[i] / total;
                    margin[i] = desired * margin[i] / total;
                }
                margin[i] += i128::from(fixed[i]);
            }
        };

        let mut min_area_width = MIN_WIDTH;
        let (mut min_preview_height, mut side_preview_height) = (0, 0);
        if let Some(opts) = preview.filter(|opts| opts.size.size > 0.0) {
            let (width, height) = self.min_preview_size(opts);
            if opts.above_or_below() {
                min_preview_height = height;
                min_area_width = min_area_width.max(width);
            } else {
                side_preview_height = height;
                min_area_width += width;
            }
        }
        let mut list_height =
            input_height + border_lines(self.borders.list) + i32::from(reserve_list_row);
        // Only shrink the margins and preview for an embedded header that
        // fits alongside the smallest preview and fixed outer border.
        if !self.has_header_window() && !self.has_header_lines_window() {
            let header = self.visible_header_lines();
            if header <= screen_height - fixed[0] - fixed[2] - list_height - min_preview_height {
                list_height += header;
            }
        }
        adjust(1, screen_width, min_area_width);
        adjust(
            0,
            screen_height,
            side_preview_height.max(list_height + min_preview_height),
        );
        let margin = margin.map(|n| n as i32);
        let padding = padding.map(|n| n as i32);
        LayoutSize {
            margin,
            padding,
            width: screen_width - margin[1] - margin[3] - padding[1] - padding[3],
            height: screen_height - margin[0] - margin[2] - padding[0] - padding[2],
            min_list_height: list_height,
            min_preview_height,
        }
    }

    pub fn window_layout(
        &self,
        width: i32,
        height: i32,
        with_preview: bool,
    ) -> (PreviewVariant, LayoutSize) {
        let mut opts = self.primary_opts();
        let mut variant = PreviewVariant::Main;
        if let Some(alternative) = opts
            .alternative
            .as_deref()
            .filter(|_| with_preview && opts.size.size > 0.0)
        {
            // Test the configured size, independent of dragging, hiding the
            // preview, or freeing the reserved result row on empty input.
            let layout = self.fit_layout(width, height, Some(opts), self.input_height(None), true);
            if self.compute_preview_size(opts, opts.size, layout).0 < opts.threshold {
                opts = alternative;
                variant = PreviewVariant::Alternative;
            } else if !opts.hidden && self.needs_list_row {
                return (variant, layout);
            }
        }
        let preview = (with_preview && !opts.hidden).then_some(opts);
        (
            variant,
            self.fit_layout(
                width,
                height,
                preview,
                self.input_height(Some(opts)),
                self.needs_list_row,
            ),
        )
    }

    pub fn has_header_window(&self) -> bool {
        if !self.header_visible {
            return false;
        }
        if self.has_header_lines_window() {
            return self.header0_lines > 0;
        }
        if self.borders.header.visible() || self.header_first {
            return self.visible_header_lines() > 0;
        }
        self.borders.input.visible()
    }

    pub fn has_header_lines_window(&self) -> bool {
        self.determine_header_lines_shape().0
    }

    pub fn determine_header_lines_shape(&self) -> (bool, BorderShape) {
        use BorderShape::{None, Phantom, Undefined};
        if !self.header_visible || self.header_lines == 0 {
            return (false, None);
        }
        if self.borders.header_lines != Undefined {
            return (true, self.borders.header_lines);
        }
        let shape = match (self.header0_lines, self.borders.header) {
            (0, shape) if shape != None => shape,
            _ => Phantom,
        };
        if self.layout.kind == LayoutType::ReverseList {
            return (true, shape);
        }
        if self.header0_lines == 0 {
            // Use the header window instead, unless --header-first needs a
            // separate borderless window.
            if self.header_first && shape == Phantom {
                return (true, shape);
            }
            return (false, self.borders.header);
        }
        if self.header_first {
            return (true, shape);
        }
        (false, None)
    }
}

#[derive(Clone, Copy)]
pub(super) enum InlineRole {
    Header,
    HeaderLines,
    Footer,
}

struct InlineSlot {
    role: InlineRole,
    window_type: WindowType,
    content_lines: i32,
}

impl State {
    pub fn measure_layout(&self) -> LayoutMeasure<&PreviewOpts> {
        LayoutMeasure {
            layout: self.layout,
            borders: self.borders,
            primary: &self.previews.primary().opts,
            has_previewer: self.previews.primary().has_previewer(),
            inputless: self.input.inputless,
            info_style: self.info.style,
            separator_auto: self.decorations.separator_auto,
            separator_len: self
                .decorations
                .separator
                .as_ref()
                .map_or(0, |label| label.width),
            scrollbar: !self.decorations.scrollbar.is_empty(),
            header_visible: self.sections.header_visible,
            header_first: self.sections.header_first,
            header_lines: self.sections.header_lines as i32,
            header0_lines: self.sections.header0.len() as i32,
            footer_lines: self.sections.footer.len() as i32,
            needs_list_row: self.needs_list_row(),
        }
    }

    fn copy_layout(&self) -> LayoutMeasure<PreviewOpts> {
        let LayoutMeasure {
            layout,
            borders,
            primary,
            has_previewer,
            inputless,
            info_style,
            separator_auto,
            separator_len,
            scrollbar,
            header_visible,
            header_first,
            header_lines,
            header0_lines,
            footer_lines,
            needs_list_row,
        } = self.measure_layout();
        LayoutMeasure {
            layout,
            borders,
            primary: primary.clone(),
            has_previewer,
            inputless,
            info_style,
            separator_auto,
            separator_len,
            scrollbar,
            header_visible,
            header_first,
            header_lines,
            header0_lines,
            footer_lines,
            needs_list_row,
        }
    }

    pub fn adaptive_height_fn(&mut self, tty: &File, items: i32) -> io::Result<HeightFn> {
        let tty = tty.try_clone()?;
        let width = self.renderer.max_x();
        let measure = Arc::new(Mutex::new(self.copy_layout()));
        self.adaptive_layout = Some(Arc::clone(&measure));
        Ok(Box::new(move |limit| {
            let width =
                sif_tui::light_unix::size(tty.as_raw_fd()).map_or(width, |size| size.columns);
            measure.lock().unwrap().adaptive_height(width, items, limit)
        }))
    }

    /// Let the adaptive height follow changes of the header, the footer and the other sections
    /// since the last time the renderer measured the terminal.
    pub fn update_adaptive_layout(&self) {
        if let Some(measure) = &self.adaptive_layout {
            *measure.lock().unwrap() = self.copy_layout();
        }
    }

    pub fn visible_header_lines(&self) -> i32 {
        self.measure_layout().visible_header_lines()
    }

    pub fn visible_header_lines_in_list(&self) -> i32 {
        if self.windows.header.is_some() || self.windows.header_lines.is_some() {
            0
        } else {
            self.visible_header_lines()
        }
    }

    pub fn visible_input_lines_in_list(&self) -> i32 {
        if self.windows.input.is_some() || self.input.inputless {
            0
        } else if self.no_separator_line() {
            1
        } else {
            2
        }
    }

    pub fn no_separator_line(&self) -> bool {
        self.input.inputless
            || no_separator_for(
                self.info.style,
                self.separator_length(Some(self.previews.primary().active_opts())) > 0,
            )
    }

    pub fn separator_length(&self, active: Option<&PreviewOpts>) -> i32 {
        self.measure_layout().separator_length(active)
    }

    pub fn needs_list_row(&self) -> bool {
        self.info.reading || self.info.count > 0
    }

    pub fn force_rerender_list(&mut self) {
        self.list_cache.prev_lines.fill(Default::default());
    }

    fn inline_meta_for(&self, role: InlineRole) -> (bool, WindowType, bool) {
        match role {
            InlineRole::Header => (
                self.layout.kind == LayoutType::Reverse,
                WindowType::Header,
                false,
            ),
            InlineRole::HeaderLines => (
                self.layout.kind != LayoutType::Default,
                WindowType::Header,
                true,
            ),
            InlineRole::Footer => (
                self.layout.kind != LayoutType::Reverse,
                WindowType::Footer,
                self.layout.kind != LayoutType::ReverseList,
            ),
        }
    }

    fn place_inline_section(&mut self, window: LightWindow, role: InlineRole) {
        let slot = match role {
            InlineRole::Header => &mut self.windows.header,
            InlineRole::HeaderLines => &mut self.windows.header_lines,
            InlineRole::Footer => &mut self.windows.footer,
        };
        *slot = Some(window);
    }

    fn place_inline_stack(&mut self, slots: &[InlineSlot], start_row: i32, on_top: bool) {
        let border_top = self.windows.list_border.as_ref().unwrap().top();
        let list = self.windows.get(WindowId::List);
        let (left, width) = (list.left(), list.width());
        let no_border = make_border_style(BorderShape::None, self.layout.unicode);
        let mut cursor = start_row;
        for (index, slot) in slots.iter().enumerate() {
            let lines = slot.content_lines;
            let top = if on_top { cursor } else { cursor - lines + 1 };
            // Keep a zero-height window for an inline section with no room.
            let window = self.renderer.new_window(
                top,
                left,
                width,
                lines,
                slot.window_type,
                no_border,
                true,
            );
            self.place_inline_section(window, slot.role);
            if lines == 0 {
                continue;
            }
            let section_top = top - border_top;
            let edge = match (index, on_top) {
                (0, true) => SectionEdge::Top,
                (0, false) => SectionEdge::Bottom,
                _ => SectionEdge::None,
            };
            let border = self.windows.list_border.as_mut().unwrap();
            border.paint_section_frame(
                &mut self.renderer,
                section_top,
                section_top + lines - 1,
                slot.window_type,
                edge,
            );
            let separator = if on_top {
                section_top + lines
            } else {
                section_top - 1
            };
            // Use the glyph on the inner side so block edges bond with the list.
            border.draw_h_separator(&mut self.renderer, separator, slot.window_type, on_top);
            let label = match slot.role {
                InlineRole::Header => Some(&self.labels.header),
                InlineRole::Footer => Some(&self.labels.footer),
                InlineRole::HeaderLines => None,
            };
            if let Some(label) = label {
                print_label_at(
                    &mut self.renderer,
                    border,
                    label,
                    self.metrics,
                    &self.decorations.ellipsis,
                    separator,
                );
            }
            cursor += if on_top { lines + 1 } else { -(lines + 1) };
        }
    }

    pub fn resize_windows(
        &mut self,
        config: &Config,
        changing: Option<PaneId>,
        redraw_border: bool,
    ) {
        self.clear_num_lines_cache();
        let screen_height = self.renderer.max_y();
        let screen_width = self.renderer.max_x();
        let need_preview = self.need_preview_window();
        let primary = self.previews.primary();
        let (mut variant, mut layout) = self.measure_layout().window_layout(
            screen_width,
            screen_height,
            need_preview || primary.forced,
        );
        if primary.forced && primary.opts_for(variant).hidden {
            if changing == Some(PaneId::Primary) {
                // Only a one-off preview action can override hidden.
                self.previews[PaneId::Primary].forced = false;
                if !need_preview {
                    (variant, layout) =
                        self.measure_layout()
                            .window_layout(screen_width, screen_height, false);
                }
            } else {
                let primary = &mut self.previews[PaneId::Primary];
                let opts = match variant {
                    PreviewVariant::Main => &mut primary.opts,
                    PreviewVariant::Alternative => primary.opts.alternative.as_deref_mut().unwrap(),
                };
                if variant == PreviewVariant::Alternative {
                    opts.restore_hidden = true;
                }
                // Revealing a 'next' preview can replace the separator and
                // change both the threshold and the effective margins.
                opts.hidden = false;
                (variant, layout) =
                    self.measure_layout()
                        .window_layout(screen_width, screen_height, true);
            }
        }

        let mut redraw_border = redraw_border;
        let unicode = self.layout.unicode;
        let no_border = make_border_style(BorderShape::None, unicode);
        if !redraw_border
            && self.windows.list.is_some()
            && (layout.width != self.layout.area_columns || layout.height != self.layout.area_lines)
        {
            // Erase the old frame, including rows now outside the border.
            self.renderer
                .new_window(
                    0,
                    0,
                    screen_width,
                    screen_height,
                    WindowType::Base,
                    no_border,
                    false,
                )
                .erase(&mut self.renderer);
            redraw_border = true;
        }
        self.list_cache.prev_lines = vec![Default::default(); screen_height.max(1) as usize];
        self.last_list_height = -1;
        self.windows = Windows {
            outer_border: if redraw_border {
                None
            } else {
                self.windows.outer_border.take()
            },
            ..Windows::default()
        };
        for pane in self.previews.iter_mut() {
            pane.border = None;
            pane.window = None;
            pane.rendered.version = 0;
        }

        let Borders {
            outer,
            list,
            input,
            header,
            footer,
            width: bw,
            ..
        } = self.borders;
        let side = 1 + bw;
        let [top, right, bottom, left] = layout.margin;
        if self.windows.outer_border.is_none() && outer.visible() {
            self.windows.outer_border = Some(self.renderer.new_window(
                top - i32::from(outer.has_top()),
                left - side * i32::from(outer.has_left()),
                screen_width - right - left + border_columns(outer, bw),
                screen_height - top - bottom + border_lines(outer),
                WindowType::Base,
                make_border_style(outer, unicode),
                true,
            ));
        }
        let top = top + layout.padding[0];
        let left = left + layout.padding[3];
        let (mut width, height) = (layout.width, layout.height);
        self.layout.area_lines = height;
        self.layout.area_columns = width;

        let measure = self.measure_layout();
        let opts = self.previews.primary().opts_for(variant);
        let position = opts.position;
        let kind = self.layout.kind;
        let header_first = self.sections.header_first;
        let visible_header = measure.visible_header_lines();
        let has_header = measure.has_header_window();
        let has_footer = measure.footer_lines > 0;
        let (has_header_lines, header_lines_shape) = measure.determine_header_lines_shape();
        let has_input = !measure.inputless
            && (input.visible()
                || has_header
                || has_header_lines
                || position == WindowPosition::Next);
        let input_height = if has_input {
            constrain(measure.input_height(Some(opts)), 0, height)
        } else {
            0
        };
        let mut shift = if kind == LayoutType::Reverse {
            input_height
        } else {
            0
        };
        let mut shrink = input_height;
        let mut available = height - layout.min_list_height - layout.min_preview_height;
        let mut inline_top = Vec::new();
        let mut inline_bottom = Vec::new();
        let mut add_inline = |available: &mut i32, lines, role| {
            let (on_top, window_type, inner) = self.inline_meta_for(role);
            // A section needs at least one content row and its divider.
            let content_lines = if *available < 2 {
                0
            } else {
                let lines = constrain(lines, 1, *available - 1);
                *available -= lines + 1;
                lines
            };
            let slot = InlineSlot {
                role,
                window_type,
                content_lines,
            };
            let target = if on_top {
                &mut inline_top
            } else {
                &mut inline_bottom
            };
            if inner {
                target.push(slot);
            } else {
                target.insert(0, slot);
            }
        };
        let mut header_height = 0;
        if has_header {
            let lines = if has_header_lines {
                measure.header0_lines
            } else {
                visible_header
            };
            if header == BorderShape::Inline {
                add_inline(&mut available, lines, InlineRole::Header);
            } else {
                header_height = constrain(border_lines(header).saturating_add(lines), 0, available);
                shrink += header_height;
                if kind == LayoutType::Reverse {
                    shift += header_height;
                }
                available -= header_height;
            }
        }
        let mut header_lines_height = 0;
        if has_header_lines {
            if header_lines_shape == BorderShape::Inline {
                add_inline(
                    &mut available,
                    measure.header_lines,
                    InlineRole::HeaderLines,
                );
            } else {
                header_lines_height = constrain(
                    border_lines(header_lines_shape).saturating_add(measure.header_lines),
                    0,
                    available,
                );
                shrink += header_lines_height;
                if kind != LayoutType::Default {
                    shift += header_lines_height;
                }
                available -= header_lines_height;
            }
        }
        let mut footer_height = 0;
        if has_footer {
            if footer == BorderShape::Inline {
                add_inline(&mut available, measure.footer_lines, InlineRole::Footer);
            } else {
                footer_height = constrain(
                    border_lines(footer).saturating_add(measure.footer_lines),
                    0,
                    available,
                );
                shrink += footer_height;
                if kind != LayoutType::Reverse {
                    shift += footer_height;
                }
                available -= footer_height;
            }
        }
        let inline_lines = |slots: &[InlineSlot]| {
            slots
                .iter()
                .filter(|slot| slot.content_lines > 0)
                .map(|slot| slot.content_lines + 1)
                .sum::<i32>()
        };
        let (inline_top_lines, inline_bottom_lines) =
            (inline_lines(&inline_top), inline_lines(&inline_bottom));

        // The list uses a one-column allowance on its right for the scrollbar.
        let has_list_border = list.visible();
        let list_left = 2 * i32::from(list.has_left());
        let mut inner_width = width - list_left - i32::from(list.has_right());
        let mut stick_right = outer.has_right()
            && !list.has_right()
            && !input.has_right()
            && (!self.sections.header_visible || !header.has_right() || visible_header == 0);
        let separate_header = has_header && header != BorderShape::Inline;
        let separate_header_lines = has_header_lines && header_lines_shape != BorderShape::Inline;
        // With 'next', the input moves past the preview band while the list
        // has the same geometry as an up/down preview of that size.
        let input_top = |top, bottom, next_size| {
            if (separate_header || separate_header_lines) && header_first {
                let between = if has_header && has_header_lines {
                    header_lines_height
                } else {
                    0
                };
                return match kind {
                    LayoutType::Default => bottom + next_size + between,
                    LayoutType::Reverse => top - input_height - next_size - between,
                    LayoutType::ReverseList => bottom + next_size,
                };
            }
            match kind {
                LayoutType::Default => bottom + header_height + header_lines_height + next_size,
                LayoutType::Reverse => top - shrink + footer_height - next_size,
                LayoutType::ReverseList => bottom + header_height + next_size,
            }
        };

        let (mut list_y, mut list_x, mut list_width, mut list_height) = (top, left, width, height);
        let (mut next_size, mut left_gap) = (0, 0);
        let mut preview_geometry = None;
        let primary = self.previews.primary();
        if (need_preview || primary.forced) && opts.size.size > 0.0 && !opts.hidden {
            let size = if opts.drag_size > 0 {
                SizeSpec {
                    size: f64::from(opts.drag_size),
                    percent: false,
                }
            } else {
                opts.size
            };
            let (mut span, minimum) = measure.compute_preview_size(opts, size, layout);
            let preview_border = opts.border(kind);
            if opts.above_or_below() {
                stick_right &= !preview_border.has_right();
                span = constrain(span, minimum, minimum + available);
            }
            match position {
                WindowPosition::Left => {
                    stick_right = outer.has_right() && !has_list_border;
                    list_x += span;
                    list_width -= span;
                    inner_width -= span;
                    left_gap = i32::from(!has_list_border);
                    preview_geometry = Some((top, left, span, height));
                }
                WindowPosition::Right => {
                    stick_right = outer.has_right() && !preview_border.has_right();
                    list_width -= span;
                    inner_width -= span;
                    preview_geometry = Some((
                        top,
                        left + width - span + i32::from(stick_right),
                        span,
                        height,
                    ));
                }
                WindowPosition::Up | WindowPosition::Down | WindowPosition::Next => {
                    if position == WindowPosition::Up
                        || position == WindowPosition::Next && kind == LayoutType::Reverse
                    {
                        list_y += span;
                    }
                    list_height -= span;
                    let mut preview_y = if position == WindowPosition::Up {
                        top
                    } else {
                        top + height - span
                    };
                    if position == WindowPosition::Next {
                        next_size = span;
                        let border_top = list_y + shift;
                        let border_bottom = border_top + list_height - shrink;
                        // Without a list frame there are no inline sections or border rows.
                        let y = input_top(border_top, border_bottom.max(border_top), span);
                        preview_y = if kind == LayoutType::Reverse {
                            y + input_height
                        } else {
                            y - span
                        };
                    }
                    preview_geometry =
                        Some((preview_y, left, width + i32::from(stick_right), span));
                }
                WindowPosition::Center => (),
            }
        }
        let reserve_row = measure.needs_list_row;
        self.layout.list_row_reserved = reserve_row;
        if stick_right {
            inner_width += 1;
            if !matches!(
                (position, preview_geometry),
                (WindowPosition::Left, Some(_))
            ) {
                width += 1;
                list_width += 1;
            }
        }
        let list_window = |r: &mut LightRenderer| {
            r.new_window(
                list_y + shift + i32::from(list.has_top()) + inline_top_lines,
                list_x + list_left + left_gap,
                inner_width - left_gap,
                list_height - shrink - border_lines(list) - inline_top_lines - inline_bottom_lines,
                WindowType::List,
                no_border,
                true,
            )
        };
        let border_window = |r: &mut LightRenderer| {
            has_list_border.then(|| {
                r.new_window(
                    list_y + shift,
                    list_x,
                    list_width,
                    list_height - shrink,
                    WindowType::List,
                    make_border_style(list, unicode),
                    false,
                )
            })
        };
        if matches!(
            (position, preview_geometry),
            (WindowPosition::Left, Some(_))
        ) {
            self.windows.list = Some(list_window(&mut self.renderer));
            self.windows.list_border = border_window(&mut self.renderer);
        } else {
            self.windows.list_border = border_window(&mut self.renderer);
            self.windows.list = Some(list_window(&mut self.renderer));
        }

        let previous_variant = self.previews.primary().active_variant;
        self.previews[PaneId::Primary].active_variant = variant;
        if let Some((y, x, w, h)) = preview_geometry {
            self.create_preview_windows(y, x, w, h);
        }
        self.update_preview_activity(config, changing, previous_variant);
        if outer.has_right() && !stick_right && height > 0 {
            // A previous scrollbar may have used this column before the padding.
            self.renderer
                .new_window(
                    top,
                    left + width,
                    1,
                    height,
                    WindowType::Base,
                    no_border,
                    false,
                )
                .erase(&mut self.renderer);
        }

        let window = self.windows.get(WindowId::List);
        let list_top = window.top();
        let list_bottom = list_top + window.height();
        if has_list_border {
            self.place_inline_stack(&inline_top, list_top - inline_top_lines, true);
            self.place_inline_stack(&inline_bottom, list_bottom + inline_bottom_lines - 1, false);
        }
        if self.decorations.scrollbar.is_empty() {
            let window = self.windows.get_mut(WindowId::List);
            for y in 0..window.height() {
                window.move_to(&mut self.renderer, y, window.width() - 1);
                window.print(&mut self.renderer, b" ");
            }
        }

        let frame = self
            .windows
            .list_border
            .as_ref()
            .unwrap_or_else(|| self.windows.get(WindowId::List));
        let (y, x, w) = (frame.top(), frame.left(), frame.width());
        let end = y + frame.height();
        if has_input {
            let indent = side * i32::from(!input.has_left() && list.has_left());
            let btop = input_top(y, end, next_size);
            let (border, content) = self.create_section_windows(
                btop,
                x,
                w,
                input_height,
                WindowType::Input,
                input,
                indent,
            );
            (self.windows.input_border, self.windows.input) = (Some(border), Some(content));
        }
        if separate_header {
            let btop = if header_first {
                match kind {
                    LayoutType::Reverse => y - shrink + footer_height - next_size,
                    LayoutType::ReverseList => end + input_height + next_size,
                    LayoutType::Default => end + input_height + header_lines_height + next_size,
                }
            } else {
                match kind {
                    LayoutType::Reverse => y - header_height - header_lines_height,
                    LayoutType::ReverseList => end,
                    LayoutType::Default => end + header_lines_height,
                }
            };
            let (border, content) = self.create_section_windows(
                btop,
                x,
                w,
                header_height,
                WindowType::Header,
                header,
                0,
            );
            (self.windows.header_border, self.windows.header) = (Some(border), Some(content));
        }
        if separate_header_lines {
            let btop = if header_first && self.sections.header0.is_empty() {
                match kind {
                    LayoutType::Default => end + input_height + next_size,
                    LayoutType::Reverse => y - header_lines_height - input_height - next_size,
                    LayoutType::ReverseList => y - header_lines_height,
                }
            } else if kind == LayoutType::Default {
                end
            } else {
                y - header_lines_height
            };
            let (border, content) = self.create_section_windows(
                btop,
                x,
                w,
                header_lines_height,
                WindowType::Header,
                header_lines_shape,
                0,
            );
            (self.windows.header_lines_border, self.windows.header_lines) =
                (Some(border), Some(content));
        }
        if has_footer && footer != BorderShape::Inline {
            let btop = match kind {
                LayoutType::Reverse => end,
                LayoutType::ReverseList => y - footer_height - header_lines_height,
                LayoutType::Default => y - footer_height,
            };
            let (border, content) = self.create_section_windows(
                btop,
                x,
                w,
                footer_height,
                WindowType::Footer,
                footer,
                0,
            );
            (self.windows.footer_border, self.windows.footer) = (Some(border), Some(content));
        }

        // Clear the column beside a left preview using each section's background.
        if self.previews.primary().has_preview_window()
            && position == WindowPosition::Left
            && !has_list_border
        {
            for window in [
                &mut self.windows.list,
                &mut self.windows.header_border,
                &mut self.windows.header_lines_border,
                &mut self.windows.footer_border,
                &mut self.windows.input_border,
            ]
            .into_iter()
            .flatten()
            {
                for y in 0..window.height() {
                    window.move_to(&mut self.renderer, y, -1);
                    window.print(&mut self.renderer, b" ");
                }
            }
        }
        // A list label on an edge owned by an inline section uses the section's background.
        let adjacent = if self.labels.list.opts.bottom {
            &inline_bottom
        } else {
            &inline_top
        };
        let custom_label = adjacent.first().map(|slot| {
            let bg = self.palette.border_color(slot.window_type).bg();
            let color = self
                .palette
                .col_list_label
                .with_bg(sif_tui::ColorAttr::plain(bg));
            BorderLabel::new(self.labels.list.opts.clone(), color, self.metrics)
        });
        let ellipsis = &self.decorations.ellipsis;
        print_label(
            &mut self.renderer,
            self.windows.list_border.as_mut(),
            custom_label.as_ref().unwrap_or(&self.labels.list),
            self.metrics,
            ellipsis,
            list,
            false,
        );
        print_label(
            &mut self.renderer,
            self.windows.outer_border.as_mut(),
            &self.labels.outer,
            self.metrics,
            ellipsis,
            outer,
            false,
        );
        self.print_preview_labels(false);
        for (border, label, shape) in [
            (&mut self.windows.input_border, &self.labels.input, input),
            (&mut self.windows.header_border, &self.labels.header, header),
            (&mut self.windows.footer_border, &self.labels.footer, footer),
        ] {
            print_label(
                &mut self.renderer,
                border.as_mut(),
                label,
                self.metrics,
                &self.decorations.ellipsis,
                shape,
                false,
            );
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "section rectangle, style and alignment"
    )]
    fn create_section_windows(
        &mut self,
        top: i32,
        left: i32,
        width: i32,
        height: i32,
        window_type: WindowType,
        shape: BorderShape,
        indent: i32,
    ) -> (LightWindow, LightWindow) {
        let unicode = self.layout.unicode;
        let border = self.renderer.new_window(
            top,
            left,
            width,
            height,
            window_type,
            make_border_style(shape, unicode),
            true,
        );
        let no_border = make_border_style(BorderShape::None, unicode);
        let y = border.top() + i32::from(shape.has_top());
        let x = border.left() + indent + (self.borders.width + 1) * i32::from(shape.has_left());
        let w = border.width() - border_columns(shape, self.borders.width) - indent
            + i32::from(shape.has_right());
        let w = w.min(self.windows.get(WindowId::List).width() + self.header_indent_impl(0, shape));
        let h = border.height() - border_lines(shape);
        // Alignment can leave columns outside the content; erase stale text.
        if h > 0 {
            if indent > 0 {
                self.renderer
                    .new_window(y, border.left(), indent, h, window_type, no_border, false)
                    .erase(&mut self.renderer);
            }
            let gap = border.left() + border.width() - (x + w);
            if gap > 0 && !shape.has_right() {
                self.renderer
                    .new_window(y, x + w, gap, h, window_type, no_border, false)
                    .erase(&mut self.renderer);
            }
        }
        let content = self
            .renderer
            .new_window(y, x, w, h, window_type, no_border, true);
        (border, content)
    }

    // The pane targeted by change-preview-window applies its own scroll settings.
    fn update_preview_activity(
        &mut self,
        config: &Config,
        changing: Option<PaneId>,
        previous: PreviewVariant,
    ) {
        let context = self.preview_context(config.tmux);
        let placeholders = ScrollPlaceholders {
            config,
            last_action: &self.binding.last_action,
            prompt: &self.input.prompt_string,
        };
        let (primary, secondary) = self.previews.split_mut();
        let scroll_settings = |opts: &PreviewOpts| PreviewOpts {
            follow: opts.follow,
            scroll: opts.scroll.clone(),
            ..PreviewOpts::default()
        };
        let was_active = primary.active;
        primary.active = primary.should_run();
        if was_active && !primary.active {
            primary.discard();
        } else if was_active && changing != Some(PaneId::Primary) {
            let previous = scroll_settings(primary.opts_for(previous));
            primary.update_preview_scroll(context, placeholders, &previous, false);
        }
        if let Some(second) = secondary {
            let was_active = second.active;
            second.active = primary.has_preview_window() && second.should_run();
            if !second.active {
                second.forced = false;
                if was_active {
                    second.discard();
                }
            } else if !was_active {
                second.list_version = -1;
            } else if changing != Some(PaneId::Secondary) {
                let previous = scroll_settings(second.active_opts());
                second.update_preview_scroll(context, placeholders, &previous, false);
            }
        }
    }
}

impl Terminal {
    pub fn max_fit_and_pad(&self) -> (i32, i32) {
        let state = self.0.state.lock().unwrap();
        let screen_height = state.renderer.max_y();
        let measure = state.measure_layout();
        let (variant, layout) = measure.window_layout(
            state.renderer.max_x(),
            screen_height,
            state.need_preview_window(),
        );
        let opts = state.previews.primary().opts_for(variant);
        (
            layout.height - measure.extra_lines(Some(opts)),
            screen_height - layout.height,
        )
    }
}

pub(super) fn print_label_at(
    renderer: &mut LightRenderer,
    window: &mut LightWindow,
    label: &BorderLabel,
    metrics: TextMetrics,
    ellipsis: &str,
    row: i32,
) {
    let Some(printer) = &label.printer else {
        return;
    };
    if window.height() == 0 {
        return;
    }
    let width = window.width();
    let col = match label.opts.column {
        0 => (width - printer.width) / 2,
        n if n < 0 => width + n + 1 - printer.width,
        n => (n - 1).min(width - printer.width),
    }
    .max(0);
    window.move_to(renderer, row, col);
    printer.draw(renderer, window, metrics, ellipsis, width);
}

pub(super) fn print_label(
    renderer: &mut LightRenderer,
    window: Option<&mut LightWindow>,
    label: &BorderLabel,
    metrics: TextMetrics,
    ellipsis: &str,
    border_shape: BorderShape,
    redraw_border: bool,
) {
    let Some(window) = window else {
        return;
    };
    if window.height() == 0
        || border_shape == BorderShape::Undefined
        || !(border_shape.has_top() || border_shape.has_bottom())
    {
        return;
    }
    if redraw_border {
        window.draw_h_border(renderer);
    }
    let row = if !border_shape.has_top() || label.opts.bottom && border_shape.has_bottom() {
        window.height() - 1
    } else {
        0
    };
    print_label_at(renderer, window, label, metrics, ellipsis, row);
}
