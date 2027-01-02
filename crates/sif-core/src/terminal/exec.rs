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
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use sif_tui::{Renderer, Window, tty_in, tty_out};
use sif_util::util::is_tty;
use sif_util::util_unix::{Executor, command_env, kill_process_group};

use crate::actions::Action;
use crate::ansi::strip_ansi;
use crate::constants::{MAX_BG_PROCESSES, MAX_BG_PROCESSES_PER_ACTION};
use crate::functions::remove_files;
use crate::options::{InfoStyle, LayoutType};
use crate::tokenizer::{Delimiter, ranges_to_string, tokenize_decoded_fields};

use super::event_loop::{EventLoop, LoopEvent};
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
    /// Move the printer out when select-one/exit-zero bypasses the terminal loop.
    pub(crate) fn take_printer(&self) -> crate::options::Printer {
        std::mem::replace(
            &mut self.0.state.lock().unwrap().output.printer,
            crate::options::Printer::discard(),
        )
    }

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
        let mut env = Vec::new();
        for (mut key, value) in std::env::vars_os() {
            if !is_optional_window_env(&key) {
                key.push("=");
                key.push(value);
                env.push(key);
            }
        }
        if let Some(addr) = &config.listen_addr
            && !addr.sock.is_empty()
        {
            push_env(&mut env, "FZF_SOCK", &addr.sock);
        }
        if let Some(port) = self.listen_port {
            env.push(format!("FZF_PORT={port}").into());
        }
        let idle = self.binding.last_activity.elapsed().as_millis();
        let (header_line, header_col) = self.sections.click_header.unwrap_or_default();
        let (footer_line, footer_col) = self.sections.click_footer.unwrap_or_default();
        for entry in [
            format!("FZF_QUERY={}", self.input.text.iter().collect::<String>()),
            format!("FZF_IDLE_TIME={}", idle / 1000),
            format!("FZF_IDLE_TIME_MS={idle}"),
            format!("FZF_TOTAL_COUNT={}", self.info.count),
            format!("FZF_MATCH_COUNT={}", self.list.result_merger.len()),
            format!("FZF_SELECT_COUNT={}", self.list.selected.len()),
            format!("FZF_LINES={}", self.layout.area_lines),
            format!("FZF_COLUMNS={}", self.layout.area_columns),
            format!(
                "FZF_POS={}",
                (self.list.merger.len() as i64).min(i64::from(self.list.cy) + 1)
            ),
            format!("FZF_CLICK_HEADER_LINE={header_line}"),
            format!("FZF_CLICK_HEADER_COLUMN={header_col}"),
            format!("FZF_CLICK_FOOTER_LINE={footer_line}"),
            format!("FZF_CLICK_FOOTER_COLUMN={footer_col}"),
        ] {
            env.push(entry.into());
        }
        let direction = if self.layout.kind == LayoutType::Default {
            "up"
        } else {
            "down"
        };
        let input_state = if self.input.inputless {
            "hidden"
        } else if self.input.paused {
            "disabled"
        } else {
            "enabled"
        };
        for (key, value) in [
            ("FZF_ACTION", self.binding.last_action.name().as_ref()),
            ("FZF_KEY", &self.binding.last_key),
            ("FZF_PROMPT", &self.input.prompt_string),
            ("FZF_GHOST", &self.input.ghost),
            ("FZF_POINTER", &self.decorations.pointer),
            ("FZF_BORDER_LABEL", &self.labels.outer.opts.label),
            ("FZF_LIST_LABEL", &self.labels.list.opts.label),
            ("FZF_INPUT_LABEL", &self.labels.input.opts.label),
            ("FZF_HEADER_LABEL", &self.labels.header.opts.label),
            ("FZF_FOOTER_LABEL", &self.labels.footer.opts.label),
            ("FZF_DIRECTION", direction),
            ("FZF_INPUT_STATE", input_state),
        ] {
            push_env(&mut env, key, value);
        }
        if !self.search.nth_current.is_empty() {
            push_env(
                &mut env,
                "FZF_NTH",
                ranges_to_string(&self.search.nth_current),
            );
        }
        if !self.search.with_nth_expr.is_empty() {
            push_env(&mut env, "FZF_WITH_NTH", &self.search.with_nth_expr);
        }
        if self.list.raw {
            push_env(
                &mut env,
                "FZF_RAW",
                if self.list.is_current_item_match() {
                    "1"
                } else {
                    "0"
                },
            );
        }
        if self.decorations.wrap {
            push_env(
                &mut env,
                "FZF_WRAP",
                if self.decorations.wrap_word {
                    "word"
                } else {
                    "char"
                },
            );
        }
        if let Some(item) = self.list.current_item() {
            let bytes = item.as_bytes(config.ansi);
            if bytes.len() <= MAX_CURRENT_ITEM_ENV_SIZE && !bytes.contains(&0) {
                push_env(&mut env, "FZF_CURRENT_ITEM", OsStr::from_bytes(&bytes));
            }
        }
        self.add_click_header_word(config, &mut env);
        self.add_click_footer_word(config, &mut env);
        let mut add_preview = |pane: &super::preview::PreviewPane, prefix: &str| {
            push_env(&mut env, &format!("{prefix}LABEL"), &pane.label.opts.label);
            if let Some(window) = &pane.window {
                let (height, width) = (window.height(), window.width());
                if target.is_some() {
                    env.push(format!("LINES={height}").into());
                    env.push(format!("COLUMNS={width}").into());
                }
                env.extend([
                    OsString::from(format!("{prefix}LINES={height}")),
                    format!("{prefix}COLUMNS={width}").into(),
                    format!("{prefix}TOP={}", self.renderer.top() + window.top()).into(),
                    format!("{prefix}LEFT={}", window.left()).into(),
                ]);
            }
        };
        if let Some(target) = target {
            if let Some(pane) = self.previews.get(target) {
                add_preview(pane, "FZF_PREVIEW_");
            }
        } else {
            add_preview(self.previews.primary(), "FZF_PREVIEW_");
            if let Some(pane) = self.previews.secondary_preview() {
                add_preview(pane, "FZF_PREVIEW2_");
            }
        }
        env
    }

    fn add_click_header_word(&self, config: &Config, env: &mut Environment) {
        let Some((line, col)) = self.sections.click_header else {
            return;
        };
        let (Ok(line), col) = (usize::try_from(line - 1), col - 1) else {
            return;
        };
        let sections = &self.sections;
        let mut headers: Vec<_> = sections
            .header
            .iter()
            .map(|item| item.text.to_bytes())
            .collect();
        let literals = sections
            .header0
            .iter()
            .map(|line| std::borrow::Cow::Borrowed(line.as_bytes()));
        if self.layout.kind == LayoutType::Default {
            headers.reverse();
        }
        if self.layout.kind == LayoutType::Reverse {
            headers = literals.chain(headers).collect();
        } else {
            headers.extend(literals);
        }
        let mut nth_base = 0;
        for (idx, header) in headers.iter().take(line.saturating_add(1)).enumerate() {
            let stripped = strip_ansi(header);
            let words = tokenize_decoded_fields(&stripped, &config.delimiter);
            if idx != line {
                nth_base += words.len();
                continue;
            }
            if stripped.is_empty() {
                return;
            }
            let mut prefix_width = 0;
            let mut prefix = 0;
            for (token_idx, token) in words.iter().enumerate() {
                let end = token.prefix_length as usize;
                prefix_width += self
                    .metrics
                    .display_width_with_prefix(&stripped[prefix..end], prefix_width);
                prefix = end;
                let (word, _) = self
                    .metrics
                    .process_tabs(&token.text.to_runes(), prefix_width);
                let word = std::str::from_utf8(&word)
                    .unwrap()
                    .trim_end_matches(char::is_whitespace);
                let width = self
                    .metrics
                    .display_width_with_prefix(word.as_bytes(), prefix_width);
                let min_pos = word
                    .find(|ch: char| !ch.is_whitespace())
                    .map_or(-1, |pos| pos as i32);
                if col >= min_pos && col >= prefix_width && col < prefix_width + width {
                    push_env(env, "FZF_CLICK_HEADER_WORD", word);
                    let suffix = if line + 1 == headers.len() && token_idx + 1 == words.len() {
                        ".."
                    } else {
                        ""
                    };
                    env.push(
                        format!("FZF_CLICK_HEADER_NTH={}{suffix}", nth_base + token_idx + 1).into(),
                    );
                    return;
                }
            }
        }
    }

    fn add_click_footer_word(&self, _config: &Config, env: &mut Environment) {
        let Some((line, col)) = self.sections.click_footer else {
            return;
        };
        let Some(line) = usize::try_from(line - 1)
            .ok()
            .and_then(|idx| self.sections.footer.get(idx))
        else {
            return;
        };
        // Unlike the header, the footer always splits on whitespace.
        let (line, _) = self
            .metrics
            .process_tabs_str(&strip_ansi(line.as_bytes()), 0);
        let col = col - 1;
        for token in tokenize_decoded_fields(&line, &Delimiter::Awk) {
            let prefix = token.prefix_length;
            let word = token.text.to_bytes();
            let word = std::str::from_utf8(&word)
                .unwrap()
                .trim_end_matches(char::is_whitespace);
            let width = self
                .metrics
                .display_width_with_prefix(word.as_bytes(), prefix);
            let min_pos = word
                .find(|ch: char| !ch.is_whitespace())
                .map_or(-1, |pos| pos as i32);
            if col >= min_pos && col >= prefix && col < prefix + width {
                push_env(env, "FZF_CLICK_FOOTER_WORD", word);
                return;
            }
        }
    }
}

