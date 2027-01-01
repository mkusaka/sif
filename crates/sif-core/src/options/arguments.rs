use std::{fs, io, path::Path};

use sif_tui::tui::{BorderShape, ColorAttr, DEFAULT16};

use super::{
    parsers::{atoi, parse_border_with_default, parse_preview_window_with_default},
    *,
};
use crate::{
    actions::{parse_key_chords, parse_keymap, parse_toggle_sort},
    constants::{DEFAULT_HISTORY_MAX, MAX_MULTI},
};

struct Args<'a> {
    rest: &'a [String],
    inline: Option<&'a str>,
}

impl<'a> Args<'a> {
    fn optional_if(&mut self, allowed: impl FnOnce(&str) -> bool) -> Option<&'a str> {
        self.inline.take().or_else(|| {
            let (first, rest) = self.rest.split_first()?;
            if !allowed(first) {
                return None;
            }
            self.rest = rest;
            Some(first.as_str())
        })
    }

    fn optional(&mut self) -> Option<&'a str> {
        self.optional_if(|s| !s.starts_with(['-', '+']))
    }

    fn required(&mut self, message: &str) -> Result<&'a str, String> {
        self.optional_if(|_| true).ok_or_else(|| message.into())
    }

    fn number(&mut self, message: &str) -> Result<i32, String> {
        self.required(message)
            .and_then(|s| atoi(s).map_err(|_| message.into()))
    }

    fn optional_number(&mut self, default: i32) -> Result<i32, String> {
        self.optional_if(|s| s.as_bytes().first().is_some_and(u8::is_ascii_digit))
            .map_or(Ok(default), atoi)
    }

    fn border(&mut self, default: BorderShape) -> Result<BorderShape, String> {
        let arg = self.optional();
        parse_border_with_default(arg.unwrap_or(""), arg.is_none(), default)
    }

    fn dirs(&mut self) -> Result<Vec<String>, String> {
        let mut dirs: Vec<_> = self.inline.take().map(str::to_owned).into_iter().collect();
        while let Some((dir, rest)) = self.rest.split_first() {
            if !Path::new(dir).is_dir() {
                break;
            }
            dirs.push(dir.clone());
            self.rest = rest;
        }
        if dirs.is_empty() {
            Err("no directory specified".into())
        } else {
            Ok(dirs)
        }
    }
}

impl Options {
    fn exiting_option(&mut self, option: &str) {
        self.man = option == "--man";
        self.bash = option == "--bash";
        self.zsh = option == "--zsh";
        self.fish = option == "--fish";
        self.nushell = option == "--nushell";
        self.help = matches!(option, "--help" | "-h");
        self.version = option == "--version";
    }
}

fn set_print_sep(opts: &mut Options, sep: &'static str) {
    opts.print_sep = sep.into();
    opts.printer = Box::new(move |line| {
        use io::Write;
        let mut out = io::stdout().lock();
        let _ = out
            .write_all(line)
            .and_then(|()| out.write_all(sep.as_bytes()));
    });
}

fn history_options(path: &str, max_size: usize) -> Result<History, String> {
    History::new(path, max_size).map_err(|error| {
        let message = error.to_string();
        if error.kind() == io::ErrorKind::PermissionDenied {
            return message;
        }
        let verb = if Path::new(path).is_dir() {
            "read"
        } else {
            "open"
        };
        let prefix = format!("invalid history file: {path}: ");
        let reason = io_message(message.strip_prefix(&prefix).unwrap_or(&message));
        format!("invalid history file: {verb} {path}: {reason}")
    })
}

fn io_message(message: &str) -> String {
    message
        .split(" (os error ")
        .next()
        .unwrap()
        .to_ascii_lowercase()
}

fn decode_go(input: &[u8]) -> String {
    let mut out = String::new();
    for chunk in input.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(std::iter::repeat_n('\u{fffd}', chunk.invalid().len()));
    }
    out
}

