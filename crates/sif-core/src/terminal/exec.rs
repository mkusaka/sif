use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use sif_tui::Renderer;
use sif_util::util_unix::{Executor, kill_process_group};

use crate::actions::Action;
use crate::functions::remove_files;

use super::event_loop::EventLoop;
use super::placeholder::{ExpandedCommand, PlaceholderJob};
use super::preview::PaneId;
use super::{Config, LockedState, Shared, State, Terminal};

const BLOCK_DURATION: Duration = Duration::from_secs(1);
const MAX_CURRENT_ITEM_ENV_SIZE: usize = 64 * 1024;

pub type Environment = Vec<OsString>;
pub(super) type Callback = Box<dyn FnOnce(&mut EventLoop<'_>) + Send>;
pub(super) type CaptureCallback = Box<dyn FnOnce(&mut EventLoop<'_>, Vec<u8>) + Send>;

pub(super) struct VersionedCallback {
    pub version: u64,
    pub callback: Callback,
}

pub(super) struct RunningCmd {
    pub process_group: Option<u32>,
    pub out: Option<UnixStream>,
    pub temp_files: Vec<PathBuf>,
}

impl RunningCmd {
    pub fn kill(&mut self, exiting: bool) {
        if let Some(group) = self.process_group.take() {
            let _ = kill_process_group(group);
        }
        if exiting {
            if let Some(out) = self.out.take() {
                let _ = out.shutdown(Shutdown::Both);
            }
            remove_files(&self.temp_files);
            self.temp_files.clear();
        }
    }
}

#[derive(Default)]
pub(super) struct CommandWait {
    active: Mutex<usize>,
    reaped: Condvar,
}

pub(super) struct CommandTicket(Arc<CommandWait>);

impl CommandWait {
    pub fn register(self: &Arc<Self>) -> CommandTicket {
        *self.active.lock().unwrap() += 1;
        CommandTicket(Arc::clone(self))
    }

    pub fn wait(&self) {
        drop(
            self.reaped
                .wait_while(self.active.lock().unwrap(), |active| *active != 0)
                .unwrap(),
        );
    }
}

impl Drop for CommandTicket {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap();
        *active -= 1;
        if *active == 0 {
            self.0.reaped.notify_all();
        }
    }
}

#[derive(Default)]
pub(super) struct Background {
    /// Startup holds this from its version check to process registration;
    /// cancellation can observe either the queued job or the registered child.
    pub state: Mutex<BackgroundState>,
    pub slot_available: Condvar,
}

#[derive(Default)]
pub(super) struct BackgroundState {
    pub version: u64,
    pub queue: HashMap<Action, VecDeque<BackgroundJob>>,
    pub per_action_active: HashMap<Action, usize>,
    pub active: usize,
    pub running: HashMap<u32, RunningCmd>,
}

pub(super) struct BackgroundJob {
    pub version: u64,
    pub command: PlaceholderJob,
    pub env: Environment,
    pub first_line_only: bool,
    pub done: CaptureCallback,
}

pub(super) struct Become {
    pub executor: Arc<Executor>,
    pub tty_in: File,
    pub command: ExpandedCommand,
    pub env: Environment,
    pub proxy_script: String,
}

impl Become {
    fn run(self) -> io::Result<()> {
        if self.proxy_script.is_empty() {
            return self
                .executor
                .r#become(&self.tty_in, &self.env, &self.command.command)
                .map(|never| match never {});
        }
        use std::io::Write;
        let entries: Vec<_> = self
            .env
            .iter()
            .map(|entry| entry.as_os_str().as_bytes())
            .collect();
        let records = crate::proxy::become_records(self.command.command.as_bytes(), &entries);
        let path = format!("{}{}", self.proxy_script, crate::proxy::BECOME_SUFFIX);
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?
            .write_all(&records)
    }
}

impl Terminal {
    pub fn environ(&self) -> Environment {
        self.0
            .state
            .lock()
            .unwrap()
            .environ_impl(&self.0.config, None)
    }

    /// A successful direct become never returns. A proxy handoff can return
    /// after writing the become payload for the containing process.
    pub fn run_become(&self) -> io::Result<()> {
        let pending = self.0.become_slot.lock().unwrap().take();
        if let Some(pending) = pending {
            pending.run()
        } else {
            Ok(())
        }
    }
}

pub(super) fn is_optional_window_env(entry: &OsStr) -> bool {
    let key = entry
        .as_bytes()
        .split(|&byte| byte == b'=')
        .next()
        .unwrap_or_default();
    matches!(
        key,
        b"FZF_CURRENT_ITEM"
            | b"FZF_NTH"
            | b"FZF_WITH_NTH"
            | b"FZF_RAW"
            | b"FZF_WRAP"
            | b"FZF_CLICK_HEADER_WORD"
            | b"FZF_CLICK_HEADER_NTH"
            | b"FZF_CLICK_FOOTER_WORD"
            | b"FZF_PREVIEW_LABEL"
            | b"FZF_PREVIEW_LINES"
            | b"FZF_PREVIEW_COLUMNS"
            | b"FZF_PREVIEW_TOP"
            | b"FZF_PREVIEW_LEFT"
            | b"FZF_PREVIEW2_LABEL"
            | b"FZF_PREVIEW2_LINES"
            | b"FZF_PREVIEW2_COLUMNS"
            | b"FZF_PREVIEW2_TOP"
            | b"FZF_PREVIEW2_LEFT"
    )
}

impl State {
    pub fn environ_impl(&self, config: &Config, target: Option<PaneId>) -> Environment {
        todo!("environImpl")
    }

    fn add_click_header_word(&self, config: &Config, env: &mut Environment) {
        todo!("addClickHeaderWord")
    }

    fn add_click_footer_word(&self, config: &Config, env: &mut Environment) {
        todo!("addClickFooterWord")
    }
}

/// The child owns the write end. A cloned read endpoint can interrupt a drain
/// on shutdown even when a descendant has inherited the write end.
pub(super) fn start_capture(mut command: Command) -> io::Result<(Child, UnixStream)> {
    let (out, writer) = UnixStream::pair()?;
    command.stdout(OwnedFd::from(writer));
    let child = command.spawn()?;
    Ok((child, out))
}

pub(super) fn finish_capture(mut child: Child, out: UnixStream, first_line_only: bool) -> Vec<u8> {
    let mut reader = BufReader::new(&out);
    let mut bytes = Vec::new();
    if first_line_only {
        if reader.read_until(b'\n', &mut bytes).is_ok() && bytes.last() == Some(&b'\n') {
            // Drain while the child exits, then interrupt the drain even if
            // a descendant inherited stdout and did not close it.
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    let _ = io::copy(&mut reader, &mut io::sink());
                });
                let _ = child.wait();
                let _ = out.shutdown(Shutdown::Read);
            });
        } else {
            let _ = child.wait();
        }
        while matches!(bytes.last(), Some(b'\r' | b'\n')) {
            bytes.pop();
        }
    } else {
        let _ = reader.read_to_end(&mut bytes);
        let _ = child.wait();
    }
    bytes
}

