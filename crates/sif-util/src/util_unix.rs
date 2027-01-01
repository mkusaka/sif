//! Unix shell execution and file-descriptor operations.
#![allow(unsafe_code)]

use std::collections::HashSet;
use std::convert::Infallible;
use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, ptr};

#[derive(Clone, Copy)]
enum Quote {
    Posix,
    Fish,
    Nu,
}

/// Immutable shell configuration, shareable between concurrent callers.
pub struct Executor {
    shell: OsString,
    args: Vec<String>,
    quote: Quote,
}

impl Executor {
    /// Parse an explicit shell invocation, or use `$SHELL -c` (default `sh`).
    pub fn new(with_shell: &str) -> Self {
        let (shell, args) = match shell_words(with_shell) {
            Some(mut args) if !args.is_empty() => (OsString::from(args.remove(0)), args),
            _ => (
                env::var_os("SHELL")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "sh".into()),
                vec!["-c".into()],
            ),
        };
        let quote = match shell.as_bytes().rsplit(|&b| b == b'/').next() {
            Some(b"fish") => Quote::Fish,
            Some(b"nu") => Quote::Nu,
            _ => Quote::Posix,
        };
        Self { shell, args, quote }
    }

    /// The shell program as it was configured.
    pub fn shell(&self) -> &OsStr {
        &self.shell
    }

    /// Build a command, resolving bare shell names on the current PATH. Stdin
    /// defaults to `/dev/null`. For `spawn`/`status`, set unused output streams
    /// to `Stdio::null()` to match Go (Rust otherwise inherits them). `output`
    /// captures output by default.
    pub fn exec_command(&self, command: impl AsRef<OsStr>, setpgid: bool) -> io::Result<Command> {
        let mut shell = if self.shell.as_bytes().contains(&b'/') {
            PathBuf::from(&self.shell)
        } else {
            look_path(&self.shell)?
        };
        if !shell.as_os_str().as_bytes().contains(&b'/') {
            // A bare relative result (execerrdot=0) is already resolved. Do
            // not let Command search PATH again with a different environment.
            shell = Path::new(".").join(shell);
        }
        let mut child = Command::new(shell);
        child
            .arg0(&self.shell)
            .args(&self.args)
            .arg(command)
            .stdin(Stdio::null());
        if setpgid {
            child.process_group(0);
        }
        Ok(child)
    }

    pub fn quote_entry(&self, entry: &str) -> String {
        // Quote syntax is ASCII; replacing ASCII bytes cannot break UTF-8.
        String::from_utf8(self.quote_entry_bytes(entry.as_bytes()).into_vec()).unwrap()
    }

    /// Quote raw line bytes without changing invalid UTF-8.
    pub fn quote_entry_bytes(&self, entry: &[u8]) -> OsString {
        let quote = if matches!(self.quote, Quote::Nu) {
            b'"'
        } else {
            b'\''
        };
        let mut out = Vec::with_capacity(entry.len() + 2);
        out.push(quote);
        for &b in entry {
            match (self.quote, b) {
                (Quote::Posix, b'\'') => out.extend_from_slice(b"'\\''"),
                (Quote::Fish, b'\\' | b'\'') | (Quote::Nu, b'\\' | b'"') => {
                    out.extend_from_slice(&[b'\\', b]);
                }
                _ => out.push(b),
            }
        }
        out.push(quote);
        OsString::from_vec(out)
    }

    /// Replace the process with the shell, using explicit `KEY=VALUE` entries
    /// (last occurrence wins). A shell lookup failure reports the error and exits
    /// with status 127. On exec failure, return the OS error; stdin may already
    /// have been replaced.
    pub fn r#become(
        &self,
        stdin: &impl AsFd,
        environ: &[impl AsRef<OsStr>],
        command: impl AsRef<OsStr>,
    ) -> io::Result<Infallible> {
        let shell = look_path(&self.shell).unwrap_or_else(|error| {
            eprintln!("fzf (become): exec: {:?}: {error}", self.shell);
            std::process::exit(127);
        });
        let shell = CString::new(shell.as_os_str().as_bytes())?;
        let mut args = Vec::with_capacity(self.args.len() + 2);
        args.push(shell.as_c_str());
        let shell_args = self
            .args
            .iter()
            .map(|arg| CString::new(arg.as_bytes()))
            .collect::<Result<Vec<_>, _>>()?;
        args.extend(shell_args.iter().map(|arg| arg.as_c_str()));
        let command = CString::new(command.as_ref().as_bytes())?;
        args.push(command.as_c_str());
        let env = dedup_env(environ);
        let argv: Vec<_> = args
            .iter()
            .map(|arg| arg.as_ptr())
            .chain([ptr::null()])
            .collect();
        let envp: Vec<_> = env
            .iter()
            .map(|entry| entry.as_ptr())
            .chain([ptr::null()])
            .collect();
        set_stdin(stdin)?;
        // SAFETY: shell, args and env are live C strings; both pointer arrays
        // are NUL-terminated and neither is mutated by execve.
        unsafe { libc::execve(shell.as_ptr(), argv.as_ptr(), envp.as_ptr()) };
        Err(io::Error::last_os_error())
    }
}

