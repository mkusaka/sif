use std::io;
use std::process::{Command, Stdio};

use crate::options::{Options, WindowPosition};
use crate::proxy::{PaneZoomer, escape_single_quote, popup_arg_str, run_proxy, shell_quote};
use crate::proxy_unix::sh;
use crate::tmux::{native_border, no_border_specified, plain_label, size_arg};

pub const ZELLIJ_BORDER_LABEL_ENV: &str = "__FZF_INTERNAL_ZELLIJ_LABEL_PANE";
pub const ZELLIJ_ZOOM_ENV: &str = "__FZF_INTERNAL_ZELLIJ_ZOOM_PANE";

/// Unlike tmux, Zellij keeps the fullscreen state of the other panes.
pub struct ZellijZoom {
    pub pane: String,
}

impl PaneZoomer for ZellijZoom {
    fn toggle(&mut self) {
        // Errors are ignored: the pane may be gone.
        let _ = Command::new("zellij")
            .args(["action", "toggle-fullscreen", "-p", &self.pane])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn restore(&mut self) {}
}

pub fn set_zellij_border_label(pane: &str, label: &str) {
    let label = plain_label(label);
    // '--' keeps a leading hyphen from being parsed as a flag.
    let _ = Command::new("zellij")
        .args(["action", "rename-pane", "-p", pane, "--", &label])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn run_zellij(args: &[String], opts: &mut Options) -> io::Result<i32> {
    // Use the native border by default so the pane can be moved and resized.
    if native_border(opts) {
        opts.tmux.as_mut().expect("popup options").border = true;
    }
    let (arg_str, dir) = popup_arg_str(args, opts);
    let tmux = opts.tmux.expect("popup options");
    let mut command = Command::new("zellij");
    command
        .args([
            "run",
            "--floating",
            "--close-on-exit",
            "--block-until-exit",
            "--cwd",
        ])
        .arg(dir);
    let owns_label = tmux.border && no_border_specified(opts);
    if !tmux.border {
        command.args(["--borderless", "true"]);
    } else {
        // Use the native label unless fzf draws its own border. Passing an empty name
        // suppresses the default name (the running command). A leading hyphen requires '='.
        let label = if owns_label {
            plain_label(&opts.border_label.label)
        } else {
            String::new()
        };
        command.arg(format!("--name={label}"));
    }
    let placement: &[_] = match tmux.position {
        WindowPosition::Up => &["-y", "0"],
        WindowPosition::Down => &["-y", "9999"],
        WindowPosition::Left => &["-x", "0"],
        WindowPosition::Right => &["-x", "9999"],
        _ => &[], // Zellij centers panes by default.
    };
    command.args(placement).args([
        "--width",
        &size_arg(tmux.width),
        "--height",
        &size_arg(tmux.height),
        "--",
    ]);
    run_proxy(
        &arg_str,
        |temp, need_bash| {
            let shell = sh(need_bash);
            // The pane command sets its own environment. exec avoids a lingering shell.
            let mut exports = format!(r#"export {ZELLIJ_ZOOM_ENV}="$ZELLIJ_PANE_ID"; "#);
            if owns_label {
                exports.push_str(&format!(
                    r#"export {ZELLIJ_BORDER_LABEL_ENV}="$ZELLIJ_PANE_ID"; "#
                ));
            }
            let mut script =
                std::ffi::OsString::from(format!("{exports}exec {} ", escape_single_quote(shell)));
            script.push(shell_quote(temp.as_os_str()));
            command.args([shell, "-c"]).arg(script);
            Ok(command)
        },
        opts,
        true,
    )
}
