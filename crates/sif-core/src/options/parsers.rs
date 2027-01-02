use std::{
    collections::HashSet,
    sync::{Arc, LazyLock},
};

use regex::{Regex, bytes::RegexBuilder};
use sif_tui::tui::BorderShape;
use sif_util::width::{AmbiguousWidth, graphemes, string_width};

use super::*;
use crate::tokenizer::{append_fields, parse_range, strip_last_delimiter};

pub(super) static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new("[,:]+").unwrap());

pub(crate) fn go_lower(input: &str) -> String {
    input.chars().map(sif_algo::to_lower).collect()
}

pub(super) fn atoi(input: &str) -> Result<i32, String> {
    input
        .parse::<i64>()
        .map(|n| n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
        .map_err(|_| format!("not a valid integer: {input}"))
}

/// Parse the decimal and hexadecimal floating-point syntax accepted by Go.
pub(crate) fn parse_float(input: &str) -> Result<f64, ()> {
    static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
        let d = r"[0-9](?:_?[0-9])*";
        let h = r"[0-9a-f](?:_?[0-9a-f])*";
        Regex::new(&format!(r"(?i)^[+-]?(?:({d}(?:\.(?:{d})?)?|\.{d})(?:e[+-]?{d})?|0x(_?{h}(?:\.(?:{h})?)?|\.{h})p([+-]?{d}))$")).unwrap()
    });
    match input.to_ascii_lowercase().as_str() {
        "nan" => return Ok(f64::NAN),
        "inf" | "+inf" | "infinity" | "+infinity" => return Ok(f64::INFINITY),
        "-inf" | "-infinity" => return Ok(f64::NEG_INFINITY),
        _ => {}
    }
    let caps = FLOAT.captures(input).ok_or(())?;
    let value = if let (Some(mantissa), Some(exp)) = (caps.get(2), caps.get(3)) {
        let exp = exp.as_str().replace('_', "");
        let exp = exp.parse::<i32>().unwrap_or(if exp.starts_with('-') {
            i32::MIN
        } else {
            i32::MAX
        });
        let mut mantissa = mantissa.as_str().bytes().filter(|&b| b != b'_');
        let mut value = 0_u64;
        let mut shift = 0_i32;
        let mut after_dot = false;
        let mut sticky = false;
        for b in &mut mantissa {
            if b == b'.' {
                after_dot = true;
                continue;
            }
            let digit = u64::from(char::from(b).to_digit(16).unwrap());
            if value < (1 << 56) {
                value = value * 16 + digit;
                if after_dot {
                    shift = shift.saturating_sub(4);
                }
            } else {
                sticky |= digit != 0;
                if !after_dot {
                    shift = shift.saturating_add(4);
                }
            }
        }
        let shift = shift.saturating_add(exp);
        let n = if value == 0 {
            0.0
        } else {
            // Keep all guard bits until rounding, including for subnormals.
            let bits = i64::from(u64::BITS - value.leading_zeros());
            let top = i64::from(shift) + bits - 1;
            if top > 1023 {
                return Err(());
            }
            let drop = (bits - 53).max(-1074 - i64::from(shift));
            if drop >= 64 {
                0.0
            } else if drop > 0 {
                let half = 1_u64 << (drop - 1);
                let rem = value & ((half << 1) - 1);
                let base = value >> drop;
                let rounded =
                    base + u64::from(rem > half || rem == half && (sticky || base % 2 == 1));
                (rounded as f64) * power_of_two((i64::from(shift) + drop) as i32)
            } else {
                (value as f64) * power_of_two(shift)
            }
        };
        if input.starts_with('-') { -n } else { n }
    } else {
        input.replace('_', "").parse::<f64>().map_err(|_| ())?
    };
    if value.is_infinite() {
        Err(())
    } else {
        Ok(value)
    }
}

fn power_of_two(exp: i32) -> f64 {
    if exp < -1022 {
        f64::from_bits(1 << (exp + 1074))
    } else {
        f64::from_bits(((exp + 1023) as u64) << 52)
    }
}

fn is_nth(input: &str) -> bool {
    !input.is_empty()
        && input
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b',' | b'-' | b'.'))
}

