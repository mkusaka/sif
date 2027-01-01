#[cfg(test)]
#[path = "tests/placeholder.rs"]
mod tests;

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use sif_util::util_unix::Executor;

use crate::actions::Action;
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
        todo!("buildPlusList")
    }
}

pub(super) fn replace_placeholder(
    params: ReplacePlaceholderParams<'_>,
) -> io::Result<ExpandedCommand> {
    todo!("replacePlaceholder")
}