impl Shared {
    pub fn cancel_background(&self, exiting: bool) {
        let mut background = self.background.state.lock().unwrap();
        background.version += 1;
        background.queue.clear();
        for running in background.running.values_mut() {
            running.kill(exiting);
        }
    }

    pub fn dispatch_async(&self) {
        todo!("dispatchAsync")
    }
}

impl LockedState<'_> {
    pub fn close_tui(&mut self) {
        self.shared.cancel_background(true);
        for pane in self.previews.iter() {
            if let Some(worker) = &pane.worker {
                worker.stop();
            }
        }
        if self.layout.zoomed && !self.shared.config.clean_exit {
            self.layout.zoomed = false;
            self.redraw_screen();
            self.flush();
        }
        if let Some(zoom) = &mut self.pane_zoom {
            zoom.restore();
        }
        self.renderer.close();
    }

    pub fn redraw_screen(&mut self) {
        let zoomed = self.layout.zoomed;
        self.renderer.zoom(zoomed);
        self.renderer.clear();
        self.renderer.refresh();
        self.print_all(true);
    }

    pub fn full_redraw(&mut self) {
        let mut active = [false; 2];
        for pane in self.previews.iter() {
            active[pane.id as usize] = pane.active;
        }
        self.redraw_screen();
        let shared = self.shared;
        for id in self.previews.ids() {
            if !active[id as usize] && self.previews[id].active {
                if self.list_held() {
                    self.previews[id].list_version = -1;
                } else {
                    self.refresh_preview(shared, id);
                }
            }
        }
    }

    pub fn capture_line(&mut self, template: &str) -> Vec<u8> {
        self.execute_command(template, false, true, true, true, None)
    }

    pub fn capture_lines(&mut self, template: &str) -> Vec<u8> {
        self.execute_command(template, false, true, true, false, None)
    }

    pub fn capture_async(
        &mut self,
        action: &Action,
        first_line_only: bool,
        callback: CaptureCallback,
    ) {
        todo!("captureAsync")
    }

    pub fn execute_command(
        &mut self,
        template: &str,
        force_plus: bool,
        background: bool,
        capture: bool,
        first_line_only: bool,
        info: Option<&[u8]>,
    ) -> Vec<u8> {
        todo!("executeCommand")
    }
}
