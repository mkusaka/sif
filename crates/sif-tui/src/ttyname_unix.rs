//! Discover the controlling tty using stderr's device number.

use crate::light::DEFAULT_TTY_DEVICE;
use crate::light_unix::{is_tty, stderr_rdev};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
use std::path::{Path, PathBuf};

fn ttyname() -> Option<PathBuf> {
    let rdev = stderr_rdev().ok()?;
    for dir in ["/dev/pts", "/dev"] {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        // Go's ReadDir orders entries by name and Info does not follow symlinks.
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_unstable_by_key(|e| e.file_name());
        for entry in entries {
            if entry.metadata().is_ok_and(|info| info.rdev() == rdev) {
                return Some(entry.path());
            }
        }
    }
    None
}

fn open_tty(tty_default: &str, write: bool) -> io::Result<File> {
    let open = |path: &Path| OpenOptions::new().read(!write).write(write).open(path);
    if !tty_default.is_empty()
        && let Ok(file) = open(Path::new(tty_default))
        && (tty_default == DEFAULT_TTY_DEVICE || is_tty(file.as_raw_fd()))
    {
        return Ok(file);
    }
    if let Some(path) = ttyname()
        && let Ok(file) = open(&path)
    {
        return Ok(file);
    }
    if tty_default != DEFAULT_TTY_DEVICE
        && let Ok(file) = open(Path::new(DEFAULT_TTY_DEVICE))
    {
        return Ok(file);
    }
    Err(io::Error::other("failed to open /dev/tty"))
}

pub fn tty_in(tty_default: &str) -> io::Result<File> {
    open_tty(tty_default, false)
}
pub fn tty_out(tty_default: &str) -> io::Result<File> {
    open_tty(tty_default, true)
}
