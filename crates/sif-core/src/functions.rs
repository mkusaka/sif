use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn create_temp(dir: &Path, prefix: &str) -> io::Result<(PathBuf, File)> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for attempt in 0..10_000 {
        let path = dir.join(format!("{prefix}{}-{stamp}-{attempt}", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "temporary file names exhausted",
    ))
}

/// Writes each record followed by `print_sep`, including one separator for empty input.
pub fn write_temporary_file(
    data: &[impl AsRef<[u8]>],
    print_sep: impl AsRef<[u8]>,
) -> io::Result<PathBuf> {
    write_temporary_file_in(&std::env::temp_dir(), data, print_sep.as_ref())
}

pub(crate) fn write_temporary_file_in(
    dir: &Path,
    data: &[impl AsRef<[u8]>],
    sep: &[u8],
) -> io::Result<PathBuf> {
    let (path, file) = create_temp(dir, "fzf-temp-")?;
    let result = (|| {
        let mut file = BufWriter::new(file);
        if data.is_empty() {
            file.write_all(sep)?;
        }
        for record in data {
            file.write_all(record.as_ref())?;
            file.write_all(sep)?;
        }
        file.flush()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&path);
    }
    result.map(|()| path)
}

pub fn remove_files(files: &[impl AsRef<OsStr>]) {
    for name in files {
        let _ = fs::remove_file(Path::new(name));
    }
}

#[cfg(test)]
pub(crate) struct TestDir(pub PathBuf);

#[cfg(test)]
impl TestDir {
    pub(crate) fn new() -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/io-tests");
        fs::create_dir_all(&dir).unwrap();
        let (path, file) = create_temp(&dir, "test-").unwrap();
        drop(file);
        let path = path.with_extension("dir");
        fs::create_dir(&path).unwrap();
        // Keep the name reserved while the directory exists. Parallel tests
        // can receive the same wall-clock timestamp.
        Self(path)
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let _ = fs::remove_file(self.0.with_extension(""));
    }
}
