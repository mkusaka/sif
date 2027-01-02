use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::kernels::{history_excess, history_next, history_previous, trim_line_edges};

pub const DEFAULT_HISTORY_MAX: usize = 1000;

#[derive(Clone, Debug)]
pub struct History {
    path: PathBuf,
    lines: Vec<Vec<u8>>,
    modified: HashMap<usize, Vec<u8>>,
    pub max_size: usize,
    cursor: usize,
}

impl History {
    pub fn new(path: impl AsRef<Path>, max_size: usize) -> io::Result<Self> {
        let path = path.as_ref();
        let format_error = |err: io::Error| {
            let msg = if err.kind() == io::ErrorKind::PermissionDenied {
                format!("permission denied: {}", path.display())
            } else {
                format!("invalid history file: {}: {err}", path.display())
            };
            io::Error::new(err.kind(), msg)
        };
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                history_file(path).map_err(format_error)?;
                Vec::new()
            }
            Err(err) => return Err(format_error(err)),
        };
        let data = trim_line_edges(&data, false);
        let mut lines: Vec<_> = data.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect();
        if !data.is_empty() {
            lines.push(Vec::new());
        }
        Ok(Self {
            path: path.into(),
            max_size,
            cursor: lines.len() - 1,
            lines,
            modified: HashMap::new(),
        })
    }

    pub fn append(&mut self, line: impl AsRef<[u8]>) -> io::Result<()> {
        let line = line.as_ref();
        if line.is_empty() {
            return Ok(());
        }
        *self.lines.last_mut().unwrap() = line.to_vec();
        let excess = history_excess(self.lines.len(), self.max_size);
        self.lines.drain(..excess);
        self.lines.push(Vec::new());
        history_file(&self.path)?.write_all(&self.lines.join(&b'\n'))
    }

    pub fn override_line(&mut self, text: impl Into<Vec<u8>>) {
        if self.cursor == self.lines.len() - 1 {
            self.lines[self.cursor] = text.into();
        } else if self.cursor < self.lines.len() - 1 {
            self.modified.insert(self.cursor, text.into());
        }
    }

    pub fn current(&self) -> &[u8] {
        self.modified
            .get(&self.cursor)
            .unwrap_or_else(|| &self.lines[self.cursor])
    }

    pub fn previous(&mut self) -> &[u8] {
        self.cursor = history_previous(self.cursor);
        self.current()
    }

    #[allow(clippy::should_implement_trait)] // At the end, keep returning the editable query.
    pub fn next(&mut self) -> &[u8] {
        self.cursor = history_next(self.cursor, self.lines.len() - 1);
        self.current()
    }
}

fn history_file(path: &Path) -> io::Result<fs::File> {
    OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::TestDir;

    #[test]
    fn history() {
        let max_history = 50;
        for path in ["/etc", "/proc"] {
            assert!(
                History::new(path, max_history).is_err(),
                "Error expected for: {path}"
            );
        }
        let dir = TestDir::new();
        let file = dir.0.join("history");
        fs::File::create(&file).unwrap();
        {
            let mut h = History::new(&file, max_history).unwrap();
            for _ in 0..max_history + 10 {
                h.append("foobar").unwrap();
            }
        }
        {
            let h = History::new(&file, max_history).unwrap();
            assert_eq!(h.lines.len(), max_history + 1);
            for line in &h.lines[..max_history] {
                assert_eq!(line, b"foobar");
            }
        }
        {
            let mut h = History::new(&file, max_history).unwrap();
            h.append("barfoo").unwrap();
            h.append("").unwrap();
            h.append("foobarbaz").unwrap();
        }
        let mut h = History::new(&file, max_history).unwrap();
        assert_eq!(h.lines.len(), max_history + 1);
        assert_eq!(h.lines[max_history - 3], b"foobar");
        assert_eq!(h.lines[max_history - 2], b"barfoo");
        assert_eq!(h.lines[max_history - 1], b"foobarbaz");

        h.override_line("unfinished query");
        assert_eq!(h.previous(), b"foobarbaz");
        h.override_line("edited history entry");
        assert_eq!(h.previous(), b"barfoo");
        assert_eq!(h.next(), b"edited history entry");
        assert_eq!(h.next(), b"unfinished query");
        assert_eq!(h.next(), b"unfinished query");
        for _ in 0..max_history {
            h.previous();
        }
        assert_eq!(h.previous(), b"foobar");
    }
}
