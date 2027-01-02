use regex::Regex;

use crate::actions::{Action, ActionType};
use crate::kernels::{word_begin, word_end};

use super::event_loop::EventLoop;
use super::render::decode_runes;
use super::{InputState, Req, trim_query};

impl InputState {
    pub fn del_char(&mut self) -> bool {
        if self.cx < self.text.len() {
            self.text.remove(self.cx);
            true
        } else {
            false
        }
    }

    pub fn rubout(&mut self, pattern: &str) {
        let before = self.text[..self.cx].iter().collect::<String>();
        let start = word_begin(self.cx, find_last_match(pattern, &before));
        self.yanked.clear();
        self.yanked.extend(self.text.drain(start..self.cx));
        self.cx = start;
    }
}

pub(super) fn find_last_match(pattern: &str, text: &str) -> Option<usize> {
    let rx = Regex::new(pattern).ok()?;
    rx.find_iter(text)
        .last()
        .map(|m| text[..m.start()].chars().count())
}

pub(super) fn find_first_match(pattern: &str, text: &str) -> Option<usize> {
    let rx = Regex::new(pattern).ok()?;
    rx.find(text).map(|m| text[..m.start()].chars().count())
}

pub(super) fn copy_slice<T: Copy>(slice: &[T]) -> Vec<T> {
    slice.to_vec()
}

impl EventLoop<'_> {
    /// Query/cursor edits, kill/yank, history and bracketed paste.
    pub fn do_input_action(&mut self, action: &Action) -> bool {
        use ActionType::*;
        match action.t {
            BracketedPasteBegin => {
                self.paste_start = Some(self.snapshot_query(&self.locked.input.text))
            }
            BracketedPasteEnd => {
                if let Some(start) = self.paste_start.take() {
                    self.previous_query = start;
                }
            }
            ReplaceQuery => {
                if let Some(item) = self.locked.list.current_item() {
                    let text = item.item.text.to_runes().into_owned();
                    self.locked.input.cx = text.len();
                    self.locked.input.text = text;
                }
            }
            _ => {
                let input = &mut self.locked.input;
                let cx = input.cx;
                let len = input.text.len();
                match action.t {
                    BeginningOfLine => {
                        input.cx = 0;
                        input.xoffset = 0;
                    }
                    EndOfLine => input.cx = len,
                    BackwardChar => input.cx = cx.saturating_sub(1),
                    ForwardChar => input.cx = (cx + 1).min(len),
                    ClearQuery => {
                        input.text.clear();
                        input.cx = 0;
                    }
                    DeleteChar | DeleteCharEof => {
                        if !input.del_char() && cx == 0 && action.t == DeleteCharEof {
                            self.req(&[Req::Quit]);
                        }
                    }
                    BackwardDeleteChar | BackwardDeleteCharEof => {
                        if action.t == BackwardDeleteCharEof && len == 0 {
                            self.req(&[Req::Quit]);
                        } else {
                            if action.t == BackwardDeleteChar {
                                self.beof = len == 0;
                            }
                            if cx > 0 {
                                input.text.remove(cx - 1);
                                input.cx -= 1;
                            }
                        }
                    }
                    BackwardWord | BackwardSubWord => {
                        let pattern = if action.t == BackwardWord {
                            input.word_rubout
                        } else {
                            input.sub_word_rubout
                        };
                        let before = input.text[..cx].iter().collect::<String>();
                        input.cx = word_begin(cx, find_last_match(pattern, &before));
                    }
                    ForwardWord | ForwardSubWord | KillWord | KillSubWord => {
                        let pattern = if matches!(action.t, ForwardWord | KillWord) {
                            input.word_next
                        } else {
                            input.sub_word_next
                        };
                        let after = input.text[cx..].iter().collect::<String>();
                        let end = word_end(cx, len, find_first_match(pattern, &after));
                        if matches!(action.t, ForwardWord | ForwardSubWord) {
                            input.cx = end;
                        } else if end > cx {
                            input.yanked.clear();
                            input.yanked.extend(input.text.drain(cx..end));
                        }
                    }
                    KillLine => {
                        if cx < len {
                            input.yanked = input.text.split_off(cx);
                        }
                    }
                    UnixLineDiscard | UnixWordRubout | BackwardKillWord | BackwardKillSubWord => {
                        self.beof = len == 0;
                        if cx > 0 {
                            if action.t == UnixLineDiscard {
                                input.yanked.clear();
                                input.yanked.extend(input.text.drain(..cx));
                                input.cx = 0;
                            } else {
                                input.rubout(match action.t {
                                    UnixWordRubout => r"[\t\n\x0C\r ][^\t\n\x0C\r ]",
                                    BackwardKillWord => input.word_rubout,
                                    _ => input.sub_word_rubout,
                                });
                            }
                        }
                    }
                    Yank => {
                        input.text.splice(cx..cx, input.yanked.iter().copied());
                        input.cx += input.yanked.len();
                    }
                    Char => {
                        input.text.insert(cx, self.event.char);
                        input.cx += 1;
                    }
                    Put => {
                        let chars = action.a.chars();
                        input.cx += chars.clone().count();
                        input.text.splice(cx..cx, chars);
                    }
                    PrevHistory | NextHistory => {
                        if let Some(history) = &mut input.history {
                            history
                                .override_line(input.text.iter().collect::<String>().into_bytes());
                            let entry = if action.t == PrevHistory {
                                history.previous()
                            } else {
                                history.next()
                            };
                            input.text =
                                trim_query(&decode_runes(entry).into_iter().collect::<String>());
                            input.cx = input.text.len();
                        }
                    }
                    _ => unreachable!("non-input action"),
                }
            }
        }
        true
    }
}
