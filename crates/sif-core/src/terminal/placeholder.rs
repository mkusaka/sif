#[cfg(test)]
#[path = "tests/placeholder.rs"]
mod tests;

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use sif_util::util_unix::Executor;

use crate::actions::Action;
use crate::functions::{remove_files, write_temporary_file};
use crate::options::split_nth;
use crate::tokenizer::{
    get_last_delimiter, join_tokens, parse_range, tokenize, tokenize_decoded_fields, transform,
};
use crate::{Delimiter, ItemRef, Merger};

use super::list::OwnedItemRef;
use super::{Config, State, Terminal};

// Accept n, f and r in any order without matching shell variables like ${nr}.
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\?(?:\{[+*sfr]*[0-9,.\-]*\}|\{q(?::s?[0-9,.\-]+)?\}|\{fzf:(?:query|action|prompt)\}|\{[+*]?(?:f?nf?|rnf|rfn|nrf|nfr|frn|fnr)\})").unwrap()
});

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PlaceholderFlags {
    pub plus: bool,
    pub asterisk: bool,
    pub preserve_space: bool,
    pub number: bool,
    pub force_update: bool,
    pub file: bool,
    pub raw: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PreviewFlags {
    pub slot: bool,
    pub plus: bool,
    pub asterisk: bool,
    pub force_update: bool,
}

pub(super) fn parse_placeholder(matched: &str) -> (bool, String, PlaceholderFlags) {
    let mut flags = PlaceholderFlags::default();
    if let Some(literal) = matched.strip_prefix('\\') {
        return (true, literal.to_owned(), flags);
    }
    if matched.starts_with("{fzf:") {
        flags.force_update = true;
        return (false, matched.to_owned(), flags);
    }
    let mut trimmed = String::from("{");
    for ch in matched[1..].chars() {
        match ch {
            '*' => flags.asterisk = true,
            '+' => flags.plus = true,
            's' => flags.preserve_space = true,
            'n' => flags.number = true,
            'f' => flags.file = true,
            'r' => flags.raw = true,
            'q' => {
                flags.force_update = true;
                trimmed.push(ch);
            }
            ch => trimmed.push(ch),
        }
    }
    (false, trimmed, flags)
}

pub(super) fn has_preview_flags(template: &str) -> PreviewFlags {
    let mut result = PreviewFlags::default();
    for found in PLACEHOLDER.find_iter(template) {
        let (escaped, _, flags) = parse_placeholder(found.as_str());
        if !escaped {
            result.slot = true;
            result.plus |= flags.plus;
            result.asterisk |= flags.asterisk;
            result.force_update |= flags.force_update;
        }
    }
    result
}

/// Drive the template scanner and payload parser without running commands or opening files.
#[cfg(feature = "fuzzing")]
pub fn exercise_placeholder_parser(template: &str) {
    let preview = has_preview_flags(template);
    let mut flags = PreviewFlags::default();
    for found in PLACEHOLDER.find_iter(template) {
        let (escaped, field, slot) = parse_placeholder(found.as_str());
        assert!(field.starts_with('{') && field.ends_with('}'));
        if escaped {
            assert_eq!(found.as_str().strip_prefix('\\'), Some(field.as_str()));
            assert_eq!(slot, PlaceholderFlags::default());
        } else {
            flags.slot = true;
            flags.plus |= slot.plus;
            flags.asterisk |= slot.asterisk;
            flags.force_update |= slot.force_update;
            if field.starts_with("{q:") {
                let _ = split_nth(&field[3..field.len() - 1]);
            } else if !slot.force_update && field.len() > 2 {
                let _ = split_nth(&field[1..field.len() - 1]);
            }
        }
    }
    assert_eq!(flags, preview);
}

#[derive(Clone)]
pub(super) enum PlaceholderItem {
    Empty,
    Item(OwnedItemRef),
}

impl PlaceholderItem {
    pub fn as_ref(&self) -> Option<ItemRef<'_>> {
        match self {
            Self::Empty => None,
            Self::Item(item) => Some(item.as_ref()),
        }
    }
}

/// Snapshot of { }, {+}, and {*} input. A missing `current` means no command
/// should start; `Empty` explicitly allows query-only commands without a match.
#[derive(Default)]
pub(super) struct PlusList {
    pub current: Option<PlaceholderItem>,
    pub selected: Vec<PlaceholderItem>,
    pub matched: Option<Arc<Merger>>,
}