pub fn split_nth(input: &str) -> Result<Vec<Range>, String> {
    if is_nth(input)
        && let Some(ranges) = input.split(',').map(parse_range).collect::<Option<_>>()
    {
        return Ok(ranges);
    }
    Err(format!("invalid format: {input}"))
}

pub fn nth_transformer(input: &str) -> Result<NthTransformer, String> {
    if is_nth(input) {
        let ranges: Arc<[Range]> = split_nth(input)?.into();
        return Ok(Box::new(move |_| {
            let ranges = Arc::clone(&ranges);
            Box::new(move |tokens, _| {
                let mut result = Vec::with_capacity(tokens.iter().map(|t| t.text.len()).sum());
                append_fields(&mut result, tokens, &ranges);
                result
            })
        }));
    }
    enum Part {
        Literal(Vec<u8>),
        Index,
        Fields(Vec<Range>),
    }
    static PLACEHOLDER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{[0-9,.-]+\}|\{n\}").unwrap());
    let mut parts = Vec::new();
    let mut offset = 0;
    for m in PLACEHOLDER.find_iter(input) {
        if offset < m.start() {
            parts.push(Part::Literal(input.as_bytes()[offset..m.start()].to_vec()));
        }
        let expr = &input[m.start() + 1..m.end() - 1];
        if expr == "n" {
            parts.push(Part::Index);
        } else if let Ok(ranges) = split_nth(expr) {
            parts.push(Part::Fields(ranges));
        }
        offset = m.end();
    }
    if offset == 0 {
        return Err(format!(
            "template should include at least 1 placeholder: {input}"
        ));
    }
    if offset < input.len() {
        parts.push(Part::Literal(input.as_bytes()[offset..].to_vec()));
    }
    let parts: Arc<[Part]> = parts.into();
    Ok(Box::new(move |delimiter| {
        let delimiter = delimiter.clone();
        let parts = Arc::clone(&parts);
        Box::new(move |tokens, index| {
            let mut result = Vec::with_capacity(tokens.iter().map(|t| t.text.len()).sum());
            for part in &*parts {
                match part {
                    Part::Literal(text) => result.extend(text),
                    Part::Index if index >= 0 => result.extend(index.to_string().bytes()),
                    Part::Index => {}
                    Part::Fields(ranges) => {
                        let start = result.len();
                        append_fields(&mut result, tokens, ranges);
                        let len = strip_last_delimiter(&result[start..], &delimiter).len();
                        result.truncate(start + len);
                    }
                }
            }
            result
        })
    }))
}

pub fn delimiter_regexp(input: &str) -> Delimiter {
    let input = input.replace("\\t", "\t");
    if input.chars().count() != 1
        && input.contains([
            '\\', '.', '+', '*', '?', '(', ')', '|', '[', ']', '{', '}', '^', '$',
        ])
    {
        // Go's shorthand classes are ASCII, but `.` and Unicode properties match runes.
        if let Some(re) = go_delimiter_regex(&input) {
            return Delimiter::Regex(re);
        }
    }
    Delimiter::Literal(input.into_bytes())
}

