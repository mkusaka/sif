#[cfg(test)]
#[path = "tests/status.rs"]
mod tests;

use std::fmt::Write as _;
use std::sync::{MutexGuard, TryLockError};
use std::time::Duration;

use crate::pattern::Pattern;
use crate::server::GetParams;
use crate::{Item, ItemRef, Range};
use sif_util::slab::Slab;

use super::render::{decode_runes, match_for_display};
use super::{State, Terminal};

#[derive(Debug, Default, Eq, PartialEq)]
pub struct StatusItem {
    pub index: i32,
    pub text: String,
    pub positions: Vec<usize>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Status {
    pub reading: bool,
    pub progress: i32,
    pub query: String,
    pub position: i32,
    pub sort: bool,
    pub total_count: usize,
    pub match_count: usize,
    pub current: Option<StatusItem>,
    pub matches: Vec<StatusItem>,
    pub selected: Vec<StatusItem>,
}

pub(super) fn dump_item(
    item: Option<ItemRef<'_>>,
    ansi: bool,
    pattern: Option<&Pattern>,
    nth: &[Range],
    slab: &mut Slab,
    scratch: &mut Item,
) -> StatusItem {
    let Some(item) = item else {
        return StatusItem::default();
    };
    let mut positions = match_for_display(item, pattern, nth, slab, scratch)
        .positions
        .unwrap_or_default();
    positions.sort_unstable();
    StatusItem {
        index: item.index(),
        text: decode_runes(&item.as_bytes(ansi)).into_iter().collect(),
        positions,
    }
}

impl Terminal {
    pub(super) fn try_lock(&self, mut timeout: Duration) -> Option<MutexGuard<'_, State>> {
        let interval = Duration::from_millis(10);
        loop {
            match self.0.state.try_lock() {
                Ok(state) => return Some(state),
                Err(TryLockError::Poisoned(err)) => panic!("{err}"),
                Err(TryLockError::WouldBlock) => (),
            }
            timeout = timeout.saturating_sub(interval);
            if timeout.is_zero() {
                return None;
            }
            std::thread::sleep(interval);
        }
    }

    pub fn dump_status(&self, params: GetParams) -> String {
        let Some(mut state) = self.try_lock(Duration::from_secs(2)) else {
            return String::new();
        };
        let (offset, limit) = (params.offset.max(0) as usize, params.limit.max(0) as usize);
        let State {
            list,
            search,
            info,
            input,
            ..
        } = &mut *state;
        let mut dump = |item| {
            dump_item(
                item,
                self.0.config.ansi,
                list.display_pattern.as_deref(),
                &search.nth_current,
                &mut search.slab,
                &mut search.match_scratch,
            )
        };
        let selected = list
            .sort_selected()
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|sel| dump(Some(sel.item.as_ref())))
            .collect();
        let matches = (offset..list.result_merger.len())
            .take(limit)
            .map(|idx| dump(list.result_merger.get(idx)))
            .collect();
        let current = list.current_item().map(|item| dump(Some(item)));
        let status = Status {
            reading: info.reading,
            progress: info.progress,
            query: input.text.iter().collect(),
            position: list.cy,
            sort: search.sort,
            total_count: info.count,
            match_count: list.result_merger.len(),
            current,
            matches,
            selected,
        };
        drop(state);
        status_json(&status)
    }
}

fn write_json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\x1f' | '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                write!(out, "\\u{:04x}", ch as u32).unwrap();
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
}

fn write_item(out: &mut String, item: &StatusItem) {
    write!(out, "{{\"index\":{},\"text\":", item.index).unwrap();
    write_json_string(out, &item.text);
    if let Some((first, rest)) = item.positions.split_first() {
        write!(out, ",\"positions\":[{first}").unwrap();
        for pos in rest {
            write!(out, ",{pos}").unwrap();
        }
        out.push(']');
    }
    out.push('}');
}

fn status_json(status: &Status) -> String {
    let mut out = format!(
        "{{\"reading\":{},\"progress\":{},\"query\":",
        status.reading, status.progress
    );
    write_json_string(&mut out, &status.query);
    write!(
        out,
        ",\"position\":{},\"sort\":{},\"totalCount\":{},\"matchCount\":{},\"current\":",
        status.position, status.sort, status.total_count, status.match_count
    )
    .unwrap();
    if let Some(item) = &status.current {
        write_item(&mut out, item);
    } else {
        out.push_str("null");
    }
    for (key, items) in [("matches", &status.matches), ("selected", &status.selected)] {
        write!(out, ",\"{key}\":[").unwrap();
        for (idx, item) in items.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            write_item(&mut out, item);
        }
        out.push(']');
    }
    out.push('}');
    out
}
