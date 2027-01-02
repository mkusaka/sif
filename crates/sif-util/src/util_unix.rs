//! Unix shell execution and file-descriptor operations.
#![allow(unsafe_code)]

use std::collections::HashSet;
use std::convert::Infallible;
use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, ptr};

use rustix::{event, fs as unix_fs, process};

use crate::kernels::{EnvSink, Quote, quote_bytes, scan_posix_word, select_env_entries};

/// Quote one raw Unix shell word using POSIX single-quote syntax.
#[inline]
pub fn quote_posix(entry: &[u8]) -> OsString {
    OsString::from_vec(quote_bytes(entry, Quote::Posix))
}

/// Decode the canonical one-word form produced by POSIX quoting. Other forms
/// belong to the caller's shell scanner.
#[inline]
pub fn scan_posix_quoted_word(entry: &str) -> Option<String> {
    // The scan removes only ASCII syntax, so the original UTF-8 stays valid.
    scan_posix_word(entry.as_bytes()).map(|word| String::from_utf8(word).unwrap())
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
            look_path(&self.shell).map_err(|err| exec_lookup_error(&self.shell, err, false))?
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
        OsString::from_vec(quote_bytes(entry, self.quote))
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
            eprintln!(
                "fzf (become): {}",
                exec_lookup_error(&self.shell, error, true)
            );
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

/// Format an OS error in the style used by Go's syscall package.
pub fn syscall_message(error: &io::Error) -> String {
    let message = error.to_string();
    if error.raw_os_error().is_some() {
        message
            .split(" (os error ")
            .next()
            .unwrap()
            .to_ascii_lowercase()
    } else {
        message
    }
}

fn exec_lookup_error(shell: &OsStr, error: io::Error, explicit: bool) -> io::Error {
    let reason = syscall_message(&error);
    let reason = if explicit
        && shell.as_bytes().contains(&b'/')
        && matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ) {
        format!("stat {}: {reason}", shell.display())
    } else {
        reason
    };
    io::Error::new(error.kind(), format!("exec: {shell:?}: {reason}"))
}

/// Replace the child's environment with raw Unix `KEY=VALUE` entries.
/// Entries without `=` are ignored; the last value for a key wins.
pub fn command_env(command: &mut Command, environ: &[OsString]) {
    command.env_clear().envs(environ.iter().filter_map(|entry| {
        let bytes = entry.as_bytes();
        let equal = bytes.iter().position(|&byte| byte == b'=')?;
        Some((
            OsStr::from_bytes(&bytes[..equal]),
            OsStr::from_bytes(&bytes[equal + 1..]),
        ))
    }));
}

struct Environment<'a> {
    seen: HashSet<&'a [u8]>,
    entries: Vec<CString>,
}

impl<'a> EnvSink<'a> for Environment<'a> {
    fn insert_key(&mut self, key: &'a [u8]) -> bool {
        self.seen.insert(key)
    }

    fn push_entry(&mut self, entry: &'a [u8]) {
        self.entries.push(CString::new(entry).unwrap());
    }

    fn reverse(&mut self) {
        self.entries.reverse();
    }
}