fn go_delimiter_regex(input: &str) -> Option<regex::bytes::Regex> {
    let mut pattern = String::new();
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    let mut class = false;
    let mut class_start = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '\\' && chars.peek() == Some(&'E') {
                chars.next();
                quoted = false;
            } else {
                pattern.push_str(&regex::escape(&c.to_string()));
            }
        } else if c == '\\' {
            let e = chars.next()?;
            match e {
                'Q' if !class => quoted = true,
                'd' | 'D' | 's' | 'S' | 'w' | 'W' | 'b' | 'B' => {
                    if class {
                        pattern.push_str(match e {
                            'd' => "0-9",
                            'w' => "0-9A-Za-z_",
                            's' => r"\t\n\f\r ",
                            'D' => "[^0-9]",
                            'W' => "[^0-9A-Za-z_]",
                            'S' => r"[^\t\n\f\r ]",
                            _ => return None,
                        });
                    } else {
                        match e {
                            's' => pattern.push_str(r"[\t\n\f\r ]"),
                            'S' => pattern.push_str(r"[^\t\n\f\r ]"),
                            'D' => pattern.push_str("[^0-9]"),
                            'W' => pattern.push_str("[^0-9A-Za-z_]"),
                            // ASCII-only, as in Go.
                            _ => {
                                pattern.push_str("(?-u:\\");
                                pattern.push(e);
                                pattern.push(')');
                            }
                        }
                    }
                }
                'p' | 'P' | 'x' if chars.peek() == Some(&'{') => {
                    pattern.push('\\');
                    pattern.push(e);
                    for c in chars.by_ref() {
                        pattern.push(c);
                        if c == '}' {
                            break;
                        }
                    }
                }
                '1'..='7' if !matches!(chars.peek(), Some('0'..='7')) => return None,
                'a' | 'f' | 'n' | 'r' | 't' | 'v' | 'A' | 'z' | 'p' | 'P' | 'x' | '0'..='7' => {
                    pattern.push('\\');
                    pattern.push(e);
                }
                _ if e.is_ascii_punctuation() => pattern.push_str(&regex::escape(&e.to_string())),
                _ => return None,
            }
            class_start = false;
        } else if class {
            match c {
                ']' if class_start => pattern.push_str(r"\]"),
                ']' => {
                    pattern.push(']');
                    class = false;
                }
                '[' if chars.peek() == Some(&':') => {
                    // The one nested construct that RE2 permits is a POSIX class.
                    let tail = chars.clone().collect::<String>();
                    if let Some(end) = tail.find(":]") {
                        pattern.push('[');
                        pattern.push_str(&tail[..end + 2]);
                        for _ in tail[..end + 2].chars() {
                            chars.next();
                        }
                    } else {
                        pattern.push_str(r"\[");
                    }
                }
                '[' | '&' | '~' => {
                    pattern.push('\\');
                    pattern.push(c);
                }
                '-' if chars.peek() == Some(&'-') => {
                    // If these are the bounds of a range, Rust would read them as a set difference.
                    pattern.push_str(r"-\-");
                    chars.next();
                }
                _ => pattern.push(c),
            }
            class_start = false;
        } else if c == '[' {
            class = true;
            class_start = true;
            pattern.push(c);
            if chars.peek() == Some(&'^') {
                chars.next();
                pattern.push('^');
            }
        } else if c == '{' {
            static REPEAT: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"^(0|[1-9][0-9]*)(?:,(0|[1-9][0-9]*)?)?\}").unwrap());
            let tail: String = chars
                .clone()
                .take_while(|c| c.is_ascii_digit() || matches!(c, ',' | '}'))
                .collect();
            if let Some(repeat) = REPEAT.captures(&tail) {
                // Go limits both ends of a bounded repetition to 1000.
                if repeat
                    .iter()
                    .skip(1)
                    .flatten()
                    .any(|n| n.as_str().parse::<u32>().map_or(true, |n| n > 1000))
                {
                    return None;
                }
                pattern.push('{');
                pattern.push_str(&repeat[0]);
                for _ in repeat[0].bytes() {
                    chars.next();
                }
            } else {
                pattern.push_str(r"\{");
            }
        } else if c == '}' {
            pattern.push_str(r"\}");
        } else if c == '(' && chars.peek() == Some(&'?') {
            chars.next();
            let opener = chars.next()?;
            match opener {
                'P' | '<' => {
                    if opener == 'P' && chars.next() != Some('<') {
                        return None;
                    }
                    let mut name = false;
                    loop {
                        let c = chars.next()?;
                        if c == '>' {
                            if !name {
                                return None;
                            }
                            break;
                        }
                        if !c.is_ascii_alphanumeric() && c != '_' {
                            return None;
                        }
                        name = true;
                    }
                    // Only the whole match matters to the tokenizer.
                    pattern.push_str("(?:");
                }
                ':' | 'i' | 'm' | 's' | 'U' | '-' => {
                    pattern.push_str("(?");
                    pattern.push(opener);
                    if opener != ':' {
                        loop {
                            let flag = chars.next()?;
                            pattern.push(flag);
                            if matches!(flag, ':' | ')') {
                                break;
                            }
                            if !matches!(flag, 'i' | 'm' | 's' | 'U' | '-') {
                                return None;
                            }
                        }
                    }
                }
                _ => return None,
            }
        } else {
            pattern.push(c);
        }
    }
    RegexBuilder::new(&pattern).octal(true).build().ok()
}

