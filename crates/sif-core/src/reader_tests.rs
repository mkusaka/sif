use super::*;
use crate::{events::EventType, functions::TestDir};
use std::os::unix::fs::symlink;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[test]
fn read_from_command() {
    let strs = Mutex::new(Vec::new());
    let eb = Arc::new(EventBox::<Event>::new());
    let reader = Reader::new(
        |s: &[u8]| {
            strs.lock().unwrap().push(s.to_vec());
            true
        },
        eb.clone(),
        Executor::new(""),
        false,
        true,
    );
    let poller = reader.start_event_poller();
    assert!(
        !eb.peek(EventType::ReadNew),
        "EvtReadNew should not be set yet"
    );
    let mut counter = 0;
    let ok = reader.read_from_command(&poller.state, "echo abc&&echo def", None, || counter += 1);
    reader.fin(poller, ok);
    assert_eq!(*strs.lock().unwrap(), [b"abc", b"def"]);
    assert_eq!(counter, 1);
    eb.wait_for(EventType::ReadFin);
    eb.wait(|events| events.clear());
    assert!(
        !eb.peek(EventType::ReadNew),
        "EvtReadNew should not be set yet"
    );
    // Make sure the event poller is finished before starting the next one.
    thread::sleep(READER_POLL_INTERVAL_MAX);
    let poller = reader.start_event_poller();
    strs.lock().unwrap().clear();
    let ok = reader.read_from_command(&poller.state, "no-such-command", None, || counter += 1);
    reader.fin(poller, ok);
    assert!(strs.lock().unwrap().is_empty());
    assert_eq!(counter, 2);
    assert!(
        !eb.peek(EventType::ReadNew),
        "Command failed. EvtReadNew should not be set"
    );
    assert!(eb.peek(EventType::ReadFin), "EvtReadFin should be set");
    eb.wait(|events| match events.get(&EventType::ReadFin) {
        Some(Event::ReadFin(Some(command))) => assert_eq!(command, "no-such-command"),
        _ => panic!("expected the failed command"),
    });
}

fn walk_files(ignores: &[String], roots: &[&Path]) -> Vec<PathBuf> {
    let opts = WalkerOpts {
        file: true,
        follow: true,
        ..WalkerOpts::default()
    };
    walk_files_with(opts, ignores, roots)
}

fn walk_files_with(opts: WalkerOpts, ignores: &[String], roots: &[&Path]) -> Vec<PathBuf> {
    let files = Mutex::new(Vec::new());
    let reader = Reader::new(
        |data: &[u8]| {
            files
                .lock()
                .unwrap()
                .push(Path::new(OsStr::from_bytes(data)).to_path_buf());
            true
        },
        Arc::new(EventBox::<Event>::new()),
        Executor::new(""),
        false,
        false,
    );
    let roots: Vec<_> = roots
        .iter()
        .map(|root| root.to_str().unwrap().to_owned())
        .collect();
    assert!(
        reader.read_files(&AtomicU8::new(READY), &roots, opts, ignores),
        "file walk failed"
    );
    let mut files = files.into_inner().unwrap();
    files.sort();
    files
}

#[test]
fn read_files_skip_multi_component_on_msys() {
    // On Unix the separator is '/' regardless of MSYSTEM (the same path form MSYS uses).
    let root = TestDir::new();
    for dir in [
        "target/build",
        "target/keep",
        "build",
        "other/target/build",
        "nontarget/build",
    ] {
        let path = root.0.join(dir);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("file.txt"), []).unwrap();
    }
    let want = [
        "build/file.txt",
        "nontarget/build/file.txt",
        "target/keep/file.txt",
    ]
    .map(|path| root.0.join(path));
    assert_eq!(walk_files(&["target/build".into()], &[&root.0]), want);
}