fn parse_duration(input: &str) -> Option<i64> {
    let (negative, mut rest) = if let Some(s) = input.strip_prefix('-') {
        (true, s)
    } else {
        (false, input.strip_prefix('+').unwrap_or(input))
    };
    if rest == "0" {
        return Some(0);
    }
    if rest.is_empty() {
        return None;
    }
    let mut duration = 0_u64;
    while !rest.is_empty() {
        let end = rest.bytes().take_while(u8::is_ascii_digit).count();
        let whole = if end > 0 {
            rest[..end].parse::<u64>().ok()?
        } else {
            0
        };
        rest = &rest[end..];
        let mut frac = 0_u64;
        let mut scale = 1.0;
        if let Some(s) = rest.strip_prefix('.') {
            rest = s;
            let end_frac = rest.bytes().take_while(u8::is_ascii_digit).count();
            if end == 0 && end_frac == 0 {
                return None;
            }
            for b in rest[..end_frac].bytes() {
                if frac > i64::MAX as u64 / 10 {
                    break;
                }
                let n = frac * 10 + u64::from(b - b'0');
                if n > (1 << 63) {
                    break;
                }
                frac = n;
                scale *= 10.0;
            }
            rest = &rest[end_frac..];
        } else if end == 0 {
            return None;
        }
        let end_unit = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        let unit = match &rest[..end_unit] {
            "ns" => 1,
            "us" | "µs" | "μs" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            _ => return None,
        };
        let nanos = whole
            .checked_mul(unit)?
            .checked_add((frac as f64 * (unit as f64 / scale)) as u64)?;
        duration = duration.checked_add(nanos)?;
        if duration > 1 << 63 {
            return None;
        }
        rest = &rest[end_unit..];
    }
    if negative {
        Some((duration as i64).wrapping_neg())
    } else {
        i64::try_from(duration).ok()
    }
}

/// Parse command-line options using the process environment and stdin terminal status.
pub fn parse_options(use_defaults: bool, args: &[String]) -> Result<Options, String> {
    use std::io::IsTerminal;
    parse_options_with_env(
        use_defaults,
        args,
        &|name| std::env::var(name).ok(),
        io::stdin().is_terminal(),
    )
}

/// Parse and validate the merged options without reading the process environment.
/// Call `post_process_options` separately when preparing to run the finder.
pub fn parse_options_with_env(
    use_defaults: bool,
    args: &[String],
    env: &EnvLookup<'_>,
    stdin_is_tty: bool,
) -> Result<Options, String> {
    let mut opts = default_options(env);
    let mut index = 0;
    if use_defaults {
        if let Some(path) = env("FZF_DEFAULT_OPTS_FILE").filter(|s| !s.is_empty()) {
            let bytes = fs::read(&path).map_err(|e| {
                let verb = if Path::new(&path).is_dir() {
                    "read"
                } else {
                    "open"
                };
                format!(
                    "$FZF_DEFAULT_OPTS_FILE: {verb} {path}: {}",
                    io_message(&e.to_string())
                )
            })?;
            apply_defaults(&mut opts, &mut index, &decode_go(&bytes))
                .map_err(|err| format!("{path}: {err}"))?;
        }
        if let Some(defaults) = env("FZF_DEFAULT_OPTS") {
            apply_defaults(&mut opts, &mut index, &defaults)
                .map_err(|err| format!("$FZF_DEFAULT_OPTS: {err}"))?;
        }
    }
    parse_args(&mut index, &mut opts, args)?;
    if opts.scheme.is_empty() {
        opts.scheme = "default".into();
        if opts.criteria.is_empty() {
            if stdin_is_tty && !opts.has_reload_or_transform_on_start() {
                opts.scheme = "path".into();
            }
            (_, opts.criteria) = parse_scheme(&opts.scheme)?;
        }
    }
    validate_options(&opts)?;
    Ok(opts)
}

