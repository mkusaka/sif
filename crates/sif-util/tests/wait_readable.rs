//! macOS reports neither `/dev/tty` nor the end of a named pipe reliably through poll.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::process::Command;
use std::thread;
use std::time::Duration;

#[test]
fn selects_a_descriptor_above_fd_setsize() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

    // This integration test binary owns its process limits. Some macOS CI
    // processes start with a soft limit of just 256 descriptors.
    let minimum = libc::FD_SETSIZE as u64 + 1;
    let limit = getrlimit(Resource::Nofile);
    if limit.current.is_some_and(|current| current < minimum) {
        setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(minimum),
                ..limit
            },
        )
        .unwrap();
    }
    let (left, mut right) = std::os::unix::net::UnixStream::pair().unwrap();
    let high = rustix::io::fcntl_dupfd_cloexec(&left, libc::FD_SETSIZE as i32).unwrap();
    right.write_all(b"ready").unwrap();
    assert_eq!(
        sif_util::wait_readable(Some(high.as_fd()), None, Some(Duration::ZERO)).unwrap(),
        (true, false)
    );
}

#[test]
fn sees_data_and_the_end_of_a_named_pipe() {
    let path = std::env::temp_dir().join(format!("sif-wait-{}", std::process::id()));
    let _ = fs::remove_file(&path);
    assert!(
        Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let writer = thread::spawn({
        let path = path.clone();
        move || {
            let mut pipe = OpenOptions::new().write(true).open(path).unwrap();
            pipe.write_all(b"line\n").unwrap();
            // Close it while the reader is waiting.
            thread::sleep(Duration::from_millis(100));
        }
    });
    let mut pipe = File::open(&path).unwrap();
    let (mut text, mut block) = (Vec::new(), [0; 64]);
    loop {
        let ready =
            sif_util::wait_readable(Some(pipe.as_fd()), None, Some(Duration::from_secs(10)))
                .unwrap();
        assert_eq!(ready, (true, false), "timed out after {text:?}");
        match pipe.read(&mut block).unwrap() {
            0 => break,
            n => text.extend_from_slice(&block[..n]),
        }
    }
    assert_eq!(text, b"line\n");
    writer.join().unwrap();
    fs::remove_file(path).unwrap();
}
