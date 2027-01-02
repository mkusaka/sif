use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::{Command, Stdio};

use sif_tui::BorderShape;

use crate::ansi::extract_color;
use crate::options::{Options, SizeSpec, WindowPosition};
use crate::proxy::{
    PaneZoomer, TempPath, escape_single_quote, popup_arg_str, run_proxy, shell_quote,
};
use crate::proxy_unix::sh;

const TMUX_BORDER_LABEL_OPTION: &str = "@fzf-border-label";
pub const TMUX_BORDER_LABEL_ENV: &str = "__FZF_INTERNAL_TMUX_LABEL_PANE";
pub const TMUX_ZOOM_ENV: &str = "__FZF_INTERNAL_TMUX_ZOOM_PANES";

/// Window size and whether its floating panes can stay above a zoomed pane.
pub fn tmux_floating_pane_info() -> Option<(i32, i32, bool)> {
    // A blocking run-shell suspends key processing; use a popup outside a pane.
    let target = std::env::var_os("TMUX_PANE").filter(|target| !target.is_empty())?;
    // Check output instead of just exit status: old tmux releases produce empty output.
    let out = Command::new("tmux")
        .args(["display-message", "-p", "-t"])
        .arg(target)
        .args([
            "#{window_width} #{window_height}",
            ";",
            "list-commands",
            "new-pane",
        ])
        .output()
        .ok()?;
    let output = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || !output.contains("new-pane") {
        return None;
    }
    let mut tokens = output.split_whitespace();
    let width = tokens.next()?.parse().ok()?;
    let height = tokens.next()?.parse().ok()?;
    if width < 3 || height < 3 {
        return None;
    }
    // The flag group of new-pane usage includes -A starting with tmux 3.8.
    let over_zoom = output.lines().any(|line| {
        line.split_once("new-pane").is_some_and(|(_, flags)| {
            flags.split("[-").skip(1).any(|group| {
                group
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .any(|flag| flag == b'A')
            })
        })
    });
    Some((width, height, over_zoom))
}

// Unused by sif: `escape_tmux_format` escapes the separator in the same pass. Kept for its Go test;
// see the note in `sif_util`.
/// tmux ends a command at an argument ending in ';', so escape that separator.
pub fn escape_tmux_separator(text: &str) -> String {
    text.strip_suffix(';')
        .map_or_else(|| text.to_owned(), |prefix| format!(r"{prefix}\;"))
}

/// Double '#' to prevent format expansion and style interpretation.
pub fn escape_tmux_format(text: &str) -> String {
    String::from_utf8(crate::kernels::escape_tmux_bytes(text.as_bytes())).unwrap()
}

fn escape_tmux_path(path: &Path) -> OsString {
    OsString::from_vec(crate::kernels::escape_tmux_bytes(
        path.as_os_str().as_bytes(),
    ))
}

/// Zooms the floating pane, preserving the originating pane's zoom state.
pub struct TmuxZoom {
    pane: String,
    origin: String,
    origin_zoomed: bool,
}

impl TmuxZoom {
    pub fn new(env: &str) -> Option<Self> {
        let mut panes = env.split_whitespace();
        let pane = panes.next()?.to_owned();
        let origin = panes.next()?.to_owned();
        panes.next().is_none().then_some(Self {
            pane,
            origin,
            origin_zoomed: false,
        })
    }