#[test]
fn read_files_symlink_across_roots() {
    let base = TestDir::new();
    let app = base.0.join("app");
    let shared = base.0.join("shared");
    let frontend = shared.join("frontend");
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&frontend).unwrap();
    fs::write(shared.join("docs.txt"), []).unwrap();
    fs::write(frontend.join("index.js"), []).unwrap();
    symlink("../shared", app.join("shared")).unwrap();
    let via_app = vec![
        app.join("shared/docs.txt"),
        app.join("shared/frontend/index.js"),
    ];
    let mut both = via_app.clone();
    both.push(frontend.join("index.js"));
    both.sort();
    for (roots, want) in [
        (vec![app.as_path()], &via_app),
        (vec![&app, &frontend], &both),
        (vec![&frontend, &app], &both),
    ] {
        assert_eq!(&walk_files(&[], &roots), want, "roots = {roots:?}");
    }
}

#[test]
fn read_files_skips_ancestor_symlinks() {
    let base = TestDir::new();
    let project = base.0.join("project");
    fs::create_dir(&project).unwrap();
    let file = project.join("file.txt");
    fs::write(&file, []).unwrap();
    fs::write(base.0.join("outside.txt"), []).unwrap();
    for (name, target) in [("parent", ".."), ("self", ".")] {
        symlink(target, project.join(name)).unwrap();
    }
    assert_eq!(walk_files(&[], &[&project]), [file]);
}

#[test]
fn walker_modes_keep_hidden_files_and_unfollowed_file_symlinks() {
    let dir = TestDir::new();
    let hidden = dir.0.join(".hidden-dir");
    fs::create_dir(&hidden).unwrap();
    fs::write(hidden.join("file"), []).unwrap();
    fs::write(dir.0.join(".hidden-file"), []).unwrap();
    // Linux filesystems commonly support non-UTF-8 names; APFS rejects them.
    let file_name = if cfg!(target_os = "linux") {
        b"name-\xff"
    } else {
        b"name-x"
    };
    fs::write(dir.0.join(OsStr::from_bytes(file_name)), []).unwrap();
    symlink(".hidden-dir", dir.0.join("dir-link")).unwrap();
    symlink(".hidden-file", dir.0.join("file-link")).unwrap();
    symlink("missing", dir.0.join("broken-link")).unwrap();
    let opts = WalkerOpts {
        file: true,
        ..WalkerOpts::default()
    };
    let expected = [
        b".hidden-file".as_slice(),
        b"broken-link",
        b"file-link",
        file_name,
    ]
    .map(|name| dir.0.join(OsStr::from_bytes(name)));
    assert_eq!(walk_files_with(opts, &[], &[&dir.0]), expected);
    let opts = WalkerOpts {
        dir: true,
        hidden: true,
        follow: true,
        ..WalkerOpts::default()
    };
    let dirs: Vec<_> = walk_files_with(opts, &[], &[&dir.0])
        .into_iter()
        .map(|p| p.into_os_string())
        .collect();
    let mut root = dir.0.as_os_str().to_owned();
    root.push("/");
    assert_eq!(
        dirs,
        [
            root,
            dir.0.join(".hidden-dir/").into_os_string(),
            dir.0.join("dir-link/").into_os_string()
        ]
    );
}

#[test]
fn walker_deep_wide_and_flat_directories() {
    let root = TestDir::new();
    let mut expected = Vec::new();
    let mut make_file = |path: PathBuf| {
        fs::write(&path, []).unwrap();
        expected.push(path);
    };
    let mut deep = root.0.join("deep");
    for level in 0..48 {
        deep.push(format!("level-{level:02}"));
        fs::create_dir_all(&deep).unwrap();
        make_file(deep.join("file"));
    }
    for dir in 0..64 {
        let leaf = root.0.join(format!("wide/dir-{dir:02}"));
        fs::create_dir_all(&leaf).unwrap();
        make_file(leaf.join("file"));
    }
    let flat = root.0.join("flat");
    fs::create_dir(&flat).unwrap();
    for i in 0..2300 {
        make_file(flat.join(format!("file-{i:04}")));
    }
    expected.sort();
    let root_with_slashes = PathBuf::from(format!("{}///", root.0.display()));
    let got = walk_files(&[], &[&root_with_slashes]);
    assert!(
        got.iter()
            .all(|path| !path.as_os_str().as_bytes().windows(2).any(|w| w == b"//"))
    );
    assert_eq!(got, expected);
}

