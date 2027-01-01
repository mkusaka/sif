use std::{
    io::{self, Write},
    process::ExitCode,
};

use sif_core::{
    constants::{EXIT_ERROR, EXIT_OK},
    filter::run_filter,
    options::{USAGE, parse_options, post_process_options},
};

fn run() -> Result<i32, String> {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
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
    let mut opts = parse_options(true, &args)?;
    if opts.help {
        print!("{USAGE}");
        return Ok(EXIT_OK);
    }
    if opts.version {
        println!("sif {}", env!("CARGO_PKG_VERSION"));
        return Ok(EXIT_OK);
    }
    if opts.filter.is_some() {
        post_process_options(&mut opts);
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
        return run_filter(opts).map_err(|err| err.to_string());
    }
    Err("interactive mode is not available; use --filter".into())
}

fn main() -> ExitCode {
    let code = match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{err}");
            EXIT_ERROR
        }
    };
    ExitCode::from(code as u8)
}