pub fn parse_algo(s: &str) -> Result<FuzzyAlgo, String> {
    match s {
        "v1" => Ok(FuzzyAlgo::V1),
        "v2" => Ok(FuzzyAlgo::V2),
        _ => Err("invalid algorithm (expected: v1 or v2)".into()),
    }
}

pub fn parse_border(s: &str, optional: bool) -> Result<BorderShape, String> {
    parse_border_with_default(s, optional, DEFAULT_BORDER_SHAPE)
}

pub(super) fn parse_border_with_default(
    s: &str,
    optional: bool,
    default: BorderShape,
) -> Result<BorderShape, String> {
    use BorderShape::*;
    Ok(match s {
        "line" => Line, "inline" => Inline, "rounded" => Rounded, "sharp" => Sharp, "bold" => Bold,
        "block" => Block, "thinblock" => ThinBlock, "double" => Double, "dashed" => Dashed,
        "horizontal" => Horizontal, "vertical" => Vertical, "top" => Top, "bottom" => Bottom,
        "left" => Left, "right" => Right, "none" => None,
        "" if optional => default,
        _ => return Err("invalid border style (expected: rounded|sharp|bold|block|thinblock|double|dashed|horizontal|vertical|top|bottom|left|right|line|inline|none)".into()),
    })
}

pub fn parse_scheme(input: &str) -> Result<(String, Vec<Criterion>), String> {
    use Criterion::*;
    let name = go_lower(input);
    let criteria = match name.as_str() {
        "history" => vec![Score],
        "path" => vec![Score, Pathname, Length],
        "default" => vec![Score, Length],
        _ => {
            return Err(format!(
                "invalid scoring scheme: {name} (expected: default|path|history)"
            ));
        }
    };
    Ok((name, criteria))
}

pub fn parse_tiebreak(input: &str) -> Result<Vec<Criterion>, String> {
    use Criterion::*;
    let lower = go_lower(input);
    let mut criteria = vec![Score];
    let mut seen = HashSet::new();
    let mut index = false;
    for name in lower.split(',') {
        let kind = match name {
            "chunk" => Some(Chunk),
            "pathname" => Some(Pathname),
            "length" => Some(Length),
            "begin" => Some(Begin),
            "end" => Some(End),
            "index" => None,
            _ => return Err(format!("invalid sort criterion: {name}")),
        };
        if !seen.insert(kind) {
            return Err(format!("duplicate sort criteria: {name}"));
        }
        if index {
            return Err("index should be the last criterion".into());
        }
        if let Some(kind) = kind {
            criteria.push(kind);
        } else {
            index = true;
        }
    }
    if criteria.len() > 4 {
        return Err(format!("at most 3 tiebreaks are allowed: {input}"));
    }
    Ok(criteria)
}

pub fn parse_walker_opts(input: &str) -> Result<WalkerOpts, String> {
    let mut opts = WalkerOpts::default();
    for token in go_lower(input).split(',') {
        match token {
            "file" => opts.file = true,
            "dir" => opts.dir = true,
            "hidden" => opts.hidden = true,
            "follow" => opts.follow = true,
            "" => {}
            _ => return Err(format!("invalid walker option: {token}")),
        }
    }
    if opts.file || opts.dir {
        Ok(opts)
    } else {
        Err("at least one of 'file' or 'dir' should be specified".into())
    }
}

pub fn first_line(input: &str) -> &str {
    input.split_once('\n').map_or(input, |(line, _)| line)
}

pub fn str_lines(input: &str) -> Vec<String> {
    input
        .strip_suffix('\n')
        .unwrap_or(input)
        .split('\n')
        .map(str::to_owned)
        .collect()
}

pub fn parse_size(input: &str, max_percent: f64, label: &str) -> Result<SizeSpec, String> {
    let percent = input.ends_with('%');
    let size = if let Some(n) = input.strip_suffix('%') {
        parse_float(n).map_err(|()| format!("not a valid number: {n}"))?
    } else {
        if input.contains('.') {
            return Err(format!(
                "{label} (without %) must be a non-negative integer"
            ));
        }
        input
            .parse::<i64>()
            .map_err(|_| format!("not a valid integer: {input}"))? as f64
    };
    if size < 0.0 {
        return Err(format!("{label} must be non-negative"));
    }
    if percent && size > max_percent {
        return Err(format!("{label} too large (max: {}%)", max_percent as i64));
    }
    Ok(SizeSpec { size, percent })
}

