use sif_tui::tui::EventType;
use sif_util::width::{AmbiguousWidth, graphemes, string_width};

use crate::actions::{ActionType, default_keymap, to_actions};

use super::*;

pub fn validate_sign(sign: &str, name: &str, max_width: i32) -> Result<(), String> {
    if string_width(sign, AmbiguousWidth::Narrow) > max_width {
        return Err(format!("{name} display width should be up to {max_width}"));
    }
    Ok(())
}

pub fn validate_spinner(spinner: &str) -> Result<(), String> {
    for (frame, width) in graphemes(spinner.as_bytes(), AmbiguousWidth::Narrow) {
        if width == 0 {
            let frame = std::str::from_utf8(frame).unwrap();
            return Err(format!("invalid spinner character: {}", go_quote(frame)));
        }
    }
    Ok(())
}

fn go_quote(input: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from("\"");
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\0'..='\x1f' | '\x7f' => {
                write!(out, "\\x{:02x}", u32::from(c)).unwrap();
            }
            _ if !is_go_print(c) => {
                if u32::from(c) <= 0xffff {
                    write!(out, "\\u{:04x}", u32::from(c)).unwrap();
                } else {
                    write!(out, "\\U{:08x}", u32::from(c)).unwrap();
                }
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn is_go_print(c: char) -> bool {
    static PRINT: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^[\p{L}\p{M}\p{N}\p{P}\p{S} ]$").unwrap());
    PRINT.is_match(c.encode_utf8(&mut [0; 4]))
}

pub fn validate_options(opts: &Options) -> Result<(), String> {
    if let Some(spinner) = &opts.spinner {
        validate_spinner(spinner)?;
    }
    if let Some(pointer) = &opts.pointer {
        validate_sign(pointer, "pointer", 2)?;
    }
    if let Some(marker) = &opts.marker {
        validate_sign(marker, "marker", 2)?;
    }
    let width = |s: &str| string_width(s, AmbiguousWidth::Narrow);
    if [&opts.gutter, &opts.gutter_raw]
        .into_iter()
        .flatten()
        .any(|s| width(s) != 1)
    {
        return Err("gutter display width should be 1".into());
    }
    if let Some(bar) = &opts.scrollbar {
        if bar.chars().count() > 3 {
            return Err("--scrollbar accepts up to three characters".into());
        }
        if bar.chars().any(|c| width(c.encode_utf8(&mut [0; 4])) != 1) {
            return Err("scrollbar display width should be 1".into());
        }
    }
    if opts.height.auto && opts.tmux.is_none_or(|tmux| tmux.index < opts.height.index) {
        for (name, sizes) in [("margin", &opts.margin), ("padding", &opts.padding)] {
            if sizes[0].percent || sizes[2].percent {
                return Err(format!(
                    "adaptive height is not compatible with top/bottom percent {name}"
                ));
            }
        }
    }
    if opts.theme.is_some_and(|theme| theme.nth.is_color_defined()) {
        return Err("only ANSI attributes are allowed for 'nth' (regular, bold, underline, reverse, dim, italic, strikethrough)".into());
    }
    if [
        opts.border_shape,
        opts.list_border_shape,
        opts.input_border_shape,
        opts.preview.border,
        opts.preview2.border,
    ]
    .contains(&BorderShape::Inline)
    {
        return Err("inline border is only supported for --header-border, --header-lines-border, and --footer-border".into());
    }
    if opts.header_border_shape == BorderShape::Inline
        && !matches!(
            opts.header_lines_shape,
            BorderShape::Inline | BorderShape::Undefined | BorderShape::None
        )
    {
        return Err(
            "--header-border=inline requires --header-lines-border to be inline or unset".into(),
        );
    }
    Ok(())
}

pub fn no_separator_line(style: InfoStyle, separator: bool) -> bool {
    match style {
        InfoStyle::Inline => true,
        InfoStyle::Hidden | InfoStyle::InlineRight => !separator,
        _ => false,
    }
}

pub fn resolve_input_border_shape(layout: LayoutType, shape: BorderShape) -> BorderShape {
    if shape != BorderShape::Line {
        shape
    } else if layout == LayoutType::Reverse {
        BorderShape::Bottom
    } else {
        BorderShape::Top
    }
}

pub fn input_border_faces_list(layout: LayoutType, shape: BorderShape) -> bool {
    let shape = resolve_input_border_shape(layout, shape);
    if layout == LayoutType::Reverse {
        shape.has_bottom()
    } else {
        shape.has_top()
    }
}

pub fn border_lines(shape: BorderShape) -> i32 {
    i32::from(shape.has_top()) + i32::from(shape.has_bottom())
}

pub fn border_columns(shape: BorderShape, width: i32) -> i32 {
    (i32::from(shape.has_left()) + i32::from(shape.has_right())) * (1 + width)
}

impl Options {
    pub fn use_tmux(&self, env: &EnvLookup<'_>) -> bool {
        self.use_popup(env, "TMUX")
    }
    pub fn use_zellij(&self, env: &EnvLookup<'_>) -> bool {
        self.use_popup(env, "ZELLIJ")
    }

    fn use_popup(&self, env: &EnvLookup<'_>, name: &str) -> bool {
        self.tmux
            .is_some_and(|tmux| tmux.index >= self.height.index)
            && env(name).is_some_and(|s| !s.is_empty())
    }

    pub fn no_separator_line(&self) -> bool {
        if self.inputless {
            return true;
        }
        // The runtime may further suppress the default separator.
        let separator = self.separator.as_ref().map_or_else(
            || !input_border_faces_list(self.layout, self.input_border_shape),
            |s| !s.is_empty(),
        );
        no_separator_line(self.info_style, separator)
    }

    pub fn has_reload_or_transform_on_start(&self) -> bool {
        use ActionType::*;
        self.keymap
            .get(&EventType::Start.into())
            .is_some_and(|actions| {
                actions
                    .iter()
                    .any(|action| matches!(action.t, Reload | ReloadSync | Transform))
            })
    }

    pub fn extract_reload_on_start(&mut self) -> String {
        use ActionType::*;
        let mut command = String::new();
        if let Some(actions) = self.keymap.get_mut(&EventType::Start.into()) {
            actions.retain_mut(|action| {
                if matches!(action.t, Reload | ReloadSync) {
                    command = std::mem::take(&mut action.a);
                    false
                } else {
                    true
                }
            });
        }
        command
    }

    pub fn ambiguous_width(&self) -> AmbiguousWidth {
        if self.ambidouble {
            AmbiguousWidth::Wide
        } else {
            AmbiguousWidth::Narrow
        }
    }
}

/// Finalize runtime defaults, but do not mutate process-wide renderer or scorer state.
pub fn post_process_options(opts: &mut Options) {
    use BorderShape::{Line, None, Phantom, Undefined};
    for shape in [
        &mut opts.border_shape,
        &mut opts.list_border_shape,
        &mut opts.input_border_shape,
        &mut opts.header_border_shape,
    ] {
        if *shape == Undefined {
            *shape = None;
        }
    }
    if opts.footer_border_shape == Undefined {
        opts.footer_border_shape = Line;
    }
    if opts.header_lines_shape == None {
        opts.header_lines_shape = Phantom;
    }
    let unicode = opts.unicode;
    opts.pointer
        .get_or_insert_with(|| if unicode { "▌" } else { ">" }.into());
    opts.gap_line
        .get_or_insert_with(|| if unicode { "┈" } else { "-" }.into());
    let width = opts.ambiguous_width();
    let mut marker_len = 1;
    if let Some(marker) = &opts.marker {
        marker_len = string_width(marker, width);
    } else {
        opts.marker = Some(
            if opts
                .marker_multi
                .as_ref()
                .is_some_and(|parts| parts[0].is_empty())
            {
                marker_len = 0;
                String::new()
            } else {
                if unicode { "┃" } else { ">" }.into()
            },
        );
    }
    let marker = opts.marker.as_mut().unwrap();
    let mut marker_multi_len = 1;
    if let Some(multi) = &opts.marker_multi {
        marker_multi_len = string_width(&multi[0], width);
    } else {
        opts.marker_multi = Some(if marker.is_empty() {
            marker_multi_len = 0;
            Default::default()
        } else {
            if unicode {
                ["╻", "┃", "╹"]
            } else {
                [".", "|", "'"]
            }
            .map(str::to_owned)
        });
    }
    if marker_multi_len > marker_len {
        marker.extend(std::iter::repeat_n(
            ' ',
            (marker_multi_len - marker_len) as usize,
        ));
    } else if marker_multi_len < marker_len {
        for part in opts.marker_multi.as_mut().unwrap() {
            part.extend(std::iter::repeat_n(
                ' ',
                (marker_len - marker_multi_len) as usize,
            ));
        }
    }

    if opts.history.is_some() {
        for (key, action) in [
            (EventType::CtrlP, ActionType::PrevHistory),
            (EventType::CtrlN, ActionType::NextHistory),
        ] {
            opts.keymap
                .entry(key.into())
                .or_insert_with(|| to_actions(&[action]));
        }
    }
    let mut keymap = default_keymap();
    for (key, mut actions) in std::mem::take(&mut opts.keymap) {
        use ActionType::*;
        // Move preview-window changes ahead of commands, but never across a wait.
        let mut front = 0;
        for i in 0..actions.len() {
            match actions[i].t {
                ToggleSort => opts.toggle_sort = true,
                Wait => front = i + 1,
                TogglePreview | ShowPreview | HidePreview | ChangePreviewWindow => {
                    actions[front..=i].rotate_right(1);
                    front += 1;
                }
                _ => {}
            }
        }
        keymap.insert(key, actions);
    }
    if !keymap.contains_key(&EventType::DoubleClick.into()) {
        let enter = keymap[&EventType::Enter.into()].clone();
        keymap.insert(EventType::DoubleClick.into(), enter);
    }
    opts.keymap = keymap;

    if (!opts.extended || opts.nth.len() == 1) && opts.nth.iter().any(|range| range.is_full()) {
        opts.nth.clear();
    }
    if !sif_tui::is_light_renderer_supported() && opts.height.size > 0.0 {
        opts.height = HeightSpec::default();
    }
    if opts.height.size > 0.0 && opts.height.percent && opts.min_height < 0 {
        let mut min_height = -i64::from(opts.min_height)
            + i64::from(border_lines(opts.border_shape) + border_lines(opts.list_border_shape));
        if !opts.inputless {
            min_height += i64::from(1 + border_lines(opts.input_border_shape));
            if !opts.no_separator_line() {
                min_height += 1;
            }
        }
        if !opts.header.is_empty() {
            min_height +=
                i64::from(border_lines(opts.header_border_shape)) + opts.header.len() as i64;
        }
        if opts.header_lines > 0 {
            let shape = if opts.header_lines_shape.visible() {
                opts.header_lines_shape
            } else {
                opts.header_border_shape
            };
            min_height += i64::from(border_lines(shape)) + i64::from(opts.header_lines);
        }
        if !opts.preview.command.is_empty()
            && opts.preview.position == WindowPosition::Up
            && opts.preview.visible()
        {
            let shape = if opts.preview.border == Line {
                BorderShape::Top
            } else {
                opts.preview.border
            };
            min_height += i64::from(border_lines(shape)) + 10;
        }
        for spec in [
            opts.margin[0],
            opts.margin[2],
            opts.padding[0],
            opts.padding[2],
        ] {
            if !spec.percent {
                min_height = min_height.saturating_add(spec.size as i64);
            }
        }
        opts.min_height = min_height.min(i64::from(i32::MAX)) as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spinner_diagnostic_quotes_like_go_strconv() {
        // The quote helper follows Go's strconv.Quote, even for characters
        // that cannot reach it through the CLI's first-line spinner option.
        for (input, expected) in [
            ("\"\\\n\r\t\x07\x08\x0b\x0c", r#""\"\\\n\r\t\a\b\v\f""#),
            (
                "\0\x1f\x7f\u{85}\u{a0}\u{ffff}\u{100000}",
                r#""\x00\x1f\x7f\u0085\u00a0\uffff\U00100000""#,
            ),
            ("e\u{301} 猫 🙂", "\"e\u{301} 猫 🙂\""),
        ] {
            assert_eq!(go_quote(input), expected);
        }
    }
}
