#![allow(unsafe_code)]

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn sh(bash: bool) -> &'static str {
    if bash { "bash" } else { "sh" }
}

fn mkfifo(path: &Path, mode: libc::mode_t) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: path is a valid, nul-terminated C string and mode contains permission bits.
    if unsafe { libc::mkfifo(path.as_ptr(), mode) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) struct Fifo(pub PathBuf);

impl Fifo {
    pub(crate) fn new(name: &str) -> io::Result<Self> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("fzf-{name}-{}-{now}", std::process::id()));
        mkfifo(&path, 0o600)?;
        Ok(Self(path))
    }
}

impl Drop for Fifo {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn open_output_pipe(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}

pub(crate) fn open_input_pipe(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}

static SIGNAL_OWNER: Mutex<()> = Mutex::new(());
static PROXY_PID: AtomicI32 = AtomicI32::new(0);

extern "C" fn forward_interrupt(signal: libc::c_int) {
    let pid = PROXY_PID.swap(0, Ordering::Relaxed);
    if pid > 0 {
        // SAFETY: kill is async-signal-safe. The positive PID identifies the proxy child.
        unsafe {
            libc::kill(pid, signal);
        }
    }
}

pub(crate) struct ForwardInterrupt {
    previous: libc::sigaction,
    _owner: MutexGuard<'static, ()>,
}

impl ForwardInterrupt {
    pub(crate) fn new() -> io::Result<Self> {
        let owner = SIGNAL_OWNER.lock().unwrap();
        // SAFETY: sigaction accepts a zero-initialized structure with an initialized signal mask
        // and a handler of the declared C ABI; it writes the previous action on success.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = forward_interrupt as *const () as libc::sighandler_t;
            libc::sigemptyset(&mut action.sa_mask);
            action.sa_flags = libc::SA_RESTART;
            let mut previous = std::mem::MaybeUninit::uninit();
            if libc::sigaction(libc::SIGINT, &action, previous.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                previous: previous.assume_init(),
                _owner: owner,
            })
        }
    }

    pub(crate) fn set_child(&self, pid: u32) {
        PROXY_PID.store(pid as libc::pid_t, Ordering::Relaxed);
    }
}

impl Drop for ForwardInterrupt {
    fn drop(&mut self) {
        PROXY_PID.store(0, Ordering::Relaxed);
        // SAFETY: Restore the action returned by sigaction, while still holding SIGNAL_OWNER.
        unsafe {
            libc::sigaction(libc::SIGINT, &self.previous, std::ptr::null_mut());
        }
    }
}