fn push_env(env: &mut Environment, key: &str, value: impl AsRef<OsStr>) {
    let mut entry = OsString::from(key);
    entry.push("=");
    entry.push(value);
    env.push(entry);
}

/// The child owns the write end. A cloned read endpoint can interrupt a drain
/// on shutdown even when a descendant has inherited the write end.
fn capture_pipe(command: &mut Command) -> io::Result<UnixStream> {
    let (out, writer) = UnixStream::pair()?;
    command.stdout(OwnedFd::from(writer));
    Ok(out)
}

pub(super) fn start_capture(mut command: Command) -> io::Result<(Child, UnixStream)> {
    let out = capture_pipe(&mut command)?;
    let child = command.spawn()?;
    Ok((child, out))
}

fn finish_capture(mut child: Child, out: UnixStream, first_line_only: bool) -> Vec<u8> {
    drain_capture(out, first_line_only, || {
        let _ = child.wait();
    })
}

fn drain_capture(out: UnixStream, first_line_only: bool, reap: impl FnOnce()) -> Vec<u8> {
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
                reap();
                let _ = out.shutdown(Shutdown::Read);
            });
        } else {
            reap();
        }
        while matches!(bytes.last(), Some(b'\r' | b'\n')) {
            bytes.pop();
        }
    } else {
        let _ = reader.read_to_end(&mut bytes);
        reap();
    }
    bytes
}