#[test]
fn walker_emits_internal_loop_link_but_does_not_descend() {
    let root = TestDir::new();
    let parent = root.0.join("parent");
    let child = parent.join("child");
    fs::create_dir_all(&child).unwrap();
    symlink("..", child.join("loop")).unwrap();
    fs::write(child.join("file"), []).unwrap();
    let opts = WalkerOpts {
        dir: true,
        file: true,
        follow: true,
        ..WalkerOpts::default()
    };
    assert_eq!(
        walk_files_with(opts, &[], &[&root.0]),
        [
            root.0.join(""),
            root.0.join("parent/"),
            root.0.join("parent/child/"),
            child.join("file"),
            child.join("loop/")
        ]
    );
}

#[test]
fn walker_reports_directory_even_if_it_cannot_be_opened() {
    use std::os::unix::fs::PermissionsExt;

    let root = TestDir::new();
    let locked = root.0.join("locked");
    fs::create_dir(&locked).unwrap();
    let file = locked.join("file");
    fs::write(&file, []).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read_dir(&locked).is_ok(); // e.g. when run as root
    let got = walk_files_with(
        WalkerOpts {
            dir: true,
            file: true,
            ..WalkerOpts::default()
        },
        &[],
        &[&root.0],
    );
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    let mut expected = vec![root.0.join(""), root.0.join("locked/")];
    if readable {
        expected.push(file);
    }
    assert_eq!(got, expected);
}

#[test]
fn trim_path_strips_only_leading_dot_separators() {
    assert_eq!(trim_path(b"./.\\./dir/./file"), b"dir/./file");
    assert_eq!(trim_path(b"./.\\"), b".");
    assert_eq!(trim_path(b"../file"), b"../file");
    assert_eq!(trim_path(b"/"), b"/");
}

#[test]
fn batched_walker_preserves_newlines_and_non_utf8() {
    let root = TestDir::new();
    let names = if cfg!(target_os = "linux") {
        [b"one\nname".as_slice(), b"two-\xff"]
    } else {
        [b"one\nname".as_slice(), b"two-name"]
    };
    let paths = names.map(|name| root.0.join(OsStr::from_bytes(name)));
    for path in &paths {
        fs::write(path, []).unwrap();
    }
    for read_zero in [false, true] {
        let records = Mutex::new(Vec::new());
        let reader = Reader::with_batch(
            |_: &[u8]| panic!("walk should use the batch pusher"),
            Arc::new(EventBox::<Event>::new()),
            Executor::new(""),
            read_zero,
            false,
            Some(|bytes: &[u8], delim| {
                assert_eq!(delim, 0);
                assert_eq!(bytes.last(), Some(&0));
                records.lock().unwrap().extend(
                    bytes[..bytes.len() - 1]
                        .split(|&b| b == 0)
                        .map(<[u8]>::to_vec),
                );
                true
            }),
        );
        let state = AtomicU8::new(READY);
        let opts = WalkerOpts {
            file: true,
            ..WalkerOpts::default()
        };
        assert!(reader.read_files(&state, &[root.0.to_str().unwrap().into()], opts, &[]));
        assert_eq!(state.load(Ordering::Acquire), NEW);
        assert_eq!(
            records.into_inner().unwrap(),
            paths.each_ref().map(|path| path.as_os_str().as_bytes())
        );
    }
}

#[test]
fn feed_preserves_bytes_and_block_boundaries() {
    for (delimiter, nul) in [(b'\n', false), (0, true)] {
        let results = Mutex::new(Vec::new());
        let reader = Reader::new(
            |s: &[u8]| {
                results.lock().unwrap().push(s.to_vec());
                true
            },
            Arc::new(EventBox::<Event>::new()),
            Executor::new("sh -c"),
            nul,
            true,
        );
        let long = vec![0xff; 2 * READER_BUFFER_SIZE];
        let input = [&[delimiter][..], &long, &[delimiter, delimiter], b"last\r"].concat();
        reader.feed(&AtomicU8::new(READY), &input[..]);
        assert_eq!(
            results.into_inner().unwrap(),
            [vec![], long, vec![], b"last\r".to_vec()]
        );
    }
}

