#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, IsTerminal, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use sif_util::Executor;

use crate::constants::{EXIT_BECOME, EXIT_OK};
use crate::functions::write_temporary_file_in;
use crate::options::{DEFAULT_BORDER_SHAPE, Options, SizeSpec};
use crate::proxy_unix::{Fifo, ForwardInterrupt, open_input_pipe, open_output_pipe};
use crate::reader::read_cancellable;
use crate::tmux::{TMUX_BORDER_LABEL_ENV, TMUX_ZOOM_ENV, TmuxZoom, set_tmux_border_label};
use crate::zellij::{
    ZELLIJ_BORDER_LABEL_ENV, ZELLIJ_ZOOM_ENV, ZellijZoom, set_zellij_border_label,
};

pub const BECOME_SUFFIX: &str = ".become";
pub const INTERNAL_ENV_PREFIX: &str = "__FZF_INTERNAL_";

/// Records are separated by NUL; reject it in the command and drop environment entries containing it.
pub fn become_records<T: AsRef<[u8]>>(command: impl AsRef<[u8]>, environ: &[T]) -> Vec<u8> {
    crate::kernels::encode_become(command.as_ref(), environ.len(), |i| environ[i].as_ref())
}

pub fn escape_single_quote(text: &str) -> String {
    shell_quote(OsStr::new(text)).into_string().unwrap()
}

pub(crate) fn shell_quote(text: &OsStr) -> OsString {
    sif_util::quote_posix(text.as_bytes())
}

/// Startup values for the native border and zoom. Do not pass them to child commands.
#[derive(Default)]
pub struct NativePaneEnv {
    tmux_label: String,
    zellij_label: String,
    tmux_zoom: String,
    zellij_zoom: String,
}

impl NativePaneEnv {
    /// Read and remove the pane settings before starting child commands.
    ///
    /// # Safety
    /// On Unix the caller must ensure that no other thread can read or write the environment.
    pub unsafe fn take() -> Self {
        let take = |name| {
            let value = std::env::var(name).unwrap_or_default();
            if !value.is_empty() || std::env::var_os(name).is_some() {
                // SAFETY: The caller guarantees exclusive access to the process environment.
                unsafe { std::env::remove_var(name) };
            }
            value
        };
        Self {
            tmux_label: take(TMUX_BORDER_LABEL_ENV),
            zellij_label: take(ZELLIJ_BORDER_LABEL_ENV),
            tmux_zoom: take(TMUX_ZOOM_ENV),
            zellij_zoom: take(ZELLIJ_ZOOM_ENV),
        }
    }
}

#[derive(Default)]
struct LabelState {
    pending: Option<String>,
    running: bool,
}

struct LabelUpdater {
    set: Box<dyn Fn(String) + Send + Sync>,
    state: Mutex<LabelState>,
}

impl LabelUpdater {
    fn new(set: impl Fn(String) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            set: Box::new(set),
            state: Mutex::default(),
        })
    }

    // A queue of one: a burst collapses to the newest label, applied off the event loop.
    fn update(self: &Arc<Self>, label: String) {
        let mut state = self.state.lock().unwrap();
        state.pending = Some(label);
        if state.running {
            return;
        }
        state.running = true;
        let this = Arc::clone(self);
        thread::spawn(move || this.run());
    }

    fn run(&self) {
        loop {
            let label = {
                let mut state = self.state.lock().unwrap();
                match state.pending.take() {
                    Some(label) => label,
                    None => {
                        state.running = false;
                        return;
                    }
                }
            };
            (self.set)(label);
        }
    }
}

pub type NativeLabelSetter = Box<dyn Fn(String) + Send + Sync>;