impl Shared {
    pub fn cancel_background(&self, exiting: bool) {
        let mut background = self.background.state.lock().unwrap();
        background.version += 1;
        background.queue.clear();
        self.background.slot_available.notify_all();
        for running in background.running.values_mut() {
            running.kill(exiting);
        }
    }

    pub fn dispatch_async(&self) {
        let mut state = self.background.state.lock().unwrap();
        for (action, mut queue) in std::mem::take(&mut state.queue) {
            while let Some(job) = queue.pop_front() {
                let active = state.per_action_active.entry(action.clone()).or_default();
                if *active >= MAX_BG_PROCESSES_PER_ACTION {
                    // Keep only the newest action when all its slots are busy.
                    let latest = queue.pop_back().unwrap_or(job);
                    state.queue.insert(action, VecDeque::from([latest]));
                    break;
                }
                *active += 1;
                let background = Arc::clone(&self.background);
                let inbox = self.channels.inbox.clone();
                let action = action.clone();
                let ticket = self.cmd_wait.register();
                std::thread::spawn(move || {
                    let output = background.capture(
                        job.version,
                        &job.command,
                        &job.env,
                        job.first_line_only,
                    );
                    let mut state = background.state.lock().unwrap();
                    let active = state.per_action_active.get_mut(&action).unwrap();
                    *active -= 1;
                    if *active == 0 {
                        state.per_action_active.remove(&action);
                    }
                    drop(state);
                    drop(ticket);
                    let _ = inbox.send(LoopEvent::Callback(VersionedCallback {
                        version: job.version,
                        callback: Box::new(move |event_loop| (job.done)(event_loop, output)),
                    }));
                });
            }
        }
    }
}