pub(super) struct ReplacePlaceholderParams<'a> {
    pub template: &'a str,
    pub strip_ansi: bool,
    pub delimiter: &'a Delimiter,
    pub print_sep: &'a str,
    pub force_plus: bool,
    pub query: &'a str,
    pub all_items: &'a PlusList,
    pub last_action: &'a Action,
    pub prompt: &'a str,
    pub executor: &'a Executor,
}

/// Sendable owned snapshot for queued background and preview work. Construct
/// files only when the job starts, not while it is queued.
pub(super) struct PlaceholderJob {
    pub template: String,
    pub strip_ansi: bool,
    pub delimiter: Delimiter,
    pub print_sep: String,
    pub force_plus: bool,
    pub query: String,
    pub all_items: PlusList,
    pub last_action: Action,
    pub prompt: String,
    pub executor: Arc<Executor>,
}

impl PlaceholderJob {
    pub fn params(&self) -> ReplacePlaceholderParams<'_> {
        ReplacePlaceholderParams {
            template: &self.template,
            strip_ansi: self.strip_ansi,
            delimiter: &self.delimiter,
            print_sep: &self.print_sep,
            force_plus: self.force_plus,
            query: &self.query,
            all_items: &self.all_items,
            last_action: &self.last_action,
            prompt: &self.prompt,
            executor: &self.executor,
        }
    }
}

#[derive(Debug)]
pub struct ExpandedCommand {
    pub command: OsString,
    pub temp_files: Vec<PathBuf>,
}

impl Terminal {
    pub fn replace_placeholder_in_initial_command(
        &self,
        template: &str,
    ) -> io::Result<ExpandedCommand> {
        let state = self.0.state.lock().unwrap();
        let query = state.input.text.iter().collect::<String>();
        state.replace_placeholder(
            &self.0.config,
            template,
            false,
            &query,
            &PlusList::default(),
        )
    }
}

impl State {
    pub fn replace_placeholder(
        &self,
        config: &Config,
        template: &str,
        force_plus: bool,
        input: &str,
        list: &PlusList,
    ) -> io::Result<ExpandedCommand> {
        replace_placeholder(self.placeholder_params(config, template, force_plus, input, list))
    }

    pub fn placeholder_params<'a>(
        &'a self,
        config: &'a Config,
        template: &'a str,
        force_plus: bool,
        input: &'a str,
        list: &'a PlusList,
    ) -> ReplacePlaceholderParams<'a> {
        ReplacePlaceholderParams {
            template,
            strip_ansi: config.ansi,
            delimiter: &config.delimiter,
            print_sep: &config.print_sep,
            force_plus,
            query: input,
            all_items: list,
            last_action: &self.binding.last_action,
            prompt: &self.input.prompt_string,
            executor: &config.executor,
        }
    }

    pub fn placeholder_job(
        &self,
        config: &Config,
        template: String,
        force_plus: bool,
        all_items: PlusList,
    ) -> PlaceholderJob {
        PlaceholderJob {
            template,
            strip_ansi: config.ansi,
            delimiter: config.delimiter.clone(),
            print_sep: config.print_sep.clone(),
            force_plus,
            query: self.input.text.iter().collect(),
            all_items,
            last_action: self.binding.last_action.clone(),
            prompt: self.input.prompt_string.clone(),
            executor: Arc::clone(&config.executor),
        }
    }

    pub fn build_plus_list(&self, template: &str, force_plus: bool) -> (bool, PlusList) {
        let current = self.list.current_owned_item().map(PlaceholderItem::Item);
        let flags = has_preview_flags(template);
        if flags.slot
            && !flags.force_update
            && !flags.asterisk
            && (!(force_plus || flags.plus) || self.list.selected.is_empty())
        {
            return match current {
                Some(current) => (
                    true,
                    PlusList {
                        selected: vec![current.clone()],
                        current: Some(current),
                        matched: None,
                    },
                ),
                None => (false, PlusList::default()),
            };
        }
        // Query-only, all-match, or selection commands can run without a current item.
        let current = current.unwrap_or(PlaceholderItem::Empty);
        let selected = if self.list.selected.is_empty() {
            vec![current.clone()]
        } else {
            self.list
                .sort_selected()
                .into_iter()
                .map(|sel| PlaceholderItem::Item(sel.item.clone()))
                .collect()
        };
        (
            true,
            PlusList {
                current: Some(current),
                selected,
                matched: flags.asterisk.then(|| Arc::clone(&self.list.merger)),
            },
        )
    }
}

