use std::sync::Arc;

use sif_tui::Renderer;

use crate::actions::{Action, ActionType};
use crate::events::ReloadCommand;

use super::event_loop::EventLoop;
use super::exec::{Become as PendingBecome, CaptureCallback};
use super::list::track_key_for;
use super::placeholder::has_preview_flags;
use super::{Req, render::decode_runes};

impl EventLoop<'_> {
    /// Execute/silent/multi, reload and become; dispatch/cancel background work.
    pub fn do_exec_action(&mut self, action: &Action) -> bool {
        use ActionType::*;
        let shared = self.locked.shared;
        let config = &shared.config;
        match action.t {
            Async => {
                self.in_bg_callback = true;
                for callback in std::mem::take(&mut self.callbacks) {
                    if self.becoming {
                        break;
                    }
                    let version = shared.background.state.lock().unwrap().version;
                    if version == callback.version {
                        (callback.callback)(self);
                        self.apply_input();
                    }
                }
                self.in_bg_callback = false;
            }
            BgCancel => shared.cancel_background(false),
            Execute | ExecuteSilent | ExecuteMulti => {
                self.flush_preview();
                self.locked.execute_command(
                    &action.a,
                    action.t == ExecuteMulti,
                    action.t == ExecuteSilent,
                    false,
                    false,
                    None,
                );
            }
            Become | Reload | ReloadSync => {
                let is_become = action.t == Become;
                if !is_become {
                    self.locked.info.failed = None;
                }
                let (valid, list) = self.locked.build_plus_list(&action.a, false);
                if !valid {
                    let flags = has_preview_flags(&action.a);
                    if is_become || flags.slot && !flags.force_update {
                        return true;
                    }
                }
                let query = self.locked.input.text.iter().collect::<String>();
                let Ok(expanded) = self
                    .locked
                    .replace_placeholder(config, &action.a, false, &query, &list)
                else {
                    self.req(&[Req::Fatal]);
                    return true;
                };
                if is_become {
                    let Ok(tty_in) = config.tty_in.try_clone() else {
                        crate::functions::remove_files(&expanded.temp_files);
                        self.req(&[Req::Fatal]);
                        return true;
                    };
                    let env = self.locked.environ_impl(config, None);
                    *shared.become_slot.lock().unwrap() = Some(PendingBecome {
                        executor: Arc::clone(&config.executor),
                        tty_in,
                        command: expanded,
                        env,
                        proxy_script: config.proxy_script.clone(),
                    });
                    self.becoming = true;
                } else {
                    let sync = action.t == ReloadSync;
                    // The reader's reload interface still takes UTF-8 strings.
                    // Preserve the owned byte command for every other execution path.
                    let command = decode_runes(expanded.command.as_encoded_bytes())
                        .into_iter()
                        .collect();
                    if let Some(mut previous) = self.new_command.replace(ReloadCommand {
                        command,
                        temp_files: expanded.temp_files,
                        environ: None,
                        sync,
                    }) {
                        previous.cleanup();
                    }
                    self.locked.info.reading = true;
                    self.locked.info.reading_sync = sync;
                    if !self.locked.tracking.id_nth.is_empty() {
                        self.locked.tracking.sync = sync;
                        if !self.locked.tracking.track.disabled()
                            && let Some(item) = self.locked.list.current_item()
                        {
                            self.locked.tracking.key =
                                track_key_for(item, &self.locked.tracking.id_nth, config);
                            self.locked.tracking.key_cache.clear();
                            self.locked.tracking.blocked = true;
                            if !self.locked.input.inputless {
                                self.locked.renderer.hide_cursor();
                            }
                            self.req(&[Req::Prompt, Req::Info]);
                        }
                    }
                }
            }
            _ => unreachable!("non-execution action"),
        }
        true
    }

    /// Change actions use their literal argument. Transforms capture before
    /// applying it, synchronously or as an owned, versioned background callback.
    pub fn capture(&mut self, action: &Action, first_line_only: bool, callback: CaptureCallback) {
        if (ActionType::BgTransform as usize..=ActionType::BgTransformSearch as usize)
            .contains(&(action.t as usize))
        {
            // The output can contain actions such as put, which belong to the key that started the
            // command, not to whatever the loop is handling when the output arrives.
            let origin = self.event;
            let callback: CaptureCallback = Box::new(move |event_loop, output| {
                let current = std::mem::replace(&mut event_loop.event, origin);
                callback(event_loop, output);
                event_loop.event = current;
            });
            self.locked.capture_async(action, first_line_only, callback);
        } else if (ActionType::Transform as usize..=ActionType::TransformSearch as usize)
            .contains(&(action.t as usize))
        {
            self.flush_preview();
            let output = if first_line_only {
                self.locked.capture_line(&action.a)
            } else {
                self.locked.capture_lines(&action.a)
            };
            callback(self, output);
        } else {
            callback(self, action.a.as_bytes().to_vec());
        }
    }
}
