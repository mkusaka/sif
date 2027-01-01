#![cfg(unix)]

use sif_util::{Executor, kill_command, read, set_nonblock};
use std::env;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

#[test]
fn nushell_quote_entry() {
    let x = Executor::new("/usr/bin/nu -c");
    for (entry, expected) in [
        (r"x'; touch pwn; 'y", r#""x'; touch pwn; 'y""#),
        (r#"x"; touch pwn; "y"#, r#""x\"; touch pwn; \"y""#),
        (r"a\", r#""a\\""#),
        (r"\n $env.HOME (ls)", r#""\\n $env.HOME (ls)""#),
    ] {
        assert_eq!(x.quote_entry(entry), expected, "{entry:?}");
    }

    let x = Executor::new("nu -c");
    if let Err(error) = x.exec_command("", false) {
        // As in the Go test, this part requires the optional external shell.
        eprintln!("Nushell not found; cannot check execution round trips: {error}");
        return;
    }
    for entry in [
        r"x'; print pwn; 'y",
        r#"x"; print pwn; "y"#,
        r"a\",
        r"\n",
        r#"\""#,
        "''",
        "$env.HOME",
        "$(pwd)",
        "(ls)",
        "{x}",
        "a\nb\tc\rd\x1be",
        "한글 🌑",
    ] {
        let out = x
            .exec_command(format!("print -n {}", x.quote_entry(entry)), false)
            .unwrap()
            .output()
            .unwrap();
        assert!(out.status.success(), "{entry:?}: {:?}", out.stderr);
        assert_eq!(out.stdout, entry.as_bytes(), "{entry:?}");
    }
}

#[test]
fn posix_and_fish_quotes() {
    let x = Executor::new("sh -c");
    let entry = b"a'\"\\\n$(printf wrong)\xff";
    let mut command = b"printf %s ".to_vec();
    command.extend(x.quote_entry_bytes(entry).into_vec());
    let output = x
        .exec_command(OsString::from_vec(command), false)
        .unwrap()
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, entry);

    let fish = Executor::new("fish -c");
    assert_eq!(fish.quote_entry("a'\\\"$x"), "'a\\'\\\\\"$x'");
}

#[test]
fn shell_words_preserve_go_argument_rules() {
    let x = Executor::new(
        r#"sh -c "a b" '' a\tb\nc "$HOME" `literal text` $(no expansion) #literal 2>ignored"#,
    );
    let command = x.exec_command("last", false).unwrap();
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(
        args,
        [
            "-c",
            "a b",
            "",
            "a\tb\nc",
            "$HOME",
            "`literal text`",
            "$(no expansion)",
            "#literal",
            "last"
        ]
    );

    let x = Executor::new("sh -c (");
    // Malformed quoting falls back to SHELL with the standard -c flag.
    assert!(
        x.exec_command("last", false)
            .unwrap()
            .get_args()
            .eq(["-c", "last"])
    );
}

#[test]
fn kill_process_group() {
    let mut child = Executor::new("sh -c")
        .exec_command(
            "(sleep 3; printf 'descendant survived\\n') & printf 'ready\\n'; wait",
            true,
        )
        .unwrap()
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ready = String::new();
    stdout.read_line(&mut ready).unwrap();
    assert_eq!(ready, "ready\n");
    kill_command(&child).unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
    let mut trailing = Vec::new();
    stdout.read_to_end(&mut trailing).unwrap();
    assert!(trailing.is_empty());
}

#[test]
fn nonblocking_read() {
    let (reader, mut writer) = UnixStream::pair().unwrap();
    set_nonblock(&reader, true).unwrap();
    let mut buf = [0; 4];
    assert_eq!(
        read(reader.as_fd(), &mut buf).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    set_nonblock(&reader, false).unwrap();
    writer.write_all(b"test").unwrap();
    assert_eq!(read(reader.as_fd(), &mut buf).unwrap(), 4);
    assert_eq!(&buf, b"test");
}

#[test]
fn become_replaces_stdin_and_uses_last_env_value() {
    let out = become_probe("exec");
    assert!(out.status.success(), "{:?}", out.stderr);
    assert!(out.stdout.ends_with(b"new:redirected"), "{:?}", out.stdout);
}

#[test]
fn become_missing_shell_exits_127() {
    let out = become_probe("missing");
    assert_eq!(out.status.code(), Some(127));
    assert!(out.stderr.starts_with(b"fzf (become): exec: "));
}

fn become_probe(action: &str) -> std::process::Output {
    Command::new(env::current_exe().unwrap())
        .args(["--exact", "become_helper", "--nocapture"])
        .env("SIF_TEST_BECOME", action)
        .output()
        .unwrap()
}

#[test]
fn become_helper() {
    let Ok(action) = env::var("SIF_TEST_BECOME") else {
        return;
    };
    let (stdin, mut writer) = UnixStream::pair().unwrap();
    writer.write_all(b"redirected\n").unwrap();
    drop(writer);
    let shell = if action == "missing" {
        "/nonexistent/sif-test-shell -c"
    } else {
        "sh -c"
    };
    let err = Executor::new(shell)
        .r#become(
            &stdin,
            &[
                "SIF_TEST_VALUE=old",
                "SIF_TEST_VALUE=new",
                "SIF_TEST_VALUE=bad\0",
            ],
            "IFS= read -r value; printf '%s:%s' \"$SIF_TEST_VALUE\" \"$value\"",
        )
        .unwrap_err();
    panic!("become failed: {err}");
}