pub fn parse_height(input: &str, index: i32) -> Result<HeightSpec, String> {
    let (auto, input) = input
        .strip_prefix('~')
        .map_or((false, input), |s| (true, s));
    let (inverse, input) = input
        .strip_prefix('-')
        .map_or((false, input), |s| (true, s));
    let SizeSpec { size, percent } = parse_size(input, 100.0, "height")?;
    Ok(HeightSpec {
        size,
        percent,
        auto,
        inverse,
        index,
    })
}

pub fn parse_layout(input: &str) -> Result<LayoutType, String> {
    match input {
        "default" => Ok(LayoutType::Default),
        "reverse" => Ok(LayoutType::Reverse),
        "reverse-list" => Ok(LayoutType::ReverseList),
        _ => Err("invalid layout (expected: default / reverse / reverse-list)".into()),
    }
}

pub fn parse_info_style(input: &str) -> Result<(InfoStyle, String), String> {
    use InfoStyle::*;
    let parsed = match input {
        "default" => (Default, ""),
        "right" => (Right, ""),
        "hidden" => (Hidden, ""),
        "inline" => (Inline, DEFAULT_INFO_PREFIX),
        "inline-right" => (InlineRight, ""),
        _ => {
            if let Some(s) = input.strip_prefix("inline:") {
                (Inline, s)
            } else if let Some(s) = input.strip_prefix("inline-right:") {
                (InlineRight, s)
            } else {
                return Err(
                    "invalid info style (expected: default|right|hidden|inline[-right][:PREFIX])"
                        .into(),
                );
            }
        }
    };
    Ok((parsed.0, parsed.1.replace('\n', " ")))
}

pub fn parse_tmux_options(input: &str, index: i32) -> Result<TmuxOptions, String> {
    use WindowPosition::*;
    let mut opts = default_tmux_options(index);
    let mut tokens: Vec<_> = SPLIT.split(input).collect();
    let error = || {
        format!(
            "invalid popup option: {input} (expected: [center|top|bottom|left|right][,SIZE[%]][,SIZE[%]][,border-native])"
        )
    };
    if tokens.len() > 4 {
        return Err(error());
    }
    if let Some(i) = tokens.iter().position(|&t| t == "border-native") {
        tokens.remove(i);
        opts.border = true;
    }
    match tokens.first().copied().unwrap_or("center") {
        "top" | "up" => {
            opts.position = Up;
            opts.width.size = 100.0;
        }
        "bottom" | "down" => {
            opts.position = Down;
            opts.width.size = 100.0;
        }
        "left" => {
            opts.position = Left;
            opts.height.size = 100.0;
        }
        "right" => {
            opts.position = Right;
            opts.height.size = 100.0;
        }
        "center" => {}
        _ => tokens.insert(0, "center"),
    }
    if let Some(&s) = tokens.get(1) {
        let size = parse_size(s, 100.0, "size").map_err(|_| error())?;
        match tokens.len() {
            3 => {
                opts.width = size;
                opts.height = parse_size(tokens[2], 100.0, "size").map_err(|_| error())?;
            }
            2 => match opts.position {
                Up | Down => opts.height = size,
                Left | Right => opts.width = size,
                _ => {
                    opts.width = size;
                    opts.height = size;
                }
            },
            _ => {}
        }
    }
    Ok(opts)
}

pub fn parse_label_position(opts: &mut LabelOpts, arg: &str) -> Result<(), String> {
    opts.column = 0;
    opts.bottom = false;
    let mut error = Ok(());
    for token in SPLIT.split(&go_lower(arg)) {
        match token {
            "center" => opts.column = 0,
            "bottom" => opts.bottom = true,
            "top" => opts.bottom = false,
            _ => match atoi(token) {
                Ok(n) => {
                    opts.column = n;
                    error = Ok(());
                }
                Err(err) => {
                    opts.column = 0;
                    error = Err(err);
                }
            },
        }
    }
    error
}

