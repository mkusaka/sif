#[cfg(test)]
#[path = "tests/list.rs"]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use sif_tui::{Renderer, Window};
use sif_util::util::constrain;

use crate::constants::PROGRESS_MIN_DURATION;
use crate::options::{LayoutType, Options};
use crate::pattern::Pattern;
use crate::tokenizer::{join_tokens, strip_last_delimiter, tokenize, transform};
use crate::{Chunk, Item, ItemRef, MatchResult, Merger, Range, RankedItem};

use super::event_loop::Invocation;
use super::layout::WindowId;
use super::{Config, Req, Shared, State, Terminal};

/// Keeps just the owning chunk alive, not the complete result set. Convert
/// back to `ItemRef` for comparison, drawing, tokenization and output.
#[derive(Clone, Debug)]
pub(super) struct OwnedItemRef {
    chunk: Arc<Chunk>,
    rank: RankedItem,
}

impl OwnedItemRef {
    pub fn new(merger: &Merger, item: ItemRef<'_>) -> Self {
        let chunk = Arc::clone(&merger.chunks[item.rank.chunk as usize]);
        debug_assert!(std::ptr::eq(
            item.item,
            &chunk.items()[item.rank.item as usize]
        ));
        Self {
            chunk,
            rank: item.rank,
        }
    }

    pub fn single(item: Item) -> Self {
        Self {
            chunk: Arc::new(Chunk::new(vec![item])),
            rank: RankedItem::default(),
        }
    }