pub(super) fn replace_placeholder(
    params: ReplacePlaceholderParams<'_>,
) -> io::Result<ExpandedCommand> {
    let mut command = OsString::new();
    let mut temp_files = Vec::new();
    let mut cursor = 0;
    for found in PLACEHOLDER.find_iter(params.template) {
        command.push(&params.template[cursor..found.start()]);
        cursor = found.end();
        let (escaped, slot, flags) = parse_placeholder(found.as_str());
        if escaped {
            command.push(slot);
            continue;
        }
        match slot.as_str() {
            "{q}" | "{fzf:query}" => command.push(params.executor.quote_entry(params.query)),
            "{fzf:action}" => command.push(params.last_action.name().as_ref()),
            "{fzf:prompt}" => command.push(params.executor.quote_entry(params.prompt)),
            _ if slot.starts_with("{q:") => {
                if let Ok(ranges) = split_nth(&slot[3..slot.len() - 1]) {
                    let joined = join_tokens(&transform(
                        &tokenize(params.query.as_bytes(), &Delimiter::Awk),
                        &ranges,
                    ));
                    let joined = if flags.preserve_space {
                        &joined
                    } else {
                        trim_space(&joined)
                    };
                    command.push(params.executor.quote_entry_bytes(joined));
                } else {
                    command.push(slot);
                }
            }
            _ => {
                let ranges = if slot == "{}" {
                    None
                } else {
                    let Some(ranges) = slot[1..slot.len() - 1]
                        .split(',')
                        .map(parse_range)
                        .collect::<Option<Vec<_>>>()
                    else {
                        command.push(slot);
                        continue;
                    };
                    Some(ranges)
                };
                let replace = |item: Option<ItemRef<'_>>| {
                    if ranges.is_none() && flags.number {
                        return item.filter(|item| item.index() != i32::MIN).map_or_else(
                            || OsString::from("''"),
                            |item| item.index().to_string().into(),
                        );
                    }
                    let mut text = item.as_ref().map_or(Cow::Borrowed(&[][..]), |item| {
                        item.as_bytes(params.strip_ansi)
                    });
                    if let Some(ranges) = &ranges {
                        let mut joined = join_tokens(&transform(
                            &tokenize_decoded_fields(&text, params.delimiter),
                            ranges,
                        ));
                        joined.truncate(
                            joined.len() - get_last_delimiter(&joined, params.delimiter).len(),
                        );
                        text = Cow::Owned(joined);
                    }
                    let text = if ranges.is_some() && !flags.preserve_space {
                        trim_space(&text)
                    } else {
                        &text
                    };
                    if flags.file || flags.raw {
                        OsStr::from_bytes(text).to_owned()
                    } else {
                        params.executor.quote_entry_bytes(text)
                    }
                };
                let mut records = Vec::new();
                let mut first = true;
                let mut append = |item| {
                    let text = replace(item);
                    if flags.file {
                        records.push(text.into_encoded_bytes());
                    } else {
                        if !first {
                            command.push(" ");
                        }
                        command.push(text);
                        first = false;
                    }
                };
                if flags.asterisk {
                    if let Some(merger) = &params.all_items.matched {
                        merger.iter().for_each(|item| append(Some(item)));
                    }
                } else if flags.plus || params.force_plus {
                    params
                        .all_items
                        .selected
                        .iter()
                        .for_each(|item| append(item.as_ref()));
                } else if let Some(current) = &params.all_items.current {
                    append(current.as_ref());
                }
                if flags.file {
                    let path = match write_temporary_file(&records, params.print_sep) {
                        Ok(path) => path,
                        Err(err) => {
                            remove_files(&temp_files);
                            return Err(err);
                        }
                    };
                    if flags.raw {
                        command.push(&path);
                    } else {
                        command.push(
                            params
                                .executor
                                .quote_entry_bytes(path.as_os_str().as_bytes()),
                        );
                    }
                    temp_files.push(path);
                }
            }
        }
    }
    command.push(&params.template[cursor..]);
    Ok(ExpandedCommand {
        command,
        temp_files,
    })
}

fn trim_space(bytes: &[u8]) -> &[u8] {
    let mut offset = 0;
    let mut start = None;
    let mut end = 0;
    for chunk in bytes.utf8_chunks() {
        let valid = chunk.valid();
        let leading = valid.trim_start_matches(char::is_whitespace);
        if !leading.is_empty() {
            start.get_or_insert(offset + valid.len() - leading.len());
            end = offset + valid.trim_end_matches(char::is_whitespace).len();
        }
        offset += valid.len();
        if !chunk.invalid().is_empty() {
            start.get_or_insert(offset);
            offset += chunk.invalid().len();
            end = offset;
        }
    }
    &bytes[start.unwrap_or(0)..end]
}
