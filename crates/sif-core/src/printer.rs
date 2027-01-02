use std::{
    io::{self, Write},
    sync::mpsc::Sender,
};

use crate::kernels::{BlockWriter, flush_buffer, print_record, print_rune_record};

const CAPACITY: usize = 64 * 1024;

struct StreamWriter<'a>(&'a mut (dyn Write + Send));

impl BlockWriter for StreamWriter<'_> {
    #[inline]
    fn write_block(&mut self, block: &[u8]) {
        let _ = self.0.write_all(block).and_then(|()| self.0.flush());
    }
}

/// Destination for accepted records.
///
/// One write per record dominates a large selection, so stdout records are
/// gathered into blocks. Call [`Printer::flush`] before waiting for more input
/// or handing stdout to another writer; dropping the printer flushes as well.
pub struct Printer(Target);

enum Target {
    Discard,
    Records(Sender<Vec<u8>>),
    Stream {
        out: Box<dyn Write + Send>,
        separator: u8,
        pending: Vec<u8>,
    },
}

impl Printer {
    pub fn discard() -> Self {
        Self(Target::Discard)
    }

    /// Send each record, without a separator, to an embedding application.
    pub fn records(output: Sender<Vec<u8>>) -> Self {
        Self(Target::Records(output))
    }

    pub fn stdout(separator: u8) -> Self {
        Self::stream(io::stdout(), separator)
    }

    pub(crate) fn stream(out: impl Write + Send + 'static, separator: u8) -> Self {
        Self(Target::Stream {
            out: Box::new(out),
            separator,
            pending: Vec::new(),
        })
    }

    #[inline]
    pub fn print(&mut self, record: &[u8]) {
        match &mut self.0 {
            Target::Discard => {}
            Target::Records(output) => {
                let _ = output.send(record.into());
            }
            Target::Stream {
                out,
                separator,
                pending,
            } => print_record(
                &mut StreamWriter(out.as_mut()),
                pending,
                record,
                *separator,
                CAPACITY,
            ),
        }
    }

    /// Print decoded text without building an intermediate string.
    pub(crate) fn print_runes(&mut self, runes: &[char]) {
        let Target::Stream {
            out,
            separator,
            pending,
        } = &mut self.0
        else {
            return self.print(runes.iter().collect::<String>().as_bytes());
        };
        print_rune_record(
            &mut StreamWriter(out.as_mut()),
            pending,
            runes,
            *separator,
            CAPACITY,
        );
    }

    /// Write out every record printed so far. Errors are ignored, as in fzf.
    pub fn flush(&mut self) {
        if let Target::Stream { out, pending, .. } = &mut self.0 {
            flush_buffer(&mut StreamWriter(out.as_mut()), pending);
        }
    }
}

impl Drop for Printer {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, mpsc::channel};

    use super::*;

    #[derive(Clone, Default)]
    struct Writes(Arc<Mutex<Vec<Vec<u8>>>>);

    impl Write for Writes {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().push(bytes.into());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn records_are_written_together_on_flush_and_drop() {
        let writes = Writes::default();
        let mut printer = Printer::stream(writes.clone(), b'\0');
        printer.print(b"a");
        printer.print(b"");
        assert!(writes.0.lock().unwrap().is_empty());
        printer.flush();
        printer.flush();
        assert_eq!(*writes.0.lock().unwrap(), [b"a\0\0"]);
        printer.print(b"b\nc");
        drop(printer);
        assert_eq!(*writes.0.lock().unwrap(), [&b"a\0\0"[..], b"b\nc\0"]);
    }

    #[test]
    fn decoded_text_is_printed_as_utf8() {
        let text = "aé界🙂\0z";
        let runes: Vec<_> = text.chars().collect();
        let writes = Writes::default();
        let mut printer = Printer::stream(writes.clone(), b'\n');
        printer.print_runes(&runes);
        printer.print_runes(&[]);
        printer.flush();
        assert_eq!(
            writes.0.lock().unwrap()[0],
            format!("{text}\n\n").as_bytes()
        );
        printer.print_runes(&vec!['界'; CAPACITY / 3]);
        assert_eq!(writes.0.lock().unwrap()[1].len(), CAPACITY / 3 * 3 + 1);
        let (sender, receiver) = channel();
        Printer::records(sender).print_runes(&runes);
        assert_eq!(receiver.try_recv().unwrap(), text.as_bytes());
    }

    #[test]
    fn a_full_block_is_written_without_an_explicit_flush() {
        let writes = Writes::default();
        let mut printer = Printer::stream(writes.clone(), b'\n');
        printer.print(&[b'x'; CAPACITY - 2]);
        assert!(writes.0.lock().unwrap().is_empty());
        printer.print(b"");
        assert_eq!(writes.0.lock().unwrap()[0].len(), CAPACITY);
    }

    #[test]
    fn embedded_output_receives_records_immediately() {
        let (sender, receiver) = channel();
        let mut printer = Printer::records(sender);
        printer.print(b"a");
        assert_eq!(receiver.try_recv().unwrap(), b"a");
        Printer::discard().print(b"ignored");
    }
}