    pub fn as_ref(&self) -> ItemRef<'_> {
        ItemRef {
            item: &self.chunk.items()[self.rank.item as usize],
            rank: self.rank,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct SelectedItem {
    pub order: i64,
    pub item: OwnedItemRef,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FocusedItem {
    pub major: u64,
    pub item: Option<OwnedItemRef>,
}

#[derive(Default)]
pub(super) struct WaitState {
    pub blocked: bool,
    pub blocked_at: Option<Instant>,
    pub pending: Vec<Invocation>,
    pub searching: bool,
}

/// Keep the last displayed list available for full redraws while tracking or
/// `wait` hides a new result. Ranks in `match_map` resolve in `result_merger`.
#[derive(Clone)]
pub(super) struct ListState {
    pub merger: Arc<Merger>,
    pub result_merger: Arc<Merger>,
    pub display_pattern: Option<Arc<Pattern>>,
    pub match_map: HashMap<i32, RankedItem>,
    pub selected: HashMap<i32, SelectedItem>,
    pub raw: bool,
    pub cy: i32,
    pub offset: i32,
}

impl ListState {
    pub fn new(merger: Arc<Merger>, opts: &Options) -> Self {
        Self {
            result_merger: Arc::clone(&merger),
            merger,
            display_pattern: None,
            match_map: HashMap::new(),
            selected: HashMap::new(),
            raw: opts.raw,
            cy: 0,
            offset: 0,
        }
    }

    pub fn current_item(&self) -> Option<ItemRef<'_>> {
        self.merger.get(self.cy.try_into().ok()?)
    }

    pub fn current_index(&self) -> Option<i32> {
        self.current_item().map(|item| item.index())
    }

    pub fn current_owned_item(&self) -> Option<OwnedItemRef> {
        self.current_item()
            .map(|item| OwnedItemRef::new(&self.merger, item))
    }

    pub fn is_current_item_match(&self) -> bool {
        self.current_item()
            .is_some_and(|item| !self.raw || self.is_item_match(item))
    }

    pub fn is_item_match(&self, item: ItemRef<'_>) -> bool {
        self.match_map.contains_key(&item.index())
    }

    pub fn sort_selected(&self) -> Vec<&SelectedItem> {
        let mut items: Vec<_> = self.selected.values().collect();
        items.sort_unstable_by_key(|item| item.order);
        items
    }
}

#[derive(Default)]
pub(super) struct ListCache {
    pub prev_lines: Vec<ItemLine>,
    pub num_lines: HashMap<i32, NumLinesCacheValue>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ItemLine {
    pub valid: bool,
    pub first_line: i32,
    pub num_lines: i32,
    pub cy: i32,
    pub current: bool,
    pub selected: bool,
    pub label: String,
    pub query_len: usize,
    pub width: i32,
    pub has_bar: bool,
    pub result: Option<OwnedItemRef>,
    pub empty: bool,
    pub other: bool,
    pub hidden: bool,
}

#[derive(Clone, Copy)]
pub(super) struct NumLinesCacheValue {
    pub at_most: i32,
    pub num_lines: i32,
}

#[derive(Clone, Copy)]
pub(super) struct LineMeasure {
    pub wrap: bool,
    pub wrap_word: bool,
    pub wrap_cols: i32,
    pub multi_line: bool,
    pub gap: i32,
    pub wrap_sign_width: i32,
    pub tabstop: i32,
}

pub(super) fn get_scrollbar(per_line: i32, total: i32, height: i32, offset: i32) -> (i32, i32) {
    if total == 0 || total * per_line <= height {
        return (0, 0);
    }
    let length = (height * height / (total * per_line)).max(1);
    let start = if total == height {
        0
    } else {
        (height - length).min((height * per_line - length) * offset / (total * per_line - height))
    };
    (length, start)
}

impl ListCache {
    pub fn num_item_lines(
        &mut self,
        item: ItemRef<'_>,
        at_most: i32,
        measure: LineMeasure,
    ) -> (i32, bool) {
        todo!("numItemLines")
    }
}

impl State {
    pub fn bar_col(&self) -> i32 {
        i32::from(
            !self.decorations.scrollbar.is_empty()
                || self.borders.list.has_right()
                || self.borders.outer.has_right()
                || self.has_preview_window_on_right(),
        )
    }

    pub fn wrap_cols(&self) -> i32 {
        if !self.decorations.wrap {
            return 0;
        }
        (self.windows.get(WindowId::List).width()
            - self.decorations.pointer_len
            - self.decorations.marker_len
            - self.bar_col())
        .max(1)
    }

    pub fn line_measure(&self) -> LineMeasure {
        LineMeasure {
            wrap: self.decorations.wrap,
            wrap_word: self.decorations.wrap_word,
            wrap_cols: self.wrap_cols(),
            multi_line: self.decorations.multi_line,
            gap: self.decorations.gap,
            wrap_sign_width: self.decorations.wrap_sign_width,
            tabstop: self.metrics.tabstop,
        }
    }

    pub fn clear_num_lines_cache(&mut self) {
        self.list_cache.num_lines.clear();
    }

    pub(super) fn avg_num_lines(&mut self) -> i32 {
        todo!("avgNumLines")
    }

    pub fn get_scrollbar(&mut self) -> (i32, i32) {
        get_scrollbar(
            self.avg_num_lines(),
            self.list.merger.len() as i32,
            self.max_items(),
            self.list.offset,
        )
    }

    pub fn search_input(&self) -> (bool, &[char]) {
        match &self.input.override_query {
            Some(query) => (false, query),
            None => (self.input.paused, &self.input.text),
        }
    }

    pub fn change_header(&mut self, header: &str) -> bool {
        let lines = section_lines(header);
        let changed = self.sections.header0.len() != lines.len();
        self.sections.header0 = lines;
        self.sections.click_header = None;
        changed
    }

    pub fn change_footer(&mut self, footer: &str) -> bool {
        let lines = section_lines(footer);
        let changed = self.sections.footer.len() != lines.len();
        self.sections.footer = lines;
        self.sections.click_footer = None;
        changed
    }

    pub fn output(&mut self, config: &Config) -> bool {
        todo!("output")
    }

    pub fn filter_selected(&mut self) {
        let before = self.list.selected.len();
        self.list
            .selected
            .retain(|index, _| self.list.match_map.contains_key(index));
        self.selection.version += (before - self.list.selected.len()) as i64;
    }

    pub fn select_item(&mut self, item: OwnedItemRef) -> bool {
        if self.list.selected.len() >= self.selection.multi {
            return false;
        }
        if let std::collections::hash_map::Entry::Vacant(entry) =
            self.list.selected.entry(item.as_ref().index())
        {
            self.selection.version += 1;
            entry.insert(SelectedItem {
                order: self.selection.version,
                item,
            });
        }
        true
    }

    pub fn select_item_changed(&mut self, item: OwnedItemRef) -> bool {
        !self.list.selected.contains_key(&item.as_ref().index()) && self.select_item(item)
    }

    pub fn deselect_item(&mut self, index: i32) {
        self.list.selected.remove(&index);
        self.selection.version += 1;
    }

    pub fn deselect_item_changed(&mut self, index: i32) -> bool {
        if self.list.selected.contains_key(&index) {
            self.deselect_item(index);
            true
        } else {
            false
        }
    }

    pub fn toggle_item(&mut self, item: OwnedItemRef) -> bool {
        let index = item.as_ref().index();
        if !self.deselect_item_changed(index) {
            return self.select_item(item);
        }
        true
    }

    pub fn current_focus(&self) -> FocusedItem {
        FocusedItem {
            major: self.search.revision.major,
            item: self.list.current_owned_item(),
        }
    }

    pub fn update_focus(&mut self, config: &Config) -> bool {
        let current = self.current_focus();
        let last = std::mem::replace(&mut self.tracking.last_focus, current);
        let current = &self.tracking.last_focus;
        match (&current.item, &last.item) {
            (None, None) => false,
            (Some(a), Some(b)) if current.major == last.major => {
                a.as_ref().index() != b.as_ref().index()
            }
            (Some(a), Some(b)) => {
                self.tracking.id_nth.is_empty()
                    || track_key_for(a.as_ref(), &self.tracking.id_nth, config)
                        != track_key_for(b.as_ref(), &self.tracking.id_nth, config)
            }
            _ => true,
        }
    }

    pub fn unblock_track(&mut self) {
        if self.tracking.blocked {
            self.tracking.blocked = false;
            self.tracking.key.clear();
            self.tracking.key_cache.clear();
            if !self.input.inputless && !self.wait_feedback() {
                self.renderer.show_cursor();
            }
        }
    }

    pub fn unblock_wait(&mut self) {
        self.wait.blocked = false;
        if !self.input.inputless && !self.tracking.blocked {
            self.renderer.show_cursor();
        }
    }

    pub fn cancel_wait(&mut self) {
        self.unblock_wait();
        self.wait.pending.clear();
        for pane in self.previews.iter_mut() {
            pane.refresh_on_wait = false;
        }
    }

    pub fn list_held(&self) -> bool {
        self.tracking.blocked || self.wait.blocked && (!self.info.reading || self.info.reading_sync)
    }

    pub fn wait_feedback(&self) -> bool {
        self.wait.blocked
            && self
                .wait
                .blocked_at
                .is_some_and(|at| at.elapsed() > PROGRESS_MIN_DURATION)
    }

    pub fn constrain(&mut self) {
        todo!("constrain")
    }

    pub fn vmove(&mut self, offset: i32, allow_cycle: bool) -> bool {
        let offset = if self.layout.kind == LayoutType::Default {
            offset
        } else {
            -offset
        };
        let mut destination = self.list.cy + offset;
        if self.decorations.cycle && allow_cycle {
            let last = self.list.merger.len() as i32 - 1;
            if destination > last && self.list.cy == last {
                destination = 0;
            } else if destination < 0 && self.list.cy == 0 {
                destination = last;
            }
        }
        self.vset(destination)
    }

    pub fn vset(&mut self, offset: i32) -> bool {
        self.list.cy = constrain(offset, 0, self.list.merger.len() as i32 - 1);
        self.list.cy == offset
    }

    pub fn prompt_lines(&self) -> i32 {
        self.visible_input_lines_in_list()
    }

    pub fn max_items(&self) -> i32 {
        let height = self.windows.list.as_ref().map_or(0, Window::height);
        (height - self.visible_header_lines_in_list() - self.prompt_lines()).max(0)
    }
}

fn section_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.strip_suffix('\n')
            .unwrap_or(text)
            .split('\n')
            .map(str::to_owned)
            .collect()
    }
}

pub(super) fn track_key_for(item: ItemRef<'_>, nth: &[Range], config: &Config) -> Vec<u8> {
    let tokens = tokenize(&item.as_bytes(config.ansi), &config.delimiter);
    let joined = join_tokens(&transform(&tokens, nth));
    strip_last_delimiter(&joined, &config.delimiter).to_vec()
}

pub(super) fn block_wait(shared: &Shared, state: &mut State, pending: &[Invocation]) {
    todo!("blockWait")
}

impl Terminal {
    pub fn input(&self) -> (bool, Vec<char>) {
        let state = self.0.state.lock().unwrap();
        let (paused, input) = state.search_input();
        (paused, input.to_vec())
    }

