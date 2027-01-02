use super::*;
use std::io::Write;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

#[test]
fn command_environment_replaces_instead_of_extending() {
    let mut child = Command::new("/bin/sh");
    child.env("OLD", "discard");
    command_env(
        &mut child,
        &[
            "X=first".into(),
            "MALFORMED".into(),
            "EMPTY=".into(),
            OsString::from_vec(b"X=\x80=last".to_vec()),
        ],
    );
    assert_eq!(
        child.get_envs().collect::<Vec<_>>(),
        [
            (OsStr::new("EMPTY"), Some(OsStr::new(""))),
            (OsStr::new("X"), Some(OsStr::from_bytes(b"\x80=last"))),
        ]
    );
}

#[test]
fn exec_environment_deduplicates_special_keys_and_skips_nul() {
    let entries = [
        b"NAME=old".as_slice(),
        b"=drive=old",
        b"OTHER=a=b",
        b"",
        b"NAME=nul\0byte",
        b"NAME=last",
        b"=drive=new",
        b"=other=kept",
        b"=driveX=x",
        b"=driveY=y",
        b"=",
        b"bare",
        b"bare",
    ];
    let entries = entries.map(OsStr::from_bytes);
    let deduped = dedup_env(&entries);
    assert_eq!(
        deduped
            .iter()
            .map(|entry| entry.as_bytes())
            .collect::<Vec<_>>(),
        [
            b"OTHER=a=b".as_slice(),
            b"NAME=last",
            b"=drive=new",
            b"=other=kept",
            b"=driveX=x",
            b"=driveY=y",
            b"=",
            b"bare",
            b"bare"
        ]
    );
}

#[test]
fn shell_quoting_preserves_empty_and_raw_arguments() {
    for (shell, expected) in [
        ("sh", b"'a\\'\\''\xff\"'".as_slice()),
        ("fish", b"'a\\\\\\'\xff\"'"),
        ("nu", b"\"a\\\\'\xff\\\"\""),
    ] {
        let executor = Executor::new(shell);
        let empty = if shell == "nu" { "\"\"" } else { "''" };
        assert_eq!(executor.quote_entry(""), empty);
        assert_eq!(
            executor.quote_entry_bytes(b"a\\'\xff\"").as_bytes(),
            expected
        );
    }
}

#[test]
fn exec_errors_distinguish_path_lookup_from_explicit_stat() {
    let missing = || io::Error::from_raw_os_error(libc::ENOENT);
    assert_eq!(syscall_message(&missing()), "no such file or directory");
    assert_eq!(syscall_message(&io::Error::other("Keep CASE")), "Keep CASE");
    for (path, explicit, detail) in [
        (
            "./missing",
            true,
            "stat ./missing: no such file or directory",
        ),
        ("./missing", false, "no such file or directory"),
        ("missing", true, "no such file or directory"),
    ] {
        let error = exec_lookup_error(OsStr::new(path), missing(), explicit);
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(error.to_string(), format!("exec: {path:?}: {detail}"));
    }
    let denied = exec_lookup_error(
        OsStr::new("./missing"),
        io::Error::from_raw_os_error(libc::EACCES),
        true,
    );
    assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(denied.to_string(), "exec: \"./missing\": permission denied");
}

#[test]
fn clean_path_uses_go_filepath_clean_rules() {
    for (input, expected) in [
        ("./bin/../sh", "sh"),
        ("/../bin//./sh", "/bin/sh"),
        ("bin/../../sh", "../sh"),
        ("../..", "../.."),
        ("bin/..", "."),
        ("", "."),
    ] {
        assert_eq!(clean_path(Path::new(input)), Path::new(expected));
    }
}

