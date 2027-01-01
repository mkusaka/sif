use std::borrow::Cow;

use sif_tui::tui::{Event, EventType};
use sif_util::width::{AmbiguousWidth, graphemes};

use super::ActionType;
use crate::options::{Options, SizeSpec};

pub fn trim_query(query: &str) -> Vec<char> {
    query
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect()
}

pub fn may_trigger_preview(opts: &Options, secondary: bool) -> bool {
    use ActionType::*;
    opts.listen_addr.is_some()
        || opts.keymap.values().flatten().any(|action| match action.t {
            Preview | ChangePreview => action.preview2 == secondary,
            ChangePreviewLabel | TransformPreviewLabel | BgTransformPreviewLabel => {
                secondary && action.preview2
            }
            Transform | BgTransform => true,
            _ => false,
        })
}

pub fn make_spinner(unicode: bool) -> &'static [&'static str] {
    if unicode {
        &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"]
    } else {
        &["-", "\\", "|", "/", "-", "\\", "|", "/"]
    }
}

/// Each grapheme cluster is a frame, padded to the width of the widest frame.
pub fn parse_spinner(input: &str, ambiguous: AmbiguousWidth) -> (Vec<String>, i32) {
    let frames: Vec<_> = graphemes(input.as_bytes(), ambiguous).collect();
    let width = frames.iter().map(|&(_, width)| width).max().unwrap_or(0);
    let frames = frames
        .into_iter()
        .map(|(frame, frame_width)| {
            let mut text = std::str::from_utf8(frame).unwrap().to_owned();
            text.extend(std::iter::repeat_n(' ', (width - frame_width) as usize));
            text
        })
        .collect();
    (frames, width)
}

pub fn evaluate_height(opts: &Options, term_height: i32) -> i32 {
    let mut size = opts.height.size;
    if opts.height.percent {
        if opts.height.inverse {
            size = 100.0 - size;
        }
        return ((size * f64::from(term_height) / 100.0) as i32).max(opts.min_height);
    }
    if opts.height.inverse {
        size = f64::from(term_height) - size;
    }
    size as i32
}

pub fn calculate_size(base: i32, size: SizeSpec, occupied: i32, min_size: i32) -> i32 {
    let max = (base - occupied).max(min_size);
    let value = if size.percent {
        (f64::from(base) * 0.01 * size.size) as i32
    } else {
        (size.size as i32).saturating_add(min_size - 1)
    };
    value.clamp(min_size, max)
}

pub fn key_match(key: Event, event: Event) -> bool {
    event.event_type == key.event_type && event.char == key.char
        || key.event_type == EventType::DoubleClick
            && event.event_type == EventType::Mouse
            && event.mouse_event.is_some_and(|mouse| mouse.double)
}

/// Pick the first valid, non-current value after the current one, then rotate
/// the expression so the chosen value comes last for the next invocation.
pub fn next_value<'a>(
    expr: &'a str,
    is_current: impl Fn(&str) -> bool,
    is_valid: Option<&dyn Fn(&str) -> bool>,
) -> (&'a str, Cow<'a, str>) {
    let valid = |value| is_valid.is_none_or(|check| check(value));
    let current = |value| valid(value) && is_current(value);
    let values: Vec<_> = expr.split('|').collect();
    let start = if current(values[values.len() - 1]) {
        0
    } else {
        values
            .iter()
            .position(|&value| current(value))
            .map_or(0, |i| i + 1)
    };
    for i in 0..values.len() {
        let pick = (start + i) % values.len();
        let value = values[pick];
        if valid(value) && !current(value) {
            if pick == values.len() - 1 {
                return (value, Cow::Borrowed(expr));
            }
            let end = values[..=pick].iter().map(|s| s.len() + 1).sum::<usize>() - 1;
            return (
                value,
                Cow::Owned(format!("{}|{}", &expr[end + 1..], &expr[..end])),
            );
        }
    }
    (
        values
            .iter()
            .copied()
            .find(|&v| valid(v))
            .unwrap_or(values[0]),
        Cow::Borrowed(expr),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn next_value() {
        for (expr, current, want, rotated) in [
            ("a", "x", "a", "a"),
            ("a", "a", "a", "a"),
            ("a|b|c", "x", "a", "b|c|a"),
            ("a|b|c", "a", "b", "c|a|b"),
            ("a|b|c", "b", "c", "a|b|c"),
            ("a|b|c", "c", "a", "b|c|a"),
            ("a|a|b", "a", "b", "a|a|b"),
            ("a|b|b", "b", "a", "b|b|a"),
            ("a|a", "a", "a", "a|a"),
            ("a|b|", "", "a", "b||a"),
            ("|a", "", "a", "|a"),
            ("a|bad|b", "a", "b", "a|bad|b"),
            ("bad|a", "x", "a", "bad|a"),
            ("a|bad", "a", "a", "a|bad"),
            ("a|bad|b", "bad", "a", "bad|b|a"),
            ("bad|a", "a", "a", "bad|a"),
            ("bad", "x", "bad", "bad"),
            ("b|a|c|a", "a", "b", "a|c|a|b"),
        ] {
            let (got, expression) =
                super::next_value(expr, |v| v == current, Some(&|v| v != "bad"));
            assert_eq!(
                (got, expression.as_ref()),
                (want, rotated),
                "{expr:?} with current {current:?}"
            );
        }
    }

    #[test]
    fn next_value_repeated() {
        let mut expr = String::from("1|2|1|3");
        let mut current = String::from("1");
        let mut got = Vec::new();
        for _ in 0..6 {
            let (value, rotated) = super::next_value(&expr, |v| v == current, None);
            current = value.to_owned();
            expr = rotated.into_owned();
            got.push(current.clone());
        }
        assert_eq!(got.join(" "), "2 1 3 1 2 1");
    }
}