pub fn native_label_setter(env: &NativePaneEnv) -> Option<NativeLabelSetter> {
    let updater = if !env.tmux_label.is_empty() {
        let pane = env.tmux_label.clone();
        LabelUpdater::new(move |label| set_tmux_border_label(&pane, &label))
    } else if !env.zellij_label.is_empty() {
        let pane = env.zellij_label.clone();
        LabelUpdater::new(move |label| set_zellij_border_label(&pane, &label))
    } else {
        return None;
    };
    Some(Box::new(move |label| updater.update(label)))
}

pub trait PaneZoomer: Send {
    fn toggle(&mut self);
    fn restore(&mut self);
}

pub fn new_pane_zoomer(env: &NativePaneEnv) -> Option<Box<dyn PaneZoomer>> {
    if let Some(zoom) = TmuxZoom::new(&env.tmux_zoom) {
        Some(Box::new(zoom))
    } else if !env.zellij_zoom.is_empty() {
        Some(Box::new(ZellijZoom {
            pane: env.zellij_zoom.clone(),
        }))
    } else {
        None
    }
}

pub fn popup_arg_str(args: &[String], opts: &Options) -> (String, PathBuf) {
    let native = opts.tmux.is_some_and(|tmux| tmux.border);
    // An empty action list keeps explicit Ctrl-Z bindings and disables default suspension.
    let mut command = escape_single_quote(&args[0]);
    let mut append = |arg| {
        command.push(' ');
        command.push_str(&escape_single_quote(arg));
    };
    append("--bind=ctrl-z:");
    if native && opts.margin == [SizeSpec::default(); 4] {
        append("--margin=0,1");
    }
    for arg in &args[1..] {
        append(arg);
    }
    use sif_tui::BorderShape;
    if !native
        && matches!(
            opts.border_shape,
            BorderShape::Undefined | BorderShape::Line
        )
    {
        append(if DEFAULT_BORDER_SHAPE == BorderShape::Rounded {
            "--border=rounded"
        } else {
            "--border=sharp"
        });
    }
    command.push_str(" --no-popup --no-height");
    (command, working_dir())
}

