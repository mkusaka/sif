//! Small safe wrappers around the Unix tty and readiness syscalls.
#![allow(unsafe_code)]

use crate::tui::{ColorTheme, DARK256, DEFAULT16, TermSize};
use std::io;
use std::os::fd::RawFd;
use std::process::Command;
use std::time::{Duration, Instant};

pub const fn is_light_renderer_supported() -> bool {
    true
}

pub fn default_theme() -> &'static ColorTheme {
    if std::env::var("TERM").is_ok_and(|term| term.contains("256"))
        || Command::new("tput")
            .arg("colors")
            .output()
            .is_ok_and(|output| {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout)
                        .trim()
                        .parse::<i32>()
                        .is_ok_and(|n| n > 16)
            })
    {
        &DARK256
    } else {
        &DEFAULT16
    }
}

pub(crate) fn is_tty(fd: RawFd) -> bool {
    // SAFETY: isatty only inspects the descriptor and accepts invalid descriptors.
    unsafe { libc::isatty(fd) == 1 }
}

pub(crate) fn stderr_rdev() -> io::Result<u64> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: fstat writes a stat on success; we only read it in that case.
    if unsafe { libc::fstat(libc::STDERR_FILENO, stat.as_mut_ptr()) } == 0 {
        // SAFETY: the successful fstat initialized the stat.
        let stat = unsafe { stat.assume_init() };
        Ok(stat.st_rdev as u64)
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) fn make_raw(fd: RawFd) -> io::Result<libc::termios> {
    let mut term = std::mem::MaybeUninit::uninit();
    // SAFETY: tcgetattr initializes the termios on success.
    if unsafe { libc::tcgetattr(fd, term.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: tcgetattr succeeded.
    let original = unsafe { term.assume_init() };
    let mut raw = original;
    // SAFETY: cfmakeraw modifies the initialized structure in place.
    unsafe { libc::cfmakeraw(&mut raw) };
    // Match x/term.MakeRaw on systems where cfmakeraw does not set these.
    raw.c_cc[libc::VMIN] = 1;
    raw.c_cc[libc::VTIME] = 0;
    restore(fd, &raw)?;
    Ok(original)
}

pub(crate) fn restore(fd: RawFd, term: &libc::termios) -> io::Result<()> {
    // SAFETY: term points to a valid termios for the duration of the call.
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, term) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) fn size(fd: RawFd) -> io::Result<TermSize> {
    let mut ws = std::mem::MaybeUninit::<libc::winsize>::uninit();
    // SAFETY: TIOCGWINSZ writes a winsize into the provided pointer on success.
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, ws.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the ioctl succeeded.
    let ws = unsafe { ws.assume_init() };
    Ok(TermSize {
        lines: ws.ws_row.into(),
        columns: ws.ws_col.into(),
        px_width: ws.ws_xpixel.into(),
        px_height: ws.ws_ypixel.into(),
    })
}

/// Poll only the caller's descriptors, even if their numbers exceed FD_SETSIZE.
pub(crate) fn poll(
    fd: RawFd,
    cancel: Option<RawFd>,
    timeout: Option<Duration>,
) -> io::Result<(bool, bool)> {
    let deadline = timeout.map(|t| Instant::now() + t);
    let mut fds = [
        libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: cancel.unwrap_or(-1),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    loop {
        let millis = deadline.map_or(-1, |d| {
            let micros = d.saturating_duration_since(Instant::now()).as_micros();
            micros.div_ceil(1000).min(i32::MAX as u128) as i32
        });
        // SAFETY: fds points to two initialized pollfd entries writable for the duration of poll.
        let result = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, millis) };
        if result >= 0 {
            return Ok((fds[0].revents != 0, fds[1].revents != 0));
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}