fn dedup_env(environ: &[impl AsRef<OsStr>]) -> Vec<CString> {
    let mut output = Environment {
        seen: HashSet::new(),
        entries: Vec::with_capacity(environ.len()),
    };
    select_env_entries(
        environ.len(),
        |i| environ[i].as_ref().as_bytes(),
        &mut output,
    );
    output.entries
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
    match unix_fs::accessat(
        unix_fs::CWD,
        path,
        unix_fs::Access::EXEC_OK,
        unix_fs::AtFlags::EACCESS,
    ) {
        Ok(()) => Ok(()),
        Err(err) => executable_fallback(err.into(), metadata.permissions().mode()),
    }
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
    if let Some(word) = scan_posix_quoted_word(input) {
        return Some(vec![word]);
    }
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
    assert_eq!(
        shell_words(r#"sh '' "" a''b "c""d""#).unwrap(),
        ["sh", "", "", "ab", "cd"]
    );
}

/// Kill the process group of a live child started with `setpgid = true`.
pub fn kill_command(child: &Child) -> io::Result<()> {
    kill_process_group(child.id())
}

/// Cancel a child by group ID without borrowing its `Child` from the thread
/// responsible for waiting on it. Do not reuse a stale ID once the group exits.
pub fn kill_process_group(group: u32) -> io::Result<()> {
    let group = child_group_id(group)?;
    Ok(process::kill_process_group(group, process::Signal::KILL)?)
}

fn child_group_id(group: u32) -> io::Result<process::Pid> {
    i32::try_from(group)
        .ok()
        .filter(|&pid| pid > 1)
        .and_then(process::Pid::from_raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid process group ID"))
}

/// Wait for a child to exit without reaping it. The caller still owns the PID
/// and must reap the child (for example, with `Child::wait`).
pub fn observe_exit(pid: u32) -> io::Result<()> {
    let pid = i32::try_from(pid)
        .ok()
        .and_then(process::Pid::from_raw)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let options = process::WaitIdOptions::EXITED | process::WaitIdOptions::NOWAIT;
    loop {
        match process::waitid(process::WaitId::Pid(pid), options) {
            Err(rustix::io::Errno::INTR) => continue,
            result => return result.map(|_| ()).map_err(Into::into),
        }
    }
}

// Unused by sif, which only supports Unix. Kept because the Go tests branch on it.
pub const fn is_windows() -> bool {
    false
}

/// Wait until the input or the cancellation descriptor is readable, and report which.
///
/// This is select rather than poll because poll on macOS returns POLLNVAL for `/dev/tty` and can miss
/// the end of a named pipe. On macOS the extended select ABI also handles high descriptors.
pub fn wait_readable(
    fd: Option<BorrowedFd<'_>>,
    cancel: Option<BorrowedFd<'_>>,
    timeout: Option<Duration>,
) -> io::Result<(bool, bool)> {
    let deadline = timeout.map(|t| Instant::now() + t);
    let [input, cancel_raw] = [fd, cancel].map(|fd| fd.map(|fd| fd.as_raw_fd()));
    let nfds = input.max(cancel_raw).map_or(0, |fd| fd + 1);
    let elements = event::fd_set_num_elements(2, nfds);
    // Common low descriptors fit on the stack; larger sets are allocated below.
    let mut stack = [event::FdSetElement::default(); 16];
    let mut heap;
    let set = if elements <= stack.len() {
        &mut stack[..elements]
    } else {
        heap = vec![event::FdSetElement::default(); elements];
        &mut heap
    };
    loop {
        set.fill(event::FdSetElement::default());
        for fd in [input, cancel_raw].into_iter().flatten() {
            event::fd_set_insert(set, fd);
        }
        let left = deadline.map(|d| {
            let left = d.saturating_duration_since(Instant::now());
            event::Timespec {
                tv_sec: left.as_secs().min(i32::MAX as u64) as _,
                tv_nsec: left.subsec_nanos().into(),
            }
        });
        // SAFETY: set has room for all nfds bits, and only contains live
        // descriptors borrowed for this call.
        match unsafe { event::select(nfds, Some(set), None, None, left.as_ref()) } {
            Err(rustix::io::Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
            Ok(0) => return Ok((false, false)),
            Ok(_) => {
                let mut ready = (false, false);
                for fd in event::FdSetIter::new(set) {
                    ready.0 |= input == Some(fd);
                    ready.1 |= cancel_raw == Some(fd);
                }
                return Ok(ready);
            }
        }
    }
}

// Unused by sif: fzf switches the terminal to nonblocking reads, while sif waits with
// `wait_readable`. There is no Go test; the tests here are our own.
pub fn set_nonblock(file: &impl AsFd, nonblock: bool) -> io::Result<()> {
    let fd = file.as_fd();
    let flags = unix_fs::fcntl_getfl(fd)?;
    let mut new_flags = flags;
    new_flags.set(unix_fs::OFlags::NONBLOCK, nonblock);
    if flags != new_flags {
        unix_fs::fcntl_setfl(fd, new_flags)?;
    }
    Ok(())
}

/// Perform a single read syscall (do not restart on EINTR).
pub fn read(fd: BorrowedFd<'_>, buffer: &mut [u8]) -> io::Result<usize> {
    Ok(rustix::io::read(fd, buffer)?)
}

/// Replace the process-wide standard input file descriptor.
pub fn set_stdin(file: &impl AsFd) -> io::Result<()> {
    Ok(rustix::stdio::dup2_stdin(file)?)
}

#[cfg(test)]
mod tests;