fn dedup_env(environ: &[impl AsRef<OsStr>]) -> Vec<CString> {
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(environ.len());
    for entry in environ.iter().rev() {
        let entry = entry.as_ref().as_bytes();
        if entry.is_empty() || entry.contains(&0) {
            continue;
        }
        let mut sep = entry.iter().position(|&b| b == b'=');
        if sep == Some(0) {
            // Go also accepts special environment keys with a leading '='.
            sep = Some(
                entry[1..]
                    .iter()
                    .position(|&b| b == b'=')
                    .map_or(0, |i| i + 1),
            );
        }
        if sep.is_none_or(|i| seen.insert(&entry[..i])) {
            result.push(CString::new(entry).unwrap());
        }
    }
    result.reverse();
    result
}

fn look_path(shell: &OsStr) -> io::Result<PathBuf> {
    if shell.as_bytes().contains(&b'/') {
        let path = Path::new(shell);
        executable(path)?;
        return Ok(path.to_owned());
    }
    if let Some(path) = env::var_os("PATH").filter(|p| !p.is_empty()) {
        for dir in env::split_paths(&path) {
            let path = clean_path(&dir.join(shell));
            if executable(&path).is_ok() {
                if path.is_absolute() {
                    return Ok(path);
                }
                let debug = env::var_os("GODEBUG");
                let allow_relative = debug.as_deref().is_some_and(|s| {
                    s.as_bytes()
                        .rsplit(|&b| b == b',')
                        .find_map(|part| part.strip_prefix(b"execerrdot="))
                        == Some(b"0")
                });
                if allow_relative {
                    return Ok(path);
                }
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "cannot run executable found relative to current directory",
                ));
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "executable file not found in $PATH",
    ))
}

fn clean_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => (),
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) => (),
                _ => out.push(part),
            },
            _ => out.push(part),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

fn executable(path: &Path) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    if metadata.is_dir() {
        return Err(io::Error::from_raw_os_error(libc::EISDIR));
    }
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: path is a live C string; AT_FDCWD refers to the current directory.
    let code =
        unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), libc::X_OK, libc::AT_EACCESS) };
    if code == 0 {
        return Ok(());
    }
    executable_fallback(io::Error::last_os_error(), metadata.permissions().mode())
}

fn executable_fallback(err: io::Error, mode: u32) -> io::Result<()> {
    match err.raw_os_error() {
        Some(libc::ENOSYS | libc::EPERM) if mode & 0o111 != 0 => Ok(()),
        Some(libc::ENOSYS | libc::EPERM) => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
        _ => Err(err),
    }
}

#[cfg(test)]
#[test]
fn executable_fallback_only_checks_mode_for_unsupported_access() {
    // Simulate faccessat being unavailable or blocked by seccomp, without
    // depending on the kernel, sandbox, running user, or process environment.
    for code in [libc::ENOSYS, libc::EPERM] {
        for mode in [0o644, 0o600, 0o000] {
            let err = executable_fallback(io::Error::from_raw_os_error(code), mode).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(err.raw_os_error(), None);
        }
        for mode in [0o100, 0o010, 0o001, 0o755] {
            assert!(executable_fallback(io::Error::from_raw_os_error(code), mode).is_ok());
        }
    }
    for code in [libc::EACCES, libc::ENOENT, libc::EIO] {
        let err = executable_fallback(io::Error::from_raw_os_error(code), 0o755).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(code));
    }
}