    fn update(&mut self, next: impl FnOnce(bool) -> bool) {
        let Ok(display) = Command::new("tmux")
            .args([
                "display-message",
                "-p",
                "-t",
                &self.pane,
                "#{pane_floating_flag} #{window_zoomed_flag}",
            ])
            .output()
        else {
            return;
        };
        if !display.status.success() {
            return;
        }
        let output = String::from_utf8_lossy(&display.stdout);
        let (floating, window_zoomed) =
            output.trim().split_once(' ').unwrap_or((output.trim(), ""));
        let zoomed = floating == "0" && window_zoomed == "1";
        if next(zoomed) == zoomed {
            return;
        }
        let mut command = Command::new("tmux");
        command.args(["resize-pane", "-Z", "-t", &self.pane]);
        if !zoomed {
            self.origin_zoomed = window_zoomed == "1";
            if self.origin_zoomed {
                // The first resize unzooms the other pane.
                command.args([";", "resize-pane", "-Z", "-t", &self.pane]);
            }
        } else if self.origin_zoomed {
            self.origin_zoomed = false;
            command.args([";", "resize-pane", "-Z", "-t", &self.origin]);
        }
        // Errors are ignored: the pane may be gone.
        let _ = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

impl PaneZoomer for TmuxZoom {
    fn toggle(&mut self) {
        self.update(|zoomed| !zoomed);
    }

    fn restore(&mut self) {
        if self.origin_zoomed {
            self.update(|_| false);
        }
    }
}

pub(crate) fn plain_label(label: &str) -> String {
    let (label, _, _) = extract_color(label.as_bytes(), None, None);
    // Invalid UTF-8 in a label is possible if an escape sequence separates bytes.
    String::from_utf8_lossy(&label).into_owned()
}

pub fn set_tmux_border_label(pane: &str, label: &str) {
    let label = escape_tmux_format(&plain_label(label));
    let _ = Command::new("tmux")
        .args([
            "set-option",
            "-p",
            "-t",
            pane,
            TMUX_BORDER_LABEL_OPTION,
            &label,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Clamp the total footprint (including border) to between three cells and the window size.
pub fn tmux_dim(spec: SizeSpec, window: i32) -> i32 {
    crate::kernels::tmux_cells(spec.size as i64, window, spec.percent)
}

pub(crate) fn size_arg(spec: SizeSpec) -> String {
    format!(
        "{}{}",
        spec.size as i64,
        if spec.percent { "%" } else { "" }
    )
}

pub fn no_border_specified(opts: &Options) -> bool {
    matches!(
        opts.border_shape,
        BorderShape::Undefined | BorderShape::Line | BorderShape::None
    )
}

/// A native floating pane border also allows moving and resizing the pane.
pub fn native_border(opts: &Options) -> bool {
    opts.tmux.is_some_and(|tmux| tmux.border) || no_border_specified(opts)
}

pub fn run_tmux(args: &[String], opts: &mut Options) -> io::Result<i32> {
    if native_border(opts)
        && let Some((width, height, over_zoom)) = tmux_floating_pane_info()
    {
        opts.tmux.as_mut().expect("tmux options").border = true;
        let (arg_str, dir) = popup_arg_str(args, opts);
        return run_tmux_floating_pane(&arg_str, &dir, width, height, over_zoom, opts);
    }
    let (arg_str, dir) = popup_arg_str(args, opts);
    let tmux = opts.tmux.expect("tmux options");
    let mut command = Command::new("tmux");
    command
        .args(["display-popup", "-E", "-d"])
        .arg(escape_tmux_path(&dir));
    if !tmux.border {
        command.arg("-B");
    }
    let placement: &[_] = match tmux.position {
        WindowPosition::Up => &["-xC", "-y0"],
        WindowPosition::Down => &["-xC", "-y9999"],
        WindowPosition::Left => &["-x0", "-yC"],
        WindowPosition::Right => &["-xR", "-yC"],
        WindowPosition::Center => &["-xC", "-yC"],
        WindowPosition::Next => &[],
    };
    command.args(placement).args([
        format!("-w{}", size_arg(tmux.width)),
        format!("-h{}", size_arg(tmux.height)),
    ]);
    run_proxy(
        &arg_str,
        |temp, need_bash| {
            command.arg(sh(need_bash)).arg(temp);
            Ok(command)
        },
        opts,
        true,
    )
}

fn join_os(parts: &[&OsStr]) -> OsString {
    let mut result = OsString::new();
    for part in parts {
        result.push(part);
    }
    result
}

fn run_tmux_floating_pane(
    arg_str: &str,
    dir: &Path,
    window_width: i32,
    window_height: i32,
    over_zoom: bool,
    opts: &mut Options,
) -> io::Result<i32> {
    let tmux = opts.tmux.expect("tmux options");
    // Floating pane geometry is the content area. Treat the requested size as the total footprint.
    let width = tmux_dim(tmux.width, window_width);
    let height = tmux_dim(tmux.height, window_height);
    let mut x = (window_width - width) / 2 + 1;
    let mut y = (window_height - height) / 2 + 1;
    match tmux.position {
        WindowPosition::Up => y = 1,
        WindowPosition::Down => y = window_height - height + 1,
        WindowPosition::Left => x = 1,
        WindowPosition::Right => x = window_width - width + 1,
        _ => (),
    }
    let owns_label = no_border_specified(opts);
    let label = if owns_label {
        plain_label(&opts.border_label.label)
    } else {
        String::new()
    };
    let mut code_path = None;
    run_proxy(
        arg_str,
        |temp, need_bash| {
            let wrapper = sh(need_bash);
            let target = std::env::var("TMUX_PANE").unwrap_or_default();
            let mut signal = OsString::from("fzf-");
            signal.push(temp.file_name().unwrap_or_default());
            let signal = shell_quote(&signal);
            // Unlike display-popup, new-pane does not block or propagate exit status. A pane
            // signals a wait-for channel, and writes the status to a pre-created temporary file.
            let code = TempPath::with_suffix(temp, ".code")?;
            let quoted_code = shell_quote(code.0.as_os_str());
            code_path = Some(code);
            // Set pane options in the pane itself, before fzf, and always close on exit.
            let mut setup = format!(
                r#"tmux set-option -p -t "$TMUX_PANE" remain-on-exit off 2> /dev/null; export {TMUX_ZOOM_ENV}="$TMUX_PANE "{}; "#,
                escape_single_quote(&target)
            );
            setup.push_str(&format!(r#"tmux set-option -p -t "$TMUX_PANE" {TMUX_BORDER_LABEL_OPTION} {} 2> /dev/null; tmux set-option -p -t "$TMUX_PANE" pane-border-format '#{{{TMUX_BORDER_LABEL_OPTION}}}' 2> /dev/null; "#, escape_single_quote(&escape_tmux_format(&label))));
            if owns_label {
                setup.push_str(&format!(r#"export {TMUX_BORDER_LABEL_ENV}="$TMUX_PANE"; "#));
            }
            let pane = join_os(&[
                OsStr::new(&format!("{setup}{} ", escape_single_quote(wrapper))),
                &shell_quote(temp.as_os_str()),
                OsStr::new("; echo $? > "),
                &quoted_code,
                OsStr::new("; tmux wait-for -S "),
                &signal,
            ]);
            let new_pane = if over_zoom {
                "tmux new-pane -A".to_owned()
            } else {
                // Creating a floating pane over a zoomed window crashes tmux 3.7b.
                format!(
                    "tmux if -F -t {} '#{{window_zoomed_flag}}' {} ';' new-pane",
                    escape_single_quote(&target),
                    escape_single_quote(&format!("resize-pane -Z -t {target}"))
                )
            };
            let pane_start = format!(
                "{new_pane} -P -F '#{{pane_id}}' -t {} -c ",
                escape_single_quote(&target)
            );
            let pane_geometry = format!(
                " -x {} -y {} -X {x} -Y {y} {} -c ",
                width - 2,
                height - 2,
                escape_single_quote(wrapper)
            );
            let new_pane = join_os(&[
                OsStr::new(&pane_start),
                &shell_quote(&escape_tmux_path(dir)),
                OsStr::new(&pane_geometry),
                &shell_quote(&pane),
            ]);
            // A watchdog signals the same channel if the pane is closed abnormally.
            // has-session fails when the target pane is gone; display-message does not.
            // The interruptible wait lets the trap close the pane if the proxy dies.
            let script = join_os(&[
                OsStr::new(
                    "trap '[ -n \"$id\" ] && tmux kill-pane -t \"$id\" 2> /dev/null' INT TERM HUP\nid=$(",
                ),
                &new_pane,
                OsStr::new(") || { status=$?; rm -f "),
                &quoted_code,
                OsStr::new(
                    "; exit \"$status\"; }\n{ while tmux has-session -t \"$id\" 2> /dev/null; do sleep 1; done; tmux wait-for -S ",
                ),
                &signal,
                OsStr::new("; } &\nwatchdog=$!\ntmux wait-for "),
                &signal,
                OsStr::new(
                    " &\nwaiter=$!\nwait \"$waiter\"\nkill \"$watchdog\" \"$waiter\" 2> /dev/null\nwait 2> /dev/null\nif [ -s ",
                ),
                &quoted_code,
                OsStr::new(" ]; then code=$(cat "),
                &quoted_code,
                OsStr::new("); else code=130; fi\nrm -f "),
                &quoted_code,
                OsStr::new("\nexit \"$code\""),
            ]);
            let mut cmd = Command::new(wrapper);
            cmd.arg("-c").arg(script);
            Ok(cmd)
        },
        opts,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_tmux_format() {
        for (given, expected) in [
            ("", ""),
            (" fzf ", " fzf "),
            ("100%", "100%"),
            ("#[fg=red]x", "##[fg=red]x"),
            ("#{pane_id}", "##{pane_id}"),
            (" C# notes #S ", " C## notes ##S "),
            (";", r"\;"),
            ("; rm", "; rm"),
            ("C#;", r"C##\;"),
        ] {
            assert_eq!(super::escape_tmux_format(given), expected);
            assert_eq!(escape_tmux_path(Path::new(given)), expected);
        }
        // Unix paths can contain non-UTF-8 bytes, which Go passes through.
        let path = Path::new(OsStr::from_bytes(b"notes/\xff#{pane_id};"));
        assert_eq!(
            escape_tmux_path(path).as_bytes(),
            b"notes/\xff##{pane_id}\\;"
        );
    }

    #[test]
    fn floating_pane_size_is_clamped_to_the_window_and_has_room_for_borders() {
        for (size, percent, window, expected) in [
            (50.0, true, 81, 40),
            (90.0, false, 81, 81),
            (40.0, false, 81, 40),
            (1.0, true, 81, 3),
        ] {
            assert_eq!(tmux_dim(SizeSpec { size, percent }, window), expected);
        }
    }

    #[test]
    fn escape_tmux_separator() {
        for (given, expected) in [
            ("", ""),
            (" fzf ", " fzf "),
            ("#", "#"),
            ("#{pane_id}", "#{pane_id}"),
            ("100%", "100%"),
            (";", r"\;"),
            ("abc;", r"abc\;"),
            (";;", r";\;"),
            (r"foo\;", r"foo\\;"),
            ("; rm", "; rm"),
            (" ; ", " ; "),
            ("a;b", "a;b"),
        ] {
            assert_eq!(super::escape_tmux_separator(given), expected);
        }
    }
}