fn apply_defaults(opts: &mut Options, index: &mut i32, defaults: &str) -> Result<(), String> {
    let words = parse_shell_words(defaults)?;
    if !words.is_empty() {
        parse_args(index, opts, &words)?;
    }
    Ok(())
}

pub fn parse_shell_words(input: &str) -> Result<Vec<String>, String> {
    crate::shellwords::Parser {
        parse_comment: true,
        ..Default::default()
    }
    .parse(input)
    .map_err(|err| err.to_string())
}

pub fn parse_args(index: &mut i32, opts: &mut Options, all_args: &[String]) -> Result<(), String> {
    let mut history_max = opts
        .history
        .as_ref()
        .map_or(DEFAULT_HISTORY_MAX, |h| h.max_size);
    let mut validate_jump_labels = false;
    let mut args = Args {
        rest: all_args,
        inline: None,
    };
    while let Some((original_arg, rest)) = args.rest.split_first() {
        let option_index = *index + (all_args.len() - args.rest.len()) as i32;
        args.rest = rest;
        let mut arg = original_arg.as_str();
        if arg.starts_with("--")
            && let Some((name, inline)) = arg.split_once('=')
        {
            arg = name;
            args.inline = Some(inline);
        }
        let secondary = arg.starts_with("--preview2") || arg.starts_with("--no-preview2");
        let normalized;
        let (name, preview, label, wrap_sign) = if secondary {
            normalized = arg.replacen("preview2", "preview", 1);
            (
                normalized.as_str(),
                &mut opts.preview2,
                &mut opts.preview2_label,
                &mut opts.preview2_wrap_sign,
            )
        } else {
            (
                arg,
                &mut opts.preview,
                &mut opts.preview_label,
                &mut opts.preview_wrap_sign,
            )
        };
        match name {
            "--man" | "--bash" | "--zsh" | "--fish" | "--nushell" | "-h" | "--help"
            | "--version" => opts.exiting_option(name),
            "--tmux" | "--popup" => {
                opts.tmux = Some(match args.optional() {
                    Some(s) => parse_tmux_options(s, option_index)?,
                    None => default_tmux_options(option_index),
                })
            }
            "-f" | "--filter" => opts.filter = Some(args.required("query string required")?.into()),
            "--extended-exact" => {
                opts.fuzzy = false;
                opts.extended = true;
            }
            "--algo" => opts.fuzzy_algo = parse_algo(args.required("algorithm required (v1|v2)")?)?,
            "--scheme" => {
                (opts.scheme, opts.criteria) =
                    parse_scheme(args.required("scoring scheme required (default|path|history)")?)?
            }
            "--expect" => opts.expect.extend(
                parse_key_chords(args.required("key names required")?, "key names required")?.0,
            ),
            "--no-expect" => opts.expect.clear(),
            "--tiebreak" => {
                opts.criteria = parse_tiebreak(args.required("sort criterion required")?)?
            }
            "--bind" => parse_keymap(&mut opts.keymap, args.required("bind expression required")?)?,
            "--color" => match args.optional().filter(|s| !s.is_empty()) {
                None => opts.theme = Some(EMPTY_THEME),
                Some(spec) => {
                    let (base, theme) = parse_theme(opts.theme.unwrap_or(EMPTY_THEME), spec)?;
                    opts.theme = Some(theme);
                    if base.is_some() {
                        opts.base_theme = base;
                    }
                }
            },
            "+c" | "--no-color" => {
                opts.theme = Some(NO_COLOR_THEME);
                opts.base_theme = Some(NO_COLOR_THEME);
            }
            "+2" | "--no-256" => opts.theme = Some(DEFAULT16),
            "--toggle-sort" => {
                parse_toggle_sort(&mut opts.keymap, args.required("key name required")?)?
            }
            "-d" | "--delimiter" => {
                opts.delimiter = delimiter_regexp(args.required("delimiter required")?)
            }
            "-n" | "--nth" => opts.nth = split_nth(args.required("nth expression required")?)?,
            "--with-nth" => {
                let expr = args.required("nth expression required")?;
                opts.with_nth = Some(nth_transformer(expr)?);
                opts.with_nth_expr = expr.into();
            }
            "--accept-nth" => {
                opts.accept_nth = Some(nth_transformer(args.required("nth expression required")?)?)
            }
            "-s" | "--sort" => opts.sort = args.optional_number(1)?,
            "--id-nth" => opts.id_nth = split_nth(args.required("nth expression required")?)?,
            "--no-id-nth" => opts.id_nth.clear(),
            "--tail" => {
                opts.tail = args.number("number of items to keep required")?;
                if opts.tail <= 0 {
                    return Err("number of items to keep must be a positive integer".into());
                }
            }
            "-m" | "--multi" => opts.multi = args.optional_number(MAX_MULTI)?,
            "--layout" => {
                opts.layout = parse_layout(
                    args.required("layout required (default / reverse / reverse-list)")?,
                )?
            }
            "--wrap" => {
                opts.wrap = true;
                match args.optional() {
                    None => {}
                    Some("char") => opts.wrap_word = false,
                    Some("word") => opts.wrap_word = true,
                    Some(s) => {
                        return Err(format!("invalid wrap mode: {s} (expected: char or word)"));
                    }
                }
            }
            "--no-wrap" => {
                opts.wrap = false;
                opts.wrap_word = false;
            }
            "--wrap-word" => {
                opts.wrap = true;
                opts.wrap_word = true;
            }
            "--wrap-sign" => opts.wrap_sign = Some(args.required("wrap sign required")?.into()),
            "--info" => {
                (opts.info_style, opts.info_prefix) =
                    parse_info_style(args.required("info style required")?)?
            }
            "--inline-info" => {
                opts.info_style = InfoStyle::Inline;
                opts.info_prefix = DEFAULT_INFO_PREFIX.into();
            }
            "--scrollbar" => opts.scrollbar = args.optional().map(str::to_owned),
            "--jump-labels" => {
                opts.jump_labels = args.required("label characters required")?.into();
                validate_jump_labels = true;
            }
            "--print0" => set_print_sep(opts, "\0"),
            "--no-print0" => set_print_sep(opts, "\n"),
            "--marker-multi-line" => {
                opts.marker_multi = Some(parse_marker_multi_line(first_line(
                    args.required("marker sign for multi-line entries required")?,
                ))?)
            }
            "--history" => {
                opts.history = Some(history_options(
                    args.required("history file path required")?,
                    history_max,
                )?)
            }
            "--history-size" => {
                let message = "history max size required";
                let n = args
                    .required(message)?
                    .parse::<i64>()
                    .map_err(|_| message)?;
                if n < 1 {
                    return Err("history max must be a positive integer".into());
                }
                history_max = n as usize;
                if let Some(history) = &mut opts.history {
                    history.max_size = history_max;
                }
            }
            "--header" => opts.header = str_lines(args.required("header string required")?),
            "--footer" => opts.footer = str_lines(args.required("footer string required")?),
            "--gap" => opts.gap = args.optional_number(1)?,
            "--gap-line" => opts.gap_line = args.optional().map(str::to_owned),
            "--preview-window" => {
                let message = if secondary {
                    "preview2 window layout required: [SIZE[%]]"
                } else {
                    "preview window layout required: [up|down|left|right|next][,SIZE[%]]"
                };
                let message = format!(
                    "{message}[,border-STYLE][,wrap][,cycle][,hidden][,+SCROLL[OFFSETS][/DENOM]][,~HEADER_LINES][,default]"
                );
                parse_preview_window_with_default(
                    preview,
                    args.required(&message)?,
                    secondary,
                    opts.default_border_shape,
                )?;
            }
            "--preview-border" => preview.border = args.border(opts.default_border_shape)?,
            "--preview-wrap-sign" => {
                *wrap_sign = Some(args.required("preview wrap sign required")?.into())
            }
            "--height" => {
                opts.height = parse_height(
                    args.required("height required: [~][-]HEIGHT[%]")?,
                    option_index,
                )?
            }
            "--min-height" => {
                let expr = args.required("minimum height required: HEIGHT[+]")?;
                let (auto, expr) = expr.strip_suffix('+').map_or((false, expr), |s| (true, s));
                let n = atoi(expr)
                    .ok()
                    .filter(|&n| n >= 0)
                    .ok_or("minimum height must be a non-negative integer")?;
                opts.min_height = if auto { -n } else { n };
            }
            "--list-border" => {
                let arg = args.optional();
                opts.list_border_shape = parse_border_with_default(
                    arg.unwrap_or(""),
                    arg.is_none(),
                    opts.default_border_shape,
                )?;
                if opts.list_border_shape == BorderShape::Line {
                    if arg.is_some() {
                        return Err("list border cannot be 'line'".into());
                    }
                    opts.list_border_shape = BorderShape::Rounded;
                }
            }
            "--border"
            | "--header-border"
            | "--header-lines-border"
            | "--footer-border"
            | "--input-border" => {
                let shape = match name {
                    "--border" => &mut opts.border_shape,
                    "--header-border" => &mut opts.header_border_shape,
                    "--header-lines-border" => &mut opts.header_lines_shape,
                    "--footer-border" => &mut opts.footer_border_shape,
                    _ => &mut opts.input_border_shape,
                };
                *shape = args.border(opts.default_border_shape)?;
            }
            "--list-label-pos"
            | "--border-label-pos"
            | "--header-label-pos"
            | "--footer-label-pos"
            | "--input-label-pos"
            | "--preview-label-pos" => {
                let (label, prefix) = match name {
                    "--list-label-pos" => (&mut opts.list_label, ""),
                    "--border-label-pos" => (&mut opts.border_label, ""),
                    "--header-label-pos" => (&mut opts.header_label, "header "),
                    "--footer-label-pos" => (&mut opts.footer_label, "footer "),
                    "--input-label-pos" => (&mut opts.input_label, "input "),
                    _ => (label, "preview "),
                };
                let message = format!(
                    "{prefix}label position required (positive or negative integer or 'center')"
                );
                parse_label_position(label, args.required(&message)?)?;
            }
            "--style" => apply_preset(
                opts,
                args.required("preset name required: [default|minimal|full[:BORDER_STYLE]]")?,
            )?,
            "--margin" | "--padding" => {
                let kind = &name[2..];
                let message = format!("{kind} required (TRBL / TB,RL / T,RL,B / T,R,B,L)");
                let value = parse_margin(kind, args.required(&message)?)?;
                if kind == "margin" {
                    opts.margin = value;
                } else {
                    opts.padding = value;
                }
            }
            "--listen" | "--listen-unsafe" => {
                opts.listen_addr = Some(
                    args.optional()
                        .map(parse_listen_address)
                        .transpose()?
                        .unwrap_or_default(),
                );
                opts.r#unsafe = arg == "--listen-unsafe";
            }
            "--no-listen" | "--no-listen-unsafe" => {
                opts.listen_addr = None;
                opts.r#unsafe = false;
            }
            "--walker" => {
                opts.walker_opts = parse_walker_opts(
                    args.required("walker options required [file][,dir][,follow][,hidden]")?,
                )?
            }
            "--walker-root" => opts.walker_root = args.dirs()?,
            "--walker-skip" => {
                opts.walker_skip = args
                    .required("directory names to ignore required")?
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            "--threads" => {
                opts.threads = args.number("number of threads required")?;
                if opts.threads < 0 {
                    return Err("--threads must be a positive integer".into());
                }
            }
            "--bench" => {
                let s = args.required("duration required (e.g. 3s, 500ms)")?;
                opts.bench = parse_duration(s)
                    .ok_or_else(|| format!("invalid duration for --bench: {s}"))?;
            }
            "--" => {}
            "--no-winpty" => opts.no_winpty = true,
            "--no-tmux" | "--no-popup" => opts.tmux = None,
            "--tty-default" => opts.tty_default = args.required("tty device name required")?.into(),
            "--no-tty-default" => opts.tty_default = String::new(),
            // Required when a caller redirects terminal input explicitly.
            "--force-tty-in" => opts.force_tty_in = true,
            "--no-force-tty-in" => opts.force_tty_in = false,
            "--proxy-script" => opts.proxy_script = args.required("")?.into(),
            "-x" | "--extended" => opts.extended = true,
            "-e" | "--exact" => opts.fuzzy = false,
            "+x" | "--no-extended" => opts.extended = false,
            "+e" | "--no-exact" => opts.fuzzy = true,
            "-q" | "--query" => opts.query = args.required("query string required")?.into(),
            "--literal" => opts.normalize = false,
            "--no-literal" => opts.normalize = true,
            "--enabled" | "--no-phony" => opts.phony = false,
            "--disabled" | "--phony" => opts.phony = true,
            "--no-input" => opts.inputless = true,
            "--freeze-left" => opts.freeze_left = args.number("number of fields required")?,
            "--freeze-right" => opts.freeze_right = args.number("number of fields required")?,
            "+s" | "--no-sort" => opts.sort = 0,
            "--raw" => opts.raw = true,
            "--no-raw" => opts.raw = false,
            "--track" => opts.track = TRACK_ENABLED,
            "--no-track" => opts.track = TRACK_DISABLED,
            "--tac" => opts.tac = true,
            "--no-tac" => opts.tac = false,
            "--no-tail" => opts.tail = 0,
            "--smart-case" => opts.case = Case::Smart,
            "-i" | "--ignore-case" => opts.case = Case::Ignore,
            "+i" | "--no-ignore-case" => opts.case = Case::Respect,
            "+m" | "--no-multi" => opts.multi = 0,
            "--ansi" => opts.ansi = true,
            "--no-ansi" => opts.ansi = false,
            "--no-mouse" => opts.mouse = false,
            "--black" => opts.black = true,
            "--no-black" => opts.black = false,
            "--bold" => opts.bold = true,
            "--no-bold" => opts.bold = false,
            "--reverse" => opts.layout = LayoutType::Reverse,
            "--no-reverse" => opts.layout = LayoutType::Default,
            "--cycle" => opts.cycle = true,
            "--highlight-line" => opts.cursor_line = true,
            "--no-highlight-line" => opts.cursor_line = false,
            "--no-cycle" => opts.cycle = false,
            "--no-wrap-word" => opts.wrap_word = false,
            "--multi-line" => opts.multi_line = true,
            "--no-multi-line" => opts.multi_line = false,
            "--keep-right" => opts.keep_right = true,
            "--no-keep-right" => opts.keep_right = false,
            "--hscroll" => opts.hscroll = true,
            "--no-hscroll" => opts.hscroll = false,
            "--hscroll-off" => opts.hscroll_off = args.number("hscroll offset required")?,
            "--scroll-off" => opts.scroll_off = args.number("scroll offset required")?,
            "--filepath-word" => opts.file_word = true,
            "--no-filepath-word" => opts.file_word = false,
            "--info-command" => opts.info_command = args.required("info command required")?.into(),
            "--no-info-command" => opts.info_command = String::new(),
            "--no-info" => opts.info_style = InfoStyle::Hidden,
            "--spinner" => {
                opts.spinner =
                    Some(first_line(args.required("spinner characters required")?).into())
            }
            "--no-spinner" => opts.spinner = Some(String::new()),
            "--no-inline-info" => opts.info_style = InfoStyle::Default,
            "--separator" => {
                opts.separator = Some(args.required("separator character required")?.into())
            }
            "--no-separator" => opts.separator = Some(String::new()),
            "--ghost" => opts.ghost = args.required("ghost text required")?.into(),
            "--no-scrollbar" => opts.scrollbar = Some(String::new()),
            "-1" | "--select-1" => opts.select1 = true,
            "+1" | "--no-select-1" => opts.select1 = false,
            "-0" | "--exit-0" => opts.exit0 = true,
            "+0" | "--no-exit-0" => opts.exit0 = false,
            "--read0" => opts.read_zero = true,
            "--no-read0" => opts.read_zero = false,
            "--print-query" => opts.print_query = true,
            "--no-print-query" => opts.print_query = false,
            "--prompt" => opts.prompt = args.required("prompt string required")?.into(),
            "--gutter" => {
                opts.gutter = Some(first_line(args.required("gutter character required")?).into())
            }
            "--gutter-raw" => {
                opts.gutter_raw = Some(
                    first_line(args.required("gutter character for raw mode required")?).into(),
                )
            }
            "--pointer" => {
                opts.pointer = Some(first_line(args.required("pointer sign required")?).into())
            }
            "--marker" => {
                opts.marker = Some(first_line(args.required("marker sign required")?).into())
            }
            "--sync" => opts.sync = true,
            "--no-sync" | "--async" => opts.sync = false,
            "--no-history" => opts.history = None,
            "--no-header" => opts.header = Vec::new(),
            "--no-header-lines" => opts.header_lines = 0,
            "--header-lines" => {
                opts.header_lines = args.number("number of header lines required")?
            }
            "--no-footer" => opts.footer = Vec::new(),
            "--header-first" => opts.header_first = true,
            "--no-header-first" => opts.header_first = false,
            "--no-gap" => opts.gap = 0,
            "--no-gap-line" => opts.gap_line = Some(String::new()),
            "--ellipsis" => {
                opts.ellipsis = Some(first_line(args.required("ellipsis string required")?).into())
            }
            "--preview" => preview.command = args.required("preview command required")?.into(),
            "--no-preview" => preview.command = String::new(),
            "--no-preview-border" => preview.border = BorderShape::None,
            "--no-height" => opts.height = HeightSpec::default(),
            "--no-margin" => opts.margin = [SizeSpec::default(); 4],
            "--no-padding" => opts.padding = [SizeSpec::default(); 4],
            "--no-border" => opts.border_shape = BorderShape::None,
            "--no-list-border" => opts.list_border_shape = BorderShape::None,
            "--no-list-label" => opts.list_label.label = String::new(),
            "--list-label" => opts.list_label.label = args.required("label required")?.into(),
            "--no-header-border" => opts.header_border_shape = BorderShape::None,
            "--no-header-lines-border" => opts.header_lines_shape = BorderShape::Undefined,
            "--no-header-label" => opts.header_label.label = String::new(),
            "--header-label" => {
                opts.header_label.label = args.required("header label required")?.into()
            }
            "--no-footer-border" => opts.footer_border_shape = BorderShape::None,
            "--no-footer-label" => opts.footer_label.label = String::new(),
            "--footer-label" => {
                opts.footer_label.label = args.required("footer label required")?.into()
            }
            "--no-input-border" => opts.input_border_shape = BorderShape::None,
            "--no-input-label" => opts.input_label.label = String::new(),
            "--input-label" => {
                opts.input_label.label = args.required("input label required")?.into()
            }
            "--no-border-label" => opts.border_label.label = String::new(),
            "--border-label" => opts.border_label.label = args.required("label required")?.into(),
            "--no-preview-label" => label.label = String::new(),
            "--preview-label" => label.label = args.required("preview label required")?.into(),
            "--no-unicode" => opts.unicode = false,
            "--unicode" => opts.unicode = true,
            "--ambidouble" => opts.ambidouble = true,
            "--no-ambidouble" => opts.ambidouble = false,
            "--tabstop" => opts.tabstop = args.number("tab stop required")?,
            "--with-shell" => {
                opts.with_shell = args.required("shell command and flags required")?.into()
            }
            "--clear" => opts.clear_on_exit = true,
            "--no-clear" => opts.clear_on_exit = false,
            _ => {
                if let Some(value) = arg.strip_prefix("-q") {
                    opts.query = value.into();
                } else if let Some(value) = arg.strip_prefix("-f") {
                    opts.filter = Some(value.into());
                } else if let Some(value) = arg.strip_prefix("-d") {
                    opts.delimiter = delimiter_regexp(value);
                } else if let Some(value) = arg.strip_prefix("-n") {
                    opts.nth = split_nth(value)?;
                } else if arg.starts_with("-s") {
                    opts.sort = 1;
                } else if let Some(value) = arg.strip_prefix("-m") {
                    opts.multi = atoi(value)?;
                } else {
                    return Err(format!("unknown option: {arg}"));
                }
            }
        }
        if let Some(value) = args.inline {
            return Err(format!("unexpected value for {arg}: {value}"));
        }
    }
    *index += all_args.len() as i32;
    if opts.header_lines < 0 {
        return Err("header lines must be a non-negative integer".into());
    }
    if opts.hscroll_off < 0 {
        return Err("hscroll offset must be a non-negative integer".into());
    }
    if opts.scroll_off < 0 {
        return Err("scroll offset must be a non-negative integer".into());
    }
    if opts.tabstop < 1 {
        return Err("tab stop must be a positive integer".into());
    }
    if opts.jump_labels.is_empty() {
        return Err("empty jump labels".into());
    }
    if opts.freeze_left < 0 || opts.freeze_right < 0 {
        return Err("number of fields to freeze must be a non-negative integer".into());
    }
    if validate_jump_labels && opts.jump_labels.bytes().any(|b| !(32..=126).contains(&b)) {
        return Err("non-ascii jump labels are not allowed".into());
    }
    Ok(())
}

pub fn apply_preset(opts: &mut Options, preset: &str) -> Result<(), String> {
    use BorderShape::{Line, Undefined};
    opts.default_border_shape = DEFAULT_BORDER_SHAPE;
    match go_lower(preset).as_str() {
        "default" | "minimal" => {
            let minimal = preset.eq_ignore_ascii_case("minimal");
            opts.list_border_shape = Undefined;
            opts.input_border_shape = Undefined;
            opts.header_border_shape = Undefined;
            opts.footer_border_shape = if minimal { Line } else { Undefined };
            opts.preview.border = if minimal {
                Line
            } else {
                opts.default_border_shape
            };
            opts.preview.info = !minimal;
            opts.info_style = InfoStyle::Default;
            if minimal {
                opts.gutter = Some(" ".into());
            }
            opts.separator = minimal.then(String::new);
            opts.scrollbar = minimal.then(String::new);
            opts.cursor_line = false;
        }
        _ => {
            let (kind, border) = preset.split_once(':').unwrap_or((preset, ""));
            if kind != "full" {
                return Err(format!("unsupported style preset: {preset}"));
            }
            if !border.is_empty() {
                opts.default_border_shape = parse_border(border, false)?;
            }
            let border = opts.default_border_shape;
            if border != Line {
                opts.list_border_shape = border;
            }
            opts.input_border_shape = border;
            opts.header_border_shape = border;
            opts.footer_border_shape = border;
            opts.preview.border = border;
            if border == Line {
                opts.border_shape = border;
            }
            opts.preview.info = true;
            opts.info_style = InfoStyle::InlineRight;
            opts.separator = None;
            opts.scrollbar = None;
            opts.cursor_line = true;
        }
    }
    opts.theme.get_or_insert(EMPTY_THEME).gutter = ColorAttr::new();
    opts.preview2.border = opts.preview.border;
    opts.preview2.info = opts.preview.info;
    Ok(())
}