pub fn parse_margin(name: &str, input: &str) -> Result<[SizeSpec; 4], String> {
    let tokens: Vec<_> = input.split(',').collect();
    if tokens.len() > 4 {
        return Err(format!("invalid {name}: {input}"));
    }
    let mut sizes = tokens.into_iter().map(|s| parse_size(s, 49.0, name));
    let t = sizes.next().unwrap()?;
    let r = sizes.next().transpose()?.unwrap_or(t);
    let b = sizes.next().transpose()?.unwrap_or(t);
    let l = sizes.next().transpose()?.unwrap_or(r);
    Ok([t, r, b, l])
}

pub fn parse_marker_multi_line(input: &str) -> Result<[String; 3], String> {
    let mut result: [String; 3] = Default::default();
    if input.is_empty() {
        return Ok(result);
    }
    let total = string_width(input, AmbiguousWidth::Narrow);
    if total != 3 && total != 6 {
        return Err(format!(
            "invalid total marker width: {total} (expected: 0, 3 or 6)"
        ));
    }
    let mut parts = result.iter_mut();
    let mut part = parts.next().unwrap();
    let mut left = total / 3;
    for (cluster, width) in graphemes(input.as_bytes(), AmbiguousWidth::Narrow) {
        part.push_str(std::str::from_utf8(cluster).unwrap());
        left -= width;
        if left <= 0 {
            let Some(next) = parts.next() else {
                break;
            };
            part = next;
            left = total / 3;
        }
    }
    Ok(result)
}

pub fn parse_preview_window(
    opts: &mut PreviewOpts,
    input: &str,
    secondary: bool,
) -> Result<(), String> {
    parse_preview_window_with_default(opts, input, secondary, DEFAULT_BORDER_SHAPE)
}

pub(crate) fn parse_preview_window_tracking_alternative(
    opts: &mut PreviewOpts,
    input: &str,
    secondary: bool,
    inherits_alternative: &mut bool,
) -> Result<(), String> {
    parse_preview_window_impl(
        opts,
        input,
        secondary,
        DEFAULT_BORDER_SHAPE,
        inherits_alternative,
    )
}

pub(super) fn parse_preview_window_with_default(
    opts: &mut PreviewOpts,
    input: &str,
    secondary: bool,
    default_border: BorderShape,
) -> Result<(), String> {
    parse_preview_window_impl(opts, input, secondary, default_border, &mut false)
}

