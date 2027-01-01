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

#[allow(clippy::unnecessary_cast)] // dev_t is not u64 on all Unix targets.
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

pub(crate) fn termios(fd: RawFd) -> io::Result<libc::termios> {
    let mut term = std::mem::MaybeUninit::uninit();
    // SAFETY: tcgetattr initializes the termios on success.
    if unsafe { libc::tcgetattr(fd, term.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: tcgetattr succeeded.
    Ok(unsafe { term.assume_init() })
}

pub(crate) fn make_raw(fd: RawFd) -> io::Result<libc::termios> {
    let original = termios(fd)?;
    let mut raw = original;
    // Match x/term.MakeRaw; cfmakeraw does not clear the same flags on all Unix systems.
    raw.c_iflag &= !(libc::IGNBRK
        | libc::BRKINT
        | libc::PARMRK
        | libc::ISTRIP
        | libc::INLCR
        | libc::IGNCR
        | libc::ICRNL
        | libc::IXON);
    raw.c_oflag &= !libc::OPOST;
    raw.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG | libc::IEXTEN);
    raw.c_cflag = (raw.c_cflag & !(libc::CSIZE | libc::PARENB)) | libc::CS8;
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

pub fn size(fd: RawFd) -> io::Result<TermSize> {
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

/// Wait until the tty or the cancellation pipe is readable, and report which.
///
/// This is select rather than poll because poll on macOS doesn't support `/dev/tty`: it returns at
/// once with POLLNVAL. Descriptors beyond the reach of select still go to poll.
pub(crate) fn wait_readable(
    fd: RawFd,
    cancel: Option<RawFd>,
    timeout: Option<Duration>,
) -> io::Result<(bool, bool)> {
    let deadline = timeout.map(|t| Instant::now() + t);
    let cancel = cancel.unwrap_or(-1);
    let selectable = fd.max(cancel) < libc::FD_SETSIZE as RawFd;
    loop {
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        let result = if selectable {
            select_once(fd, cancel, left)
        } else {
            poll_once(fd, cancel, left)
        };
        match result {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            other => return other,
        }
    }
}

fn select_once(fd: RawFd, cancel: RawFd, left: Option<Duration>) -> io::Result<(bool, bool)> {
    let mut timeval = left.map(|left| libc::timeval {
        tv_sec: left.as_secs().min(i32::MAX as u64) as libc::time_t,
        tv_usec: left.subsec_micros() as libc::suseconds_t,
    });
    let timeout = timeval
        .as_mut()
        .map_or(std::ptr::null_mut(), std::ptr::from_mut);
    // SAFETY: an all-zero fd_set is a valid empty set. Every descriptor added to it is non-negative
    // and below FD_SETSIZE, as the caller checked. The set and the timeout outlive the call.
    unsafe {
        let mut set: libc::fd_set = std::mem::zeroed();
        for fd in [fd, cancel].into_iter().filter(|fd| *fd >= 0) {
            libc::FD_SET(fd, &mut set);
        }
        let none = std::ptr::null_mut();
        if libc::select(fd.max(cancel) + 1, &mut set, none, none, timeout) < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            fd >= 0 && libc::FD_ISSET(fd, &set),
            cancel >= 0 && libc::FD_ISSET(cancel, &set),
        ))
    }
}

fn poll_once(fd: RawFd, cancel: RawFd, left: Option<Duration>) -> io::Result<(bool, bool)> {
    let mut fds = [fd, cancel].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let millis = left.map_or(-1, |left| {
        left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
    });
    // SAFETY: fds points to two initialized pollfd entries writable for the duration of poll.
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, millis) } < 0 {
        return Err(io::Error::last_os_error());
    }
    if fds[0].revents & libc::POLLNVAL != 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok((fds[0].revents != 0, fds[1].revents != 0))
}

#[cfg(test)]
pub(crate) fn open_test_pty(
    lines: u16,
    columns: u16,
) -> io::Result<(std::fs::File, std::fs::File)> {
    use std::{fs::File, os::fd::FromRawFd, ptr};
    let mut ws = libc::winsize {
        ws_row: lines,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty initializes the two descriptors on success. The optional
    // name and termios are null, and ws is initialized and valid.
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut ws,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty returned two fresh owned file descriptors.
    Ok(unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) })
}