    // PauseRendering/ResumeRendering: scoped rather than a cross-call mutex
    // guard. Immutable snapshots need only publish the new revision atomically.
    pub fn with_rendering_paused<T>(
        &self,
        before_with_nth: Option<crate::Revision>,
        work: impl FnOnce() -> T,
    ) -> T {
        let mut state = self.0.state.lock().unwrap();
        let result = work();
        if let Some(previous) = before_with_nth {
            state.search.before_with_nth = Some(previous);
        }
        result
    }

    pub fn update_count(&self, count: usize, final_: bool, failed_command: Option<String>) {
        let mut state = self.0.state.lock().unwrap();
        state.info.count = count;
        if self.0.config.has_load_actions && state.info.reading && final_ {
            state.search.trigger_load = true;
        }
        state.info.reading = !final_;
        state.info.failed = failed_command;
        let suppressed = state.suppress;
        drop(state);
        self.0.request(Req::Info);
        if suppressed && final_ && !self.defer_activation() {
            self.0.request(Req::Activate);
        }
    }

    pub fn update_header(&self, mut header: Vec<Item>) {
        let mut state = self.0.state.lock().unwrap();
        if header.len() < state.sections.header_lines {
            header.resize_with(state.sections.header_lines, Item::default);
        }
        state.sections.header = header;
        drop(state);
        self.0.request(Req::Header);
    }

    pub fn update_progress(&self, progress: f32) {
        let mut state = self.0.state.lock().unwrap();
        let progress = (progress * 100.0) as i32;
        let changed = std::mem::replace(&mut state.info.progress, progress) != progress;
        drop(state);
        if changed {
            self.0.request(Req::Info);
        }
    }

    /// The coordinator supplies the pattern that produced this result, not a
    /// reconstruction from the currently editable query or current nth fields.
    pub fn update_list(&self, result: MatchResult, display_pattern: Option<Arc<Pattern>>) {
        todo!("UpdateList")
    }
}