/// Parse with the fzf go-shellwords defaults (no expansions, substitutions or
/// comments). Shell operators end the argument list rather than becoming args.
// Algorithm adapted from go-shellwords, copyright (c) 2017 Yasuhiro Matsumoto,
// MIT licensed; see LICENSE-shellwords.
fn shell_words(input: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut word = String::new();
    let (mut single, mut double, mut backtick, mut dollar, mut escape, mut got) =
        (false, false, false, false, false, false);
    for ch in input.chars() {
        if escape {
            word.push(match ch {
                't' => '\t',
                'n' => '\n',
                c => c,
            });
            escape = false;
            got = true;
            continue;
        }
        if ch == '\\' {
            if single {
                word.push(ch);
            } else {
                escape = true;
            }
            continue;
        }
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            if single || double || backtick || dollar {
                word.push(ch);
            } else if got {
                args.push(std::mem::take(&mut word));
                got = false;
            }
            continue;
        }
        match ch {
            '`' if !single && !double && !dollar => backtick = !backtick,
            ')' if !single && !double && !backtick => dollar = !dollar,
            '(' if !single && !double && !backtick => {
                if dollar || !word.ends_with('$') {
                    return None;
                }
                dollar = true;
                word.push(ch);
                continue;
            }
            '"' if !single && !dollar => {
                got |= double;
                double = !double;
                continue;
            }
            '\'' if !double && !dollar => {
                got |= single;
                single = !single;
                continue;
            }
            ';' | '&' | '|' | '<' | '>' if !(single || double || backtick || dollar) => {
                if ch == '>' && word.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                    got = false;
                }
                break;
            }
            _ => (),
        }
        got = true;
        word.push(ch);
    }
    if single || double || backtick || dollar || escape {
        return None;
    }
    if got {
        args.push(word);
    }
    Some(args)
}

#[cfg(test)]
#[test]
fn shell_words_keeps_backticks_literal_within_other_quoting() {
    let parsed = shell_words(r#"sh 'a`b' "c`d" $(e`f)"#).unwrap();
    assert_eq!(parsed, ["sh", "a`b", "c`d", "$(e`f)"]);
}

/// Kill the process group of a live child started with `setpgid = true`.
pub fn kill_command(child: &Child) -> io::Result<()> {
    kill_process_group(child.id())
}

/// Cancel a child by group ID without borrowing its `Child` from the thread
/// responsible for waiting on it. Do not reuse a stale ID once the group exits.
pub fn kill_process_group(group: u32) -> io::Result<()> {
    let group = libc::pid_t::try_from(group)
        .ok()
        .filter(|&pid| pid > 1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid process group ID"))?;
    // SAFETY: Negating the validated ID selects exactly this process group.
    syscall_result(unsafe { libc::kill(-group, libc::SIGKILL) })
}

pub const fn is_windows() -> bool {
    false
}

/// Wait until the input or the cancellation descriptor is readable, and report which.
///
/// This is select rather than poll because poll on macOS returns POLLNVAL for `/dev/tty` and can miss
/// the end of a named pipe. Descriptors beyond the reach of select still go to poll.
pub fn wait_readable(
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

pub fn set_nonblock(file: &impl AsFd, nonblock: bool) -> io::Result<()> {
    let fd = file.as_fd().as_raw_fd();
    // SAFETY: fd is borrowed and F_GETFL takes no additional argument.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    syscall_result(flags)?;
    let new_flags = if nonblock {
        flags | libc::O_NONBLOCK
    } else {
        flags & !libc::O_NONBLOCK
    };
    if flags == new_flags {
        return Ok(());
    }
    // SAFETY: fd is borrowed and F_SETFL takes an integer status flag mask.
    syscall_result(unsafe { libc::fcntl(fd, libc::F_SETFL, new_flags) })
}

/// Perform a single read syscall (do not restart on EINTR).
pub fn read(fd: BorrowedFd<'_>, buffer: &mut [u8]) -> io::Result<usize> {
    // SAFETY: fd is borrowed and buffer is writable for buffer.len() bytes.
    let count = unsafe { libc::read(fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(count as usize)
}

/// Replace the process-wide standard input file descriptor.
pub fn set_stdin(file: &impl AsFd) -> io::Result<()> {
    // SAFETY: the source fd is borrowed. dup2 atomically replaces the open file
    // at STDIN_FILENO, a process-wide effect intentionally requested here.
    syscall_result(unsafe { libc::dup2(file.as_fd().as_raw_fd(), libc::STDIN_FILENO) })
}

fn syscall_result(code: libc::c_int) -> io::Result<()> {
    if code < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
