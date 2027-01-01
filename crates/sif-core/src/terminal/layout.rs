use std::borrow::Borrow;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::sync::{Arc, OnceLock};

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

/// Stable inputs used by layout calculations, also snapshotted once for the
/// adaptive-height callback (which cannot borrow the renderer or the state).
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
        size.size as i32 + min_size - 1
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
            self.header0_lines + self.header_lines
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
            extra += self.visible_header_lines();
            let (has_header_lines, shape) = self.determine_header_lines_shape();
            if has_header_lines {
                extra += section_lines(shape);
            }
        }
        if self.footer_lines > 0 {
            extra += section_lines(self.borders.footer) + self.footer_lines;
        }
        extra
    }

    pub fn adaptive_height(&self, width: i32, items: i32, limit: i32) -> i32 {
        let height_for = |opts: Option<&PreviewOpts>| {
            // Use the initial item count for the content and the margins so
            // that a redraw after a reload cannot change the adaptive height.
            let layout = self.fit_layout(width, limit, opts, self.input_height(opts), items > 0);
            let mut height = items + self.extra_lines(opts);
            if let Some(opts) = opts.filter(|opts| opts.size.size > 0.0) {
                let border = border_lines(opts.border(self.layout.kind));
                if !opts.above_or_below() {
                    height = height.max(1 + border);
                } else if opts.size.percent {
                    let scaled = f64::from(height) * 100.0 / (100.0 - opts.size.size);
                    // Go's integer conversion of +Inf at 100% does not
                    // increase the height; the minimum preview band wins.
                    height = (height + 1 + border).max(if scaled.is_finite() {
                        scaled as i32
                    } else {
                        i32::MIN
                    });
                } else {
                    height += opts.size.size as i32 + border;
                }
            }
            limit.min(height + (limit - layout.height))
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
                    (f64::from(dimension) * specs[i].size * 0.01) as i32
                } else {
                    specs[i].size as i32
                }
            })
        };
        let mut margin = resolve(self.layout.margin);
        let mut padding = resolve(self.layout.padding);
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
            let desired = (maximum - minimum - fixed[first] - fixed[second]).max(0);
            let total = margin[first] + margin[second] + padding[first] + padding[second];
            for i in [first, second] {
                if total > desired {
                    padding[i] = desired * padding[i] / total;
                    margin[i] = desired * margin[i] / total;
                }
                margin[i] += fixed[i];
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
            if list_height + header + min_preview_height <= screen_height - fixed[0] - fixed[2] {
                list_height += header;
            }
        }
        adjust(1, screen_width, min_area_width);
        adjust(
            0,
            screen_height,
            side_preview_height.max(list_height + min_preview_height),
        );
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
            return self.header0_lines + self.header_lines > 0;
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

    pub fn adaptive_height_fn(&self, tty: &File, items: i32) -> io::Result<HeightFn> {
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
        let measure = LayoutMeasure {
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
        };
        let tty = tty.try_clone()?;
        let width = self.renderer.max_x();
        Ok(Box::new(move |limit| {
            let width =
                sif_tui::light_unix::size(tty.as_raw_fd()).map_or(width, |size| size.columns);
            measure.adaptive_height(width, items, limit)
        }))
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
        todo!("resizeWindows")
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