fn parse_preview_window_impl(
    opts: &mut PreviewOpts,
    input: &str,
    secondary: bool,
    default_border: BorderShape,
    inherits_alternative: &mut bool,
) -> Result<(), String> {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[:,]*(<([1-9][0-9]*)\(([^)<]+)\)|[^,:]+)").unwrap());
    static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]+%?$").unwrap());
    static OFFSET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\+\{(-?[0-9]+|n)\})?([+-][0-9]+)*(-?/[1-9][0-9]*)?$").unwrap()
    });
    static HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^~(0|[1-9][0-9]*)$").unwrap());
    let mut alternative = None;
    for caps in TOKEN.captures_iter(input) {
        if let Some(threshold) = caps.get(2) {
            if secondary {
                return Err("preview2 does not support alternative layouts".into());
            }
            opts.threshold = atoi(threshold.as_str())?;
            alternative = caps.get(3).map(|m| m.as_str());
            continue;
        }
        let token = &caps[1];
        if secondary
            && matches!(
                token,
                "up" | "top" | "down" | "bottom" | "left" | "right" | "next"
            )
        {
            return Err("preview2 position is determined by the primary preview".into());
        }
        // TOKEN always captures at least one non-separator byte.
        match token {
            "default" => {
                *inherits_alternative = false;
                *opts = default_preview_opts(std::mem::take(&mut opts.command));
                opts.border = default_border;
            }
            "hidden" => {
                opts.hidden = true;
            }
            "nohidden" => {
                opts.hidden = false;
            }
            "wrap" => {
                opts.wrap = true;
                opts.wrap_word = false;
            }
            "wrap-word" => {
                opts.wrap = true;
                opts.wrap_word = true;
            }
            "nowrap" => {
                opts.wrap = false;
                opts.wrap_word = false;
            }
            "cycle" => {
                opts.cycle = true;
            }
            "nocycle" => {
                opts.cycle = false;
            }
            "up" | "top" => {
                opts.position = WindowPosition::Up;
            }
            "down" | "bottom" => {
                opts.position = WindowPosition::Down;
            }
            "left" => {
                opts.position = WindowPosition::Left;
            }
            "right" => {
                opts.position = WindowPosition::Right;
            }
            "next" => {
                opts.position = WindowPosition::Next;
            }
            "rounded" | "border" | "border-rounded" => {
                opts.border = BorderShape::Rounded;
            }
            "border-line" => {
                opts.border = BorderShape::Line;
            }
            "sharp" | "border-sharp" => {
                opts.border = BorderShape::Sharp;
            }
            "border-bold" => {
                opts.border = BorderShape::Bold;
            }
            "border-block" => {
                opts.border = BorderShape::Block;
            }
            "border-thinblock" => {
                opts.border = BorderShape::ThinBlock;
            }
            "border-double" => {
                opts.border = BorderShape::Double;
            }
            "border-dashed" => {
                opts.border = BorderShape::Dashed;
            }
            "noborder" | "border-none" => {
                opts.border = BorderShape::None;
            }
            "border-horizontal" => {
                opts.border = BorderShape::Horizontal;
            }
            "border-vertical" => {
                opts.border = BorderShape::Vertical;
            }
            "border-up" | "border-top" => {
                opts.border = BorderShape::Top;
            }
            "border-down" | "border-bottom" => {
                opts.border = BorderShape::Bottom;
            }
            "border-left" => {
                opts.border = BorderShape::Left;
            }
            "border-right" => {
                opts.border = BorderShape::Right;
            }
            "follow" => {
                opts.follow = true;
            }
            "nofollow" => {
                opts.follow = false;
            }
            "info" => {
                opts.info = true;
            }
            "noinfo" => {
                opts.info = false;
            }
            _ if HEADER.is_match(token) => opts.header_lines = atoi(&token[1..])?,
            _ if SIZE.is_match(token) => opts.size = parse_size(token, 99.0, "window size")?,
            _ if OFFSET.is_match(token) => opts.scroll = token.into(),
            _ => return Err(format!("invalid preview window option: {token}")),
        }
    }
    if let Some(alternative) = alternative {
        *inherits_alternative = false;
        opts.alternative = None;
        let mut alt = opts.clone();
        alt.hidden = false;
        parse_preview_window_with_default(&mut alt, alternative, false, default_border)?;
        opts.alternative = Some(Box::new(alt));
    }
    Ok(())
}

use sif_tui::tui::{Attr, Color, DARK256, DEFAULT16, LIGHT256, hex_to_color};