impl Background {
    fn capture(
        &self,
        version: u64,
        job: &PlaceholderJob,
        env: &Environment,
        first_line_only: bool,
    ) -> Vec<u8> {
        let mut state = self
            .slot_available
            .wait_while(self.state.lock().unwrap(), |state| {
                state.version == version && state.active >= MAX_BG_PROCESSES
            })
            .unwrap();
        if state.version != version {
            return Vec::new();
        }
        let Ok(expanded) = super::placeholder::replace_placeholder(job.params()) else {
            return Vec::new();
        };
        let started = (|| {
            let mut cmd = job.executor.exec_command(&expanded.command, true)?;
            command_env(&mut cmd, env);
            cmd.stderr(Stdio::null());
            let out = capture_pipe(&mut cmd)?;
            let cancel_out = out.try_clone()?;
            Ok::<_, io::Error>((cmd.spawn()?, out, cancel_out))
        })();
        let Ok((mut child, out, cancel_out)) = started else {
            remove_files(&expanded.temp_files);
            return Vec::new();
        };
        let pid = child.id();
        state.active += 1;
        state.running.insert(
            pid,
            RunningCmd {
                process_group: Some(pid),
                out: Some(cancel_out),
                temp_files: expanded.temp_files,
            },
        );
        drop(state);
        drain_capture(out, first_line_only, || {
            let exited = sif_util::observe_exit(pid);
            let mut state = self.state.lock().unwrap();
            if let Some(mut done) = state.running.remove(&pid) {
                if exited.is_err() {
                    done.kill(true);
                }
                // Reaping releases the PID. Cancellation must not signal it afterwards.
                let _ = child.wait();
                remove_files(&done.temp_files);
            }
            state.active -= 1;
            self.slot_available.notify_one();
        })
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
        self.update_adaptive_layout();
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
        let (_, list) = self.build_plus_list(&action.a, false);
        let command = self.placeholder_job(&self.shared.config, action.a.clone(), false, list);
        let env = self.environ_impl(&self.shared.config, None);
        let mut state = self.shared.background.state.lock().unwrap();
        let version = state.version;
        state
            .queue
            .entry(action.clone())
            .or_default()
            .push_back(BackgroundJob {
                version,
                command,
                env,
                first_line_only,
                done: callback,
            });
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
        use std::sync::atomic::Ordering;
        use std::sync::mpsc;

        let shared = self.shared;
        let config = &shared.config;
        let (valid, list) = self.build_plus_list(template, force_plus);
        if !valid && !capture {
            return Vec::new();
        }
        let query = self.input.text.iter().collect::<String>();
        let Ok(expanded) = self.replace_placeholder(config, template, force_plus, &query, &list)
        else {
            return Vec::new();
        };
        let mut cmd = config.executor.exec_command(&expanded.command, false);
        if let Ok(cmd) = &mut cmd {
            command_env(cmd, &self.environ_impl(config, None));
            if let Some(info) = info.filter(|info| !info.is_empty()) {
                cmd.env("FZF_INFO", OsStr::from_bytes(info));
            }
            if background {
                cmd.stdout(Stdio::null()).stderr(Stdio::null());
            } else {
                if let Ok(tty) = tty_in(&config.tty_default) {
                    cmd.stdin(tty);
                }
                if !is_tty(&io::stdout())
                    && let Ok(tty) = tty_out(&config.tty_default)
                {
                    cmd.stdout(tty);
                }
                if !is_tty(&io::stderr())
                    && let Ok(tty) = tty_out(&config.tty_default)
                {
                    cmd.stderr(tty);
                }
            }
        }
        let was_executing = shared.executing.swap(true, Ordering::AcqRel);

        self.unlock();
        let acquired_ui = self.ui.is_none();
        if acquired_ui {
            self.ui = Some(sif_util::trace_measure!(
                "wait_ui",
                shared.ui.lock().unwrap()
            ));
        }
        let output = if !background {
            self.relock();
            self.renderer.pause(true);
            self.unlock();
            if let Ok(mut cmd) = cmd {
                let _ = cmd.status();
            }
            self.relock();
            self.renderer.resume(true, false);
            self.full_redraw();
            self.flush();
            Vec::new()
        } else {
            std::thread::scope(|scope| {
                let (done, result) = mpsc::sync_channel(1);
                scope.spawn(move || {
                    let output = match cmd {
                        Ok(cmd) if capture => start_capture(cmd).map_or_else(
                            |_| Vec::new(),
                            |(child, out)| finish_capture(child, out, first_line_only),
                        ),
                        Ok(mut cmd) => {
                            let _ = cmd.status();
                            Vec::new()
                        }
                        Err(_) => Vec::new(),
                    };
                    let _ = done.send(output);
                });
                match result.recv_timeout(BLOCK_DURATION) {
                    Ok(output) => {
                        self.relock();
                        output
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        self.relock();
                        self.renderer.pause(false);
                        self.unlock();
                        let output = result.recv().unwrap_or_default();
                        self.relock();
                        self.renderer.resume(false, false);
                        self.print_prompt();
                        // An info command is already inside print_info; don't invoke it recursively.
                        if info.is_none()
                            && matches!(self.info.style, InfoStyle::Inline | InfoStyle::InlineRight)
                        {
                            self.print_info();
                        }
                        output
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        self.relock();
                        Vec::new()
                    }
                }
            })
        };
        if acquired_ui {
            drop(self.ui.take());
        }
        shared.executing.store(was_executing, Ordering::Release);
        remove_files(&expanded.temp_files);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Item, options::Options};

