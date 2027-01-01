//! Borrow names from directory records and pack them into worker-local sort storage.

use std::os::fd::BorrowedFd;
use std::path::Path;

use rustix::fs::{AtFlags, FileType, statat};
use rustix::io::{Errno, Result};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    File,
    Symlink,
    Other,
    Dir,
}

struct Entry {
    start: usize,
    end: usize,
    kind: Kind,
}

#[derive(Default)]
pub(super) struct Entries {
    names: Vec<u8>,
    entries: Vec<Entry>,
    #[cfg(target_os = "linux")]
    buffer: platform::ReadBuffer,
}

impl Entries {
    pub(super) fn read(&mut self, path: &Path) -> Result<()> {
        self.names.clear();
        self.entries.clear();
        platform::read(
            path,
            #[cfg(target_os = "linux")]
            &mut self.buffer,
            |dir, name, file_type| {
                if matches!(name, b"" | b"." | b"..") {
                    return Ok(());
                }
                let kind = classify(dir, name, file_type)?;
                if let Some(kind) = kind {
                    let start = self.names.len();
                    self.names.extend_from_slice(name);
                    self.entries.push(Entry {
                        start,
                        end: self.names.len(),
                        kind,
                    });
                }
                Ok(())
            },
        )?;
        self.entries.sort_unstable_by(|a, b| {
            // Go's SortFilesFirst sorts regular files, then all other non-
            // directories, then directories. Each group is sorted bytewise.
            fn group(kind: Kind) -> u8 {
                match kind {
                    Kind::File => 0,
                    Kind::Dir => 2,
                    _ => 1,
                }
            }
            group(a.kind)
                .cmp(&group(b.kind))
                .then_with(|| self.names[a.start..a.end].cmp(&self.names[b.start..b.end]))
        });
        Ok(())
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&[u8], Kind)> {
        self.entries
            .iter()
            .map(|ent| (&self.names[ent.start..ent.end], ent.kind))
    }
}

fn classify(dir: BorrowedFd<'_>, name: &[u8], mut kind: FileType) -> Result<Option<Kind>> {
    if kind == FileType::Unknown {
        let stat = match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            Err(Errno::NOENT) => return Ok(None), // removed since readdir
            Err(err) => return Err(err),
        };
        kind = FileType::from_raw_mode(stat.st_mode);
    }
    Ok(Some(match kind {
        FileType::RegularFile => Kind::File,
        FileType::Directory => Kind::Dir,
        FileType::Symlink => Kind::Symlink,
        _ => Kind::Other,
    }))
}

#[cfg(target_os = "linux")]
mod platform {
    use std::mem::MaybeUninit;
    use std::os::fd::AsFd;

    use rustix::fs::{CWD, Mode, OFlags, RawDir, openat};

    use super::*;

    pub(super) struct ReadBuffer([MaybeUninit<u8>; 32 * 1024]);

    impl Default for ReadBuffer {
        fn default() -> Self {
            Self([MaybeUninit::uninit(); 32 * 1024])
        }
    }

    pub(super) fn read(
        path: &Path,
        buf: &mut ReadBuffer,
        mut visit: impl FnMut(BorrowedFd<'_>, &[u8], FileType) -> Result<()>,
    ) -> Result<()> {
        let fd = rustix::io::retry_on_intr(|| {
            openat(
                CWD,
                path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
        })?;
        let mut dir = RawDir::new(&fd, &mut buf.0);
        while let Some(entry) = dir.next() {
            match entry {
                Ok(entry) if entry.ino() != 0 => {
                    visit(fd.as_fd(), entry.file_name().to_bytes(), entry.file_type())?;
                }
                Ok(_) | Err(Errno::INTR) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    #![allow(unsafe_code)]

    use std::ptr::NonNull;

    use rustix::path::Arg;

    use super::*;

    struct DirStream(NonNull<libc::DIR>);

    impl Drop for DirStream {
        fn drop(&mut self) {
            // SAFETY: The stream was returned by opendir and is owned by self.
            unsafe { libc::closedir(self.0.as_ptr()) };
        }
    }

    pub(super) fn read(
        path: &Path,
        mut visit: impl FnMut(BorrowedFd<'_>, &[u8], FileType) -> Result<()>,
    ) -> Result<()> {
        // SAFETY: Darwin returns the calling thread's errno slot, valid on this thread.
        let errno = unsafe { libc::__error() };
        let last_error = || {
            // SAFETY: This closure reads the calling thread's errno after a failed call.
            Errno::from_raw_os_error(unsafe { *errno })
        };
        let stream = path.into_with_c_str(|path| {
            rustix::io::retry_on_intr(|| {
                // SAFETY: path is a NUL-terminated string valid for this call.
                NonNull::new(unsafe { libc::opendir(path.as_ptr()) })
                    .map(DirStream)
                    .ok_or_else(last_error)
            })
        })?;
        // SAFETY: The open stream owns the descriptor for the duration of the borrow.
        let fd = unsafe { libc::dirfd(stream.0.as_ptr()) };
        if fd < 0 {
            return Err(last_error());
        }
        // SAFETY: fd is a valid descriptor owned by stream, which outlives the loop.
        let fd = unsafe { BorrowedFd::borrow_raw(fd) };
        loop {
            // SAFETY: The stream is live and no other thread reads from it. Reset errno
            // to distinguish end of stream from an error, as required by readdir.
            let entry = unsafe {
                *errno = 0;
                libc::readdir(stream.0.as_ptr())
            };
            if entry.is_null() {
                // SAFETY: Read the same thread-local slot just used by readdir.
                match unsafe { *errno } {
                    0 => return Ok(()),
                    libc::EINTR => continue,
                    err => return Err(Errno::from_raw_os_error(err)),
                }
            }
            // SAFETY: readdir returned a live record until the next call on this
            // stream. Read just the fields and d_namlen bytes, not a full dirent.
            let (ino, kind, name) = unsafe {
                (
                    (*entry).d_ino,
                    (*entry).d_type,
                    std::slice::from_raw_parts(
                        (&raw const (*entry).d_name).cast::<u8>(),
                        usize::from((*entry).d_namlen),
                    ),
                )
            };
            if ino != 0 {
                let kind = match kind {
                    libc::DT_REG => FileType::RegularFile,
                    libc::DT_DIR => FileType::Directory,
                    libc::DT_LNK => FileType::Symlink,
                    libc::DT_UNKNOWN => FileType::Unknown,
                    _ => FileType::Socket, // any other non-directory type
                };
                visit(fd, name, kind)?;
            }
        }
    }
}