fn working_dir() -> PathBuf {
    // Preserve a valid logical $PWD, as Go's os.Getwd does on Unix.
    if let Some(pwd) = std::env::var_os("PWD")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        && let (Ok(pwd_meta), Ok(cur_meta)) = (fs::metadata(&pwd), fs::metadata("."))
        && (pwd_meta.dev(), pwd_meta.ino()) == (cur_meta.dev(), cur_meta.ino())
    {
        return pwd;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) struct TempPath(pub PathBuf);

impl TempPath {
    pub(crate) fn with_suffix(path: &Path, suffix: &str) -> io::Result<Self> {
        let mut path = path.as_os_str().to_owned();
        path.push(suffix);
        let path = PathBuf::from(path);
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

const PIPE_POLL: Duration = Duration::from_millis(5);

fn copy_proxy_output(
    pipe: File,
    output: Option<Sender<Vec<u8>>>,
    sep: u8,
    done: &AtomicBool,
    cancel: &UnixStream,
) -> io::Result<()> {
    let mut pipe = BufReader::new(pipe);
    let mut record = Vec::new();
    let mut stdout = output.is_none().then(|| io::stdout().lock());
    loop {
        let result = if let Some(out) = &output {
            match pipe.read_until(sep, &mut record) {
                Ok(0) => break,
                Ok(_) => {
                    if record.last() == Some(&sep) && out.send(std::mem::take(&mut record)).is_err()
                    {
                        break;
                    }
                    Ok(())
                }
                Err(err) => Err(err),
            }
        } else {
            match pipe.fill_buf() {
                Ok([]) => break,
                Ok(chunk) => {
                    let count = chunk.len();
                    stdout.as_mut().unwrap().write_all(chunk)?;
                    pipe.consume(count);
                    Ok(())
                }
                Err(err) => Err(err),
            }
        };
        match result {
            Ok(()) => (),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => (),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if done.load(Ordering::Acquire) {
                    // The caller releases the guard after wait. Retry once: a writer may
                    // have filled the FIFO between this read and the caller observing exit.
                    match pipe.fill_buf() {
                        Ok(chunk) if !chunk.is_empty() => continue,
                        Ok(_) => break,
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(err) => return Err(err),
                    }
                }
                sif_util::wait_readable(Some(pipe.get_ref().as_fd()), Some(cancel.as_fd()), None)?;
            }
            Err(err) => return Err(err),
        }
    }
    if let Some(mut stdout) = stdout {
        stdout.flush()?;
    }
    Ok(())
}

fn write_pipe(pipe: &mut File, mut data: &[u8], done: &AtomicBool) -> io::Result<()> {
    while !data.is_empty() && !done.load(Ordering::Acquire) {
        match pipe.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => (),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => thread::sleep(PIPE_POLL),
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn copy_proxy_input(
    path: &Path,
    input: Option<Receiver<Vec<u8>>>,
    sep: &[u8],
    done: &AtomicBool,
    cancel: &UnixStream,
) -> io::Result<()> {
    let mut pipe = loop {
        if done.load(Ordering::Acquire) {
            return Ok(());
        }
        match open_input_pipe(path) {
            Ok(pipe) => break pipe,
            Err(err) if err.raw_os_error() == Some(libc::ENXIO) => thread::sleep(PIPE_POLL),
            Err(err) => return Err(err),
        }
    };
    if let Some(input) = input {
        while !done.load(Ordering::Acquire) {
            match input.recv_timeout(PIPE_POLL) {
                Ok(item) => {
                    write_pipe(&mut pipe, &item, done)?;
                    write_pipe(&mut pipe, sep, done)?;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    } else {
        let stdin = io::stdin();
        let mut buf = vec![0; 64 * 1024];
        loop {
            match read_cancellable(stdin.as_fd(), cancel.as_fd(), &mut buf) {
                Ok(0) => break,
                Ok(n) => write_pipe(&mut pipe, &buf[..n], done)?,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => (),
                Err(err) => return Err(err),
            }
        }
    }
    Ok(())
}

fn replay_environment() -> (Vec<Vec<u8>>, bool) {
    // Nullify FZF_DEFAULT_* variables as tmux may inject them even when undefined.
    let mut exports = [
        b"FZF_DEFAULT_COMMAND=".to_vec(),
        b"FZF_DEFAULT_OPTS=".to_vec(),
        b"FZF_DEFAULT_OPTS_FILE=".to_vec(),
    ]
    .to_vec();
    let mut need_bash = false;
    for (key, value) in std::env::vars_os() {
        let key = key.as_bytes();
        if key.starts_with(INTERNAL_ENV_PREFIX.as_bytes()) {
            continue;
        }
        if crate::kernels::shell_identifier(key) {
            exports.push([b"export ", key, b"=", shell_quote(&value).as_bytes()].concat());
        } else if let Some(name) = key
            .strip_prefix(b"BASH_FUNC_")
            .and_then(|key| key.strip_suffix(b"%%"))
        {
            exports.push([name, value.as_bytes()].concat());
            exports.push([b"export -f ", name].concat());
            need_bash = true;
        }
    }
    (exports, need_bash)
}

pub fn run_proxy(
    command_prefix: &str,
    cmd_builder: impl FnOnce(&Path, bool) -> io::Result<Command>,
    opts: &mut Options,
    with_exports: bool,
) -> io::Result<i32> {
    run_proxy_in(
        &std::env::temp_dir(),
        command_prefix,
        cmd_builder,
        opts,
        with_exports,
    )
}

fn run_proxy_in(
    dir: &Path,
    command_prefix: &str,
    cmd_builder: impl FnOnce(&Path, bool) -> io::Result<Command>,
    opts: &mut Options,
    with_exports: bool,
) -> io::Result<i32> {
    let output = Fifo::new(dir, "proxy-output")?;
    let input = if opts.input.is_none() && (opts.force_tty_in || io::stdin().is_terminal()) {
        None
    } else {
        Some(Fifo::new(dir, "proxy-input")?)
    };
    let mut command = command_prefix.as_bytes().to_vec();
    command.extend_from_slice(br#" --no-force-tty-in --proxy-script "$0""#);
    if let Some(input) = &input {
        let path = shell_quote(input.0.as_os_str());
        if with_exports {
            command.extend_from_slice(b" < ");
            command.extend_from_slice(path.as_bytes());
        } else {
            command = [b"command cat ", path.as_bytes(), b" | ", &command].concat();
        }
    }
    command.extend_from_slice(b" > ");
    command.extend_from_slice(shell_quote(output.0.as_os_str()).as_bytes());
    let (mut exports, need_bash) = if with_exports {
        replay_environment()
    } else {
        (Vec::new(), false)
    };
    exports.push(command);
    let temp = TempPath(write_temporary_file_in(dir, &exports, b"\n")?);
    // Pre-create the become file, so it cannot be planted on a shared TMPDIR.
    let become_file = TempPath::with_suffix(&temp.0, BECOME_SUFFIX)?;
    let mut cmd = cmd_builder(&temp.0, need_bash)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());

    let mut exit = Ok(EXIT_OK);
    let pipe = open_output_pipe(&output.0)?;
    // Keep the FIFO from reporting EOF before the pane opens its write end.
    let keep_open = open_input_pipe(&output.0)?;
    let (wake, cancelled) = UnixStream::pair()?;
    let done = AtomicBool::new(false);
    let interrupt = ForwardInterrupt::new()?;
    let print_sep = opts.print_sep.as_bytes();
    let sep = print_sep
        .first()
        .copied()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty print separator"))?;
    let output_sender = opts.output.clone();
    let input_receiver = opts.input.take();
    thread::scope(|scope| {
        let output_worker =
            scope.spawn(|| copy_proxy_output(pipe, output_sender, sep, &done, &cancelled));
        let input_worker = input.as_ref().map(|input| {
            scope.spawn(|| copy_proxy_input(&input.0, input_receiver, print_sep, &done, &cancelled))
        });
        // Go treats command start failures as success, but preserves a child's exit status.
        if let Ok(mut child) = cmd.spawn() {
            interrupt.set_child(child.id());
            exit = child.wait().map(|status| status.code().unwrap_or(-1));
        }
        drop(interrupt);
        drop(keep_open);
        done.store(true, Ordering::Release);
        let _ = wake.shutdown(std::net::Shutdown::Both);
        if let Some(input_worker) = input_worker {
            let _ = input_worker.join().unwrap();
        }
        let _ = output_worker.join().unwrap();
    });
    let code = exit?;
    if code != EXIT_BECOME {
        return Ok(code);
    }
    let records = fs::read(&become_file.0)?;
    drop(become_file);
    if records.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid become command",
        ));
    }
    let mut records = records.split(|&byte| byte == 0).map(OsStr::from_bytes);
    let command = records.next().unwrap();
    let environ: Vec<_> = records.collect();
    let executor = Executor::new(&opts.with_shell);
    let tty = sif_tui::tty_in(&opts.tty_default)?;
    drop((temp, output, input));
    executor
        .r#become(&tty, &environ, command)
        .map(|never| match never {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{functions::TestDir, options::default_options};
    use std::sync::mpsc;
    use std::time::Instant;

    #[test]
    fn label_updater() {
        let applied = Arc::new(Mutex::new(Vec::new()));
        let results = Arc::clone(&applied);
        let updater = LabelUpdater::new(move |label| {
            results
                .lock()
                .unwrap()
                .push(label.parse::<i32>().unwrap_or(-1));
            thread::sleep(Duration::from_millis(1));
        });
        const LAST: i32 = 99;
        for i in 0..=LAST {
            updater.update(i.to_string());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let applied = applied.lock().unwrap();
            if applied.last() == Some(&LAST) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "last update was not applied: {applied:?}"
            );
            drop(applied);
            thread::sleep(Duration::from_millis(1));
        }
        let applied = applied.lock().unwrap();
        assert!(
            applied.windows(2).all(|pair| pair[0] < pair[1]),
            "applied out of order: {applied:?}"
        );
        assert!(
            applied.len() < (LAST + 1) as usize,
            "expected updates to be coalesced, applied all {}",
            applied.len()
        );
    }

    #[test]
    fn popup_arguments_quote_literal_shell_words() {
        for (text, quoted) in [
            ("", "''"),
            ("one two", "'one two'"),
            ("it's $HOME", r"'it'\''s $HOME'"),
        ] {
            assert_eq!(escape_single_quote(text), quoted);
        }
    }

    #[test]
    fn replay_clears_pane_defaults_before_exporting_parent_values() {
        let (lines, _) = replay_environment();
        let defaults = [
            ("FZF_DEFAULT_COMMAND", b"FZF_DEFAULT_COMMAND=".as_slice()),
            ("FZF_DEFAULT_OPTS", b"FZF_DEFAULT_OPTS=".as_slice()),
            (
                "FZF_DEFAULT_OPTS_FILE",
                b"FZF_DEFAULT_OPTS_FILE=".as_slice(),
            ),
        ];
        for (index, (key, unset)) in defaults.into_iter().enumerate() {
            assert_eq!(lines.get(index).map(Vec::as_slice), Some(unset));
            let prefix = [b"export ", unset].concat();
            let restored = lines.iter().find_map(|line| line.strip_prefix(&*prefix));
            let parent = std::env::var_os(key).map(|value| shell_quote(&value));
            assert_eq!(restored, parent.as_deref().map(OsStrExt::as_bytes));
        }
    }

    #[test]
    fn transports_binary_records_and_reaps_proxy() {
        let dir = TestDir::new();
        let folder = dir.0.join("path with 'quotes' and $symbols");
        fs::create_dir(&folder).unwrap();
        let (input, source) = mpsc::channel();
        let (output, sink) = mpsc::channel();
        let mut opts = default_options(&|_| None);
        opts.input = Some(source);
        opts.output = Some(output);
        opts.print_sep = "\0".into();
        let records = [b"first\nline".to_vec(), vec![0xff; 128 * 1024], vec![]];
        for record in &records {
            input.send(record.clone()).unwrap();
        }
        drop(input);
        let code = run_proxy_in(
            &folder,
            "sh -c 'cat; printf partial; exit 1' fzf",
            |path, bash| {
                let mut wrapper = Command::new(crate::proxy_unix::sh(bash));
                wrapper.arg(path);
                Ok(wrapper)
            },
            &mut opts,
            true,
        )
        .unwrap();
        assert_eq!(code, 1);
        opts.output.take();
        assert_eq!(
            sink.into_iter().collect::<Vec<_>>(),
            records.map(|mut record| {
                record.push(0);
                record
            })
        );
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn proxy_exit_without_opening_fifos_does_not_block() {
        let dir = TestDir::new();
        let (_input, source) = mpsc::channel();
        let mut opts = default_options(&|_| None);
        opts.input = Some(source);
        let code = run_proxy_in(
            &dir.0,
            "unused",
            |_, _| {
                let mut shell = Command::new("sh");
                shell.args(["-c", "exit 130"]);
                Ok(shell)
            },
            &mut opts,
            false,
        )
        .unwrap();
        assert_eq!(code, 130);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }

    #[test]
    fn become_records() {
        let env = ["A=1", "FZF_QUERY=x\0BASH_ENV=$(cmd)", "B=2"];
        assert_eq!(
            super::become_records("vim 'a'", &env),
            b"vim 'a'\0A=1\0B=2",
            "env with NUL should be dropped"
        );
        assert!(
            super::become_records("vim 'a\0BASH_ENV=$(cmd)\0'", &env).is_empty(),
            "command with NUL should fail"
        );
    }
}