pub fn parse_theme(
    default: ColorTheme,
    input: &str,
) -> Result<(Option<ColorTheme>, ColorTheme), String> {
    let mut theme = default;
    let mut base = None;
    let mut error = None;
    for spec in go_lower(input)
        .split([' ', '\t', '\n', '\r', '\x0c', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let new_base = match spec {
            "dark" => Some(DARK256),
            "light" => Some(LIGHT256),
            "base16" | "16" => Some(DEFAULT16),
            "bw" | "no" => Some(NO_COLOR_THEME),
            _ => None,
        };
        if let Some(new_base) = new_base {
            theme = new_base;
            base = Some(new_base);
            continue;
        }
        let mut components = spec.split(':');
        let field = components.next().unwrap();
        let attr = match field {
            "query" | "input" | "input-fg" => &mut theme.input,
            "ghost" => &mut theme.ghost,
            "disabled" => &mut theme.disabled,
            "fg" => &mut theme.fg,
            "bg" => &mut theme.bg,
            "list-fg" => &mut theme.list_fg,
            "list-bg" => &mut theme.list_bg,
            "preview-fg" => &mut theme.preview_fg,
            "preview2-fg" => &mut theme.preview2_fg,
            "preview-bg" => &mut theme.preview_bg,
            "preview2-bg" => &mut theme.preview2_bg,
            "current-fg" | "fg+" => &mut theme.current,
            "current-bg" | "bg+" => &mut theme.dark_bg,
            "alt-bg" => &mut theme.alt_bg,
            "selected-fg" => &mut theme.selected_fg,
            "selected-bg" => &mut theme.selected_bg,
            "nth" => &mut theme.nth,
            "nomatch" => &mut theme.nomatch,
            "gutter" => &mut theme.gutter,
            "alt-gutter" => &mut theme.alt_gutter,
            "hl" => &mut theme.r#match,
            "hl-bg" => &mut theme.match_bg,
            "current-hl" | "hl+" => &mut theme.current_match,
            "current-hl-bg" | "hl-bg+" => &mut theme.current_match_bg,
            "selected-hl" => &mut theme.selected_match,
            "selected-hl-bg" => &mut theme.selected_match_bg,
            "border" => &mut theme.border,
            "preview-border" => &mut theme.preview_border,
            "preview2-border" => &mut theme.preview2_border,
            "separator" => &mut theme.separator,
            "scrollbar" => &mut theme.scrollbar,
            "preview-scrollbar" => &mut theme.preview_scrollbar,
            "preview2-scrollbar" => &mut theme.preview2_scrollbar,
            "label" => &mut theme.border_label,
            "list-label" => &mut theme.list_label,
            "list-border" => &mut theme.list_border,
            "preview-label" => &mut theme.preview_label,
            "preview2-label" => &mut theme.preview2_label,
            "prompt" => &mut theme.prompt,
            "input-bg" => &mut theme.input_bg,
            "input-border" => &mut theme.input_border,
            "input-label" => &mut theme.input_label,
            "header-border" => &mut theme.header_border,
            "header-label" => &mut theme.header_label,
            "footer-border" => &mut theme.footer_border,
            "footer-label" => &mut theme.footer_label,
            "spinner" => &mut theme.spinner,
            "info" => &mut theme.info,
            "pointer" => &mut theme.pointer,
            "marker" => &mut theme.marker,
            "header" | "header-fg" => &mut theme.header,
            "header-bg" => &mut theme.header_bg,
            "footer" | "footer-fg" => &mut theme.footer,
            "footer-bg" => &mut theme.footer_bg,
            "gap-line" => &mut theme.gap_line,
            _ => {
                error = Some(spec.to_owned());
                continue;
            }
        };
        if !spec.contains(':') {
            error = Some(spec.to_owned());
        }
        for component in components {
            match component {
                "regular" => attr.attr = Attr::REGULAR,
                "bold" | "strong" => attr.attr |= Attr::BOLD,
                "dim" => attr.attr |= Attr::DIM,
                "strip" => attr.attr |= Attr::STRIP,
                "italic" => attr.attr |= Attr::ITALIC,
                "underline" => attr.attr |= Attr::UNDERLINE,
                "underline-double" => attr.attr |= Attr::UNDERLINE | Attr::UL_STYLE_DOUBLE,
                "underline-curly" => attr.attr |= Attr::UNDERLINE | Attr::UL_STYLE_CURLY,
                "underline-dotted" => attr.attr |= Attr::UNDERLINE | Attr::UL_STYLE_DOTTED,
                "underline-dashed" => attr.attr |= Attr::UNDERLINE | Attr::UL_STYLE_DASHED,
                "blink" => attr.attr |= Attr::BLINK,
                "reverse" => attr.attr |= Attr::REVERSE,
                "strikethrough" => attr.attr |= Attr::STRIKE_THROUGH,
                "black" => attr.color = Color(0),
                "red" => attr.color = Color(1),
                "green" => attr.color = Color(2),
                "yellow" => attr.color = Color(3),
                "blue" => attr.color = Color(4),
                "magenta" => attr.color = Color(5),
                "cyan" => attr.color = Color(6),
                "white" => attr.color = Color(7),
                "bright-black" | "gray" | "grey" => attr.color = Color(8),
                "bright-red" => attr.color = Color(9),
                "bright-green" => attr.color = Color(10),
                "bright-yellow" => attr.color = Color(11),
                "bright-blue" => attr.color = Color(12),
                "bright-magenta" => attr.color = Color(13),
                "bright-cyan" => attr.color = Color(14),
                "bright-white" => attr.color = Color(15),
                "" => {}
                _ if component.len() == 7
                    && component.starts_with('#')
                    && component[1..].bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    attr.color = hex_to_color(component)
                }
                _ => match component.parse::<i32>() {
                    Ok(n @ -1..=255) => attr.color = Color(n),
                    _ => error = Some(spec.to_owned()),
                },
            }
        }
    }
    if let Some(spec) = error {
        Err(format!("invalid color specification: {spec}"))
    } else {
        Ok((base, theme))
    }
}
