#![allow(unsafe_code)] // Capture native pane settings before spawning any threads.

use std::{
    io::{self, Write},
    process::{Command, ExitCode, Stdio},
};

use sif_core::{
    constants::{EXIT_ERROR, EXIT_OK},
    coordinator::run_interactive,
    filter::run_filter,
    functions::{remove_files, write_temporary_file},
    options::{USAGE, parse_options, post_process_options},
    proxy::NativePaneEnv,
    tmux::run_tmux,
    zellij::run_zellij,
};

const VERSION: &str = "0.77";
const REVISION: &str = "devel";
const MAN_PAGE: &str = include_str!("../man/man1/fzf.1");

fn print_script(label: &str, content: &str) {
    println!("### {label} ###\n{}\n### end: {label} ###", content.trim());
}

fn print_man_page() {
    if let Ok(file) = write_temporary_file(&[MAN_PAGE], b"\n") {
        let status = Command::new("man")
            .arg(&file)
            .stderr(Stdio::null())
            .status();
        remove_files(&[file]);
        if status.is_ok_and(|status| status.success()) {
            return;
        }
    }
    print!("{MAN_PAGE}");
}

fn run() -> Result<i32, String> {
    #[cfg(feature = "profiling")]
    let options_span = sif_util::trace::span("startup_parse_options");
    let args: Vec<_> = std::env::args_os()
        .map(|arg| {
            let mut text = String::new();
            for chunk in arg.as_encoded_bytes().utf8_chunks() {
                text.push_str(chunk.valid());
                text.extend(std::iter::repeat_n(
                    char::REPLACEMENT_CHARACTER,
                    chunk.invalid().len(),
                ));
            }
            text
        })
        .collect();
    let mut opts = parse_options(true, args.get(1..).unwrap_or_default())?;
    #[cfg(feature = "profiling")]
    drop(options_span);
    macro_rules! print_shell {
        ($shell:literal) => {
            print_script(
                concat!("key-bindings.", $shell),
                include_str!(concat!("../shell/key-bindings.", $shell)),
            );
            print_script(
                concat!("completion.", $shell),
                include_str!(concat!("../shell/completion.", $shell)),
            );
            return Ok(EXIT_OK);
        };
    }
    if opts.bash {
        print_shell!("bash");
    }
    if opts.zsh {
        print_shell!("zsh");
    }
    if opts.fish {
        print_shell!("fish");
    }
    if opts.nushell {
        print_shell!("nu");
    }
    if opts.help {
        print!("{USAGE}");
        return Ok(EXIT_OK);
    }
    if opts.version {
        println!("{VERSION} ({REVISION})");
        return Ok(EXIT_OK);
    }
    if opts.man {
        print_man_page();
        return Ok(EXIT_OK);
    }
    if opts.filter.is_none() {
        let env = |name: &str| std::env::var(name).ok();
        if opts.use_tmux(&env) {
            return run_tmux(&args, &mut opts).map_err(|err| err.to_string());
        }
        if opts.use_zellij(&env) {
            return run_zellij(&args, &mut opts).map_err(|err| err.to_string());
        }
    }
    #[cfg(feature = "profiling")]
    let options_span = sif_util::trace::span("startup_post_process_options");
    post_process_options(&mut opts);
    #[cfg(feature = "profiling")]
    drop(options_span);
    if opts.print_sep == "\0" {
        // Stdout's line writer doesn't flush for NUL-delimited records.
        opts.printer = Box::new(|line| {
            let mut out = io::stdout().lock();
            let _ = out
                .write_all(line)
                .and_then(|()| out.write_all(b"\0"))
                .and_then(|()| out.flush());
        });
    }
    let result = if opts.filter.is_some() {
        run_filter(opts)
    } else {
        // SAFETY: The binary is still single-threaded; terminal and reader startup follow this.
        let native_pane = unsafe { NativePaneEnv::take() };
        run_interactive(opts, &native_pane)
    };
    result.map_err(|err| err.to_string())
}

fn main() -> ExitCode {
    #[cfg(feature = "profiling")]
    let trace = match sif_util::trace::Session::from_env() {
        Ok(trace) => trace,
        Err(err) => {
            eprintln!("SIF_TRACE: {err}");
            return ExitCode::from(EXIT_ERROR as u8);
        }
    };
    let code = match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{err}");
            EXIT_ERROR
        }
    };
    #[cfg(feature = "profiling")]
    if let Some(trace) = trace
        && let Err(err) = trace.finish()
    {
        eprintln!("SIF_TRACE: {err}");
        return ExitCode::from(EXIT_ERROR as u8);
    }
    ExitCode::from(code as u8)
}