#[test]
fn relative_path_lookup_respects_the_last_execerrdot_setting() {
    // Re-enter just this test with an isolated PATH and working directory.
    let current = env::current_exe().unwrap();
    let name = current.file_name().unwrap();
    if let Some(mode) = env::var_os("SIF_TEST_RELATIVE_LOOKUP") {
        if mode == "allow" {
            assert_eq!(look_path(name).unwrap(), Path::new(name));
            let shell = Executor::new(name.to_str().unwrap());
            let cmd = shell.exec_command("unused", false).unwrap();
            assert_eq!(cmd.get_program(), Path::new(".").join(name));
        } else {
            assert_eq!(
                look_path(name).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        return;
    }
    for (mode, debug) in [
        ("allow", "execerrdot=1,unrelated=1,execerrdot=0"),
        ("deny", "execerrdot=0,unrelated=1,execerrdot=1"),
    ] {
        let output = Command::new(&current)
            .args([
                "--exact",
                "util_unix::tests::relative_path_lookup_respects_the_last_execerrdot_setting",
            ])
            .current_dir(current.parent().unwrap())
            .env("PATH", ".")
            .env("GODEBUG", debug)
            .env("SIF_TEST_RELATIVE_LOOKUP", mode)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    let child = Executor::new("/bin/sh -c")
        .exec_command("unused", false)
        .unwrap();
    assert_eq!(child.get_program(), "/bin/sh");
}

#[test]
fn shell_words_handles_operators_and_unclosed_quotes() {
    // The fzf go-shellwords fork passes operators through within quoting and
    // stops at unquoted shell operators (dropping a redirect's file number).
    for (text, expected) in [
        ("sh one 2>ignored", &["sh", "one"][..]),
        ("sh one>ignored", &["sh", "one"][..]),
        ("sh one 2|ignored", &["sh", "one", "2"][..]),
        (
            r#"sh '1>2' "a;b" `echo x|y` $(echo a&b)"#,
            &["sh", "1>2", "a;b", "`echo x|y`", "$(echo a&b)"][..],
        ),
        (
            r#"sh 'a(b' "c)d" `printf(x)`"#,
            &["sh", "a(b", "c)d", "`printf(x)`"][..],
        ),
        (
            r#"sh 'a"b' "c'd" $(d"e'f)"#,
            &["sh", "a\"b", "c'd", "$(d\"e'f)"][..],
        ),
        ("sh | unused", &["sh"][..]),
    ] {
        assert_eq!(shell_words(text).unwrap(), expected);
    }
    for text in [
        "sh '",
        "sh \"",
        "sh `",
        "sh $(",
        "sh \\",
        "sh raw(x)",
        "sh $(echo $(x))",
    ] {
        assert_eq!(shell_words(text), None, "{text:?}");
    }
}

#[test]
fn child_group_checks_do_not_signal_reserved_groups() {
    for id in [0, 1, u32::MAX] {
        assert_eq!(
            child_group_id(id).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert_eq!(child_group_id(2).unwrap().as_raw_nonzero().get(), 2);
    assert!(!is_windows());
}

#[test]
fn observe_exit_does_not_reap_the_child() {
    assert_eq!(
        observe_exit(std::process::id()).unwrap_err().raw_os_error(),
        Some(libc::ECHILD)
    );
    let mut child = Command::new("/bin/sh")
        .args(["-c", "exit 23"])
        .spawn()
        .unwrap();
    observe_exit(child.id()).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(23));
}

#[test]
fn tty_detection_distinguishes_terminals_and_regular_fds() {
    let mut master = -1;
    let mut slave = -1;
    // SAFETY: both descriptors are valid output pointers. Null optional
    // pointers request default terminal attributes and no device name.
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(result, 0, "{}", io::Error::last_os_error());
    // SAFETY: successful openpty transferred ownership of both descriptors.
    let (_master, terminal) =
        unsafe { (OwnedFd::from_raw_fd(master), fs::File::from_raw_fd(slave)) };
    let null = fs::File::open("/dev/null").unwrap();
    assert!(crate::util::is_tty(&terminal));
    assert!(!crate::util::is_tty(&null));
}

#[test]
fn wait_readable_distinguishes_input_cancellation_and_timeout() {
    let (input, mut input_writer) = UnixStream::pair().unwrap();
    let (cancel, mut cancel_writer) = UnixStream::pair().unwrap();
    let poll = || {
        wait_readable(
            Some(input.as_fd()),
            Some(cancel.as_fd()),
            Some(Duration::ZERO),
        )
        .unwrap()
    };
    assert_eq!(poll(), (false, false));
    cancel_writer.write_all(b"!").unwrap();
    assert_eq!(poll(), (false, true));
    input_writer.write_all(b"data").unwrap();
    assert_eq!(poll(), (true, true));
    assert_eq!(
        wait_readable(Some(input.as_fd()), None, None).unwrap(),
        (true, false)
    );
    assert_eq!(
        wait_readable(None, None, Some(Duration::from_millis(1))).unwrap(),
        (false, false)
    );
}

#[test]
fn a_canonical_quoted_word_is_read_back() {
    for (word, quoted) in [("", "''"), ("猫'犬", "'猫'\\''犬'"), ("$a b", "'$a b'")] {
        assert_eq!(quote_posix(word.as_bytes()), quoted);
        assert_eq!(scan_posix_quoted_word(quoted).as_deref(), Some(word));
    }
    assert_eq!(quote_posix(b"a\xff'").as_bytes(), b"'a\xff'\\'''");
}