#[test]
fn batched_feed_preserves_order_and_incomplete_records() {
    for delimiter in [b'\n', 0] {
        let results = Mutex::new(Vec::new());
        let one = |s: &[u8]| {
            results.lock().unwrap().push(s.to_vec());
            true
        };
        let reader = Reader::with_batch(
            one,
            Arc::new(EventBox::<Event>::new()),
            Executor::new(""),
            delimiter == 0,
            false,
            Some(|bytes: &[u8], delim| {
                assert_eq!(delim, delimiter);
                assert_eq!(bytes.last(), Some(&delimiter));
                let mut push = false;
                for record in bytes[..bytes.len() - 1].split(|&b| b == delim) {
                    push |= one(record);
                }
                push
            }),
        );
        let long = vec![0xff; 2 * READER_BUFFER_SIZE];
        let input = [&[delimiter][..], &long, &[delimiter, delimiter], b"last\r"].concat();
        let state = AtomicU8::new(READY);
        reader.feed(&state, &input[..]);
        assert_eq!(state.load(Ordering::Acquire), NEW);
        assert_eq!(
            results.into_inner().unwrap(),
            [vec![], long, vec![], b"last\r".to_vec()]
        );
    }
}

#[test]
fn read_channel_polls_for_updates_before_finish() {
    let events = Arc::new(EventBox::<Event>::new());
    let (input, source) = mpsc::channel();
    let (ready, started) = mpsc::sync_channel(0);
    let reader = Reader::new(
        |line: &[u8]| line == b"keep",
        events.clone(),
        Executor::new("sh -c"),
        false,
        true,
    );
    thread::scope(|scope| {
        scope.spawn(|| {
            reader.read_source(
                Some(source),
                &[],
                WalkerOpts::default(),
                &[],
                "",
                None,
                Some(ready),
            )
        });
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        input.send(b"ignore".to_vec()).unwrap();
        input.send(b"keep".to_vec()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !events.peek(EventType::ReadNew) {
            assert!(Instant::now() < deadline, "reader did not signal new input");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!events.peek(EventType::ReadFin));
        drop(input);
    });
    events.wait(|events| {
        assert!(matches!(
            events.get(&EventType::ReadFin),
            Some(Event::ReadFin(None))
        ))
    });
}

#[test]
fn restart_preserves_non_utf8_command_and_environment() {
    use std::os::unix::ffi::OsStringExt;

    let events = Arc::new(EventBox::<Event>::new());
    let lines = Mutex::new(Vec::new());
    let reader = Reader::new(
        |line: &[u8]| {
            lines.lock().unwrap().push(line.to_vec());
            true
        },
        events.clone(),
        Executor::new("/bin/sh -c"),
        false,
        true,
    );
    reader.restart(
        &ReloadCommand {
            command: OsString::from_vec(b"printf '%s\\n' '\xff' \"$RAW\"".to_vec()),
            environ: Some(vec![OsString::from_vec(b"RAW=\xfe".to_vec())]),
            temp_files: vec![],
            sync: false,
        },
        None,
    );
    assert_eq!(lines.into_inner().unwrap(), [b"\xff", b"\xfe"]);
    events.wait(|events| {
        assert!(matches!(
            events.get(&EventType::ReadFin),
            Some(Event::ReadFin(None))
        ))
    });
}

#[test]
fn terminate_and_restart_reaps_command_group() {
    let eb = Arc::new(EventBox::<Event>::new());
    let reader = Reader::new(
        |_: &[u8]| true,
        eb.clone(),
        Executor::new("sh -c"),
        false,
        true,
    );
    let (ready, started) = mpsc::sync_channel(0);
    thread::scope(|s| {
        s.spawn(|| {
            reader.restart(
                &ReloadCommand {
                    command: "sleep 30 & wait".into(),
                    temp_files: vec![],
                    environ: None,
                    sync: false,
                },
                Some(ready),
            )
        });
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        reader.terminate(false);
        reader.wait_for_command();
    });
    eb.wait(|events| {
        assert!(matches!(
            events.get(&EventType::ReadFin),
            Some(Event::ReadFin(None))
        ))
    });
    reader.restart(
        &ReloadCommand {
            command: "exit 1".into(),
            temp_files: vec![],
            environ: None,
            sync: false,
        },
        None,
    );
    eb.wait(|events| assert!(matches!(events.get(&EventType::ReadFin), Some(Event::ReadFin(Some(cmd))) if cmd == "exit 1")));
}