    #[test]
    fn environment_includes_live_input_and_clicked_words() {
        let terminal = super::super::test_terminal(Options {
            query: "word".into(),
            layout: LayoutType::Reverse,
            delimiter: Delimiter::Literal(b":".to_vec()),
            header: vec!["first:second".into()],
            footer: vec!["left\tright".into()],
            ..Options::default()
        });
        {
            let mut state = terminal.0.state.lock().unwrap();
            state.sections.header.push(Item::new(b"last:word", 0));
            state.sections.click_header = Some((2, 7));
            state.sections.click_footer = Some((1, 9));
            state.input.paused = true;
        }
        let environment = terminal.environ();
        for entry in [
            "FZF_QUERY=word",
            "FZF_DIRECTION=down",
            "FZF_INPUT_STATE=disabled",
            "FZF_CLICK_HEADER_WORD=word",
            "FZF_CLICK_HEADER_NTH=4..",
            "FZF_CLICK_FOOTER_WORD=right",
        ] {
            assert!(
                environment.iter().any(|value| value == entry),
                "missing {entry}"
            );
        }
    }

    #[test]
    fn captured_output_preserves_bytes_and_trims_only_first_line() {
        for (first_line_only, want) in [
            (true, &b"first\xff"[..]),
            (false, &b"first\xff\r\nsecond\n"[..]),
        ] {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", r"printf 'first\377\r\nsecond\n'"]);
            let (child, out) = start_capture(cmd).unwrap();
            assert_eq!(finish_capture(child, out, first_line_only), want);
        }
    }

    #[test]
    fn background_removes_files_and_reaps_child_before_releasing_slot() {
        let terminal = super::super::test_terminal(Options::default());
        let shared = &terminal.0;
        let job = shared.state.lock().unwrap().placeholder_job(
            &shared.config,
            "printf '%s\\n' {f}".into(),
            false,
            Default::default(),
        );
        let result = shared
            .background
            .capture(0, &job, &terminal.environ(), true);
        assert!(!result.is_empty());
        assert!(!std::path::Path::new(OsStr::from_bytes(&result)).exists());
        let state = shared.background.state.lock().unwrap();
        assert_eq!(state.active, 0);
        assert!(state.running.is_empty());
    }
}
