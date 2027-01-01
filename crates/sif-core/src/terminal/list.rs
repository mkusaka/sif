#[cfg(test)]
#[path = "tests/list.rs"]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use sif_tui::{EventType, Renderer, Window};
use sif_util::util::{constrain, runes_width_with};
use sif_util::width::AmbiguousWidth;

use crate::constants::PROGRESS_MIN_DURATION;
use crate::kernels::list_scrollbar;
use crate::options::{LayoutType, Options, TRACK_DISABLED};
use crate::pattern::Pattern;
use crate::tokenizer::{join_tokens, strip_last_delimiter, tokenize, transform};
use crate::{Chunk, Item, ItemRef, MatchResult, Merger, Range, RankedItem};

use super::event_loop::{Invocation, LoopEvent};
use super::layout::WindowId;
use super::render::ListDrawBuffers;
use super::{Config, Req, ReqEvent, Shared, State, Terminal};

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
    pub(super) feedback: Option<Arc<AtomicBool>>,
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
    tac: bool,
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
            tac: opts.tac,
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
    pub snapshot_version: i64,
    pub num_lines: HashMap<i32, NumLinesCacheValue>,
    pub draw: ListDrawBuffers,
    measure_runes: Vec<char>,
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
    pub ambiguous: AmbiguousWidth,
}

impl LineMeasure {
    /// Visit physical rows as ranges of the original scalars. A record's LF
    /// belongs to the preceding row, distinguishing a hard break from a wrap.
    pub fn visit_lines(
        self,
        text: &[char],
        limit: usize,
        mut visit: impl FnMut(std::ops::Range<usize>),
    ) -> (usize, bool) {
        if !self.multi_line && !self.wrap {
            visit(0..text.len());
            return (1, false);
        }
        let mut count = 0;
        let mut start = 0;
        loop {
            let end = if self.multi_line {
                text[start..]
                    .iter()
                    .position(|&c| c == '\n')
                    .map_or(text.len(), |i| start + i + 1)
            } else {
                text.len()
            };
            if self.wrap {
                let content_end = end - usize::from(end > start && text[end - 1] == '\n');
                let mut cols = self.wrap_cols;
                loop {
                    if count >= limit {
                        return (count, true);
                    }
                    let (_, overflow) = runes_width_with(
                        &text[start..content_end],
                        0,
                        self.tabstop,
                        cols,
                        self.ambiguous,
                    );
                    let Some(overflow) = overflow else {
                        visit(start..end);
                        count += 1;
                        break;
                    };
                    let mut next = start + overflow.max(1);
                    if self.wrap_word
                        && let Some(i) = text[start..next]
                            .iter()
                            .rposition(|&c| matches!(c, ' ' | '\t'))
                    {
                        next = start + i + 1;
                    }
                    visit(start..next);
                    count += 1;
                    start = next;
                    cols = self.wrap_cols - self.wrap_sign_width;
                }
            } else if count < limit || limit == 0 && end > start && text[end - 1] == '\n' {
                visit(start..end);
                count += 1;
            } else {
                return (count, true);
            }
            if self.multi_line && end > start && text[end - 1] == '\n' {
                if count >= limit {
                    return (count, true);
                }
                start = end;
            } else {
                return (count, false);
            }
        }
    }
}

pub(super) fn item_runes<'a>(item: ItemRef<'a>, scratch: &'a mut Vec<char>) -> &'a [char] {
    let text = &item.item.text;
    if let Some(runes) = text.runes() {
        runes
    } else {
        scratch.clear();
        scratch.extend(text.bytes().unwrap().iter().copied().map(char::from));
        scratch
    }
}

pub(super) fn get_scrollbar(per_line: i32, total: i32, height: i32, offset: i32) -> (i32, i32) {
    // None of these is negative; a screen and an item in it have at most 65536 lines.
    let size = |n: i32| n.clamp(0, 0x10000) as u32;
    let (length, start) = list_scrollbar(
        size(per_line),
        total.max(0) as u32,
        size(height),
        offset.max(0) as u32,
    );
    (length as i32, start as i32)
}

impl ListCache {
    pub fn num_item_lines(
        &mut self,
        item: ItemRef<'_>,
        at_most: i32,
        measure: LineMeasure,
    ) -> (i32, bool) {
        if !measure.wrap && !measure.multi_line {
            let num_lines = 1 + measure.gap;
            return (num_lines, num_lines > at_most);
        }
        if let Some(cached) = self.num_lines.get(&item.index())
            && cached.at_most <= at_most
        {
            return (cached.num_lines, false);
        }
        let limit = at_most.max(0) as usize;
        let (lines, overflow) = if measure.wrap {
            let (lines, overflow) =
                measure.visit_lines(item_runes(item, &mut self.measure_runes), limit, |_| {});
            (lines as i32, overflow)
        } else {
            let (lines, overflow) = item.text.num_lines(limit);
            (if overflow { at_most } else { lines as i32 }, overflow)
        };
        let num_lines = lines + measure.gap;
        if !overflow {
            self.num_lines
                .insert(item.index(), NumLinesCacheValue { at_most, num_lines });
        }
        (num_lines, overflow || num_lines > at_most)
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
            ambiguous: self.metrics.ambiguous,
        }
    }

    pub fn clear_num_lines_cache(&mut self) {
        self.list_cache.num_lines.clear();
    }

    pub(super) fn avg_num_lines(&mut self) -> i32 {
        if !self.decorations.wrap && !self.decorations.multi_line {
            return 1;
        }
        let max_items = self.max_items();
        let total = self.list.merger.len() as i32;
        let offset = self.list.offset.min(total - max_items - 1).max(0);
        let measure = self.line_measure();
        let count = max_items.min(total - offset);
        if count == 0 {
            return 1;
        }
        let lines: i32 = (offset..offset + count)
            .map(|index| {
                let item = self.list.merger.get(index as usize).unwrap();
                self.list_cache.num_item_lines(item, max_items, measure).0
            })
            .sum();
        lines / count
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
        let printer = &mut self.output.printer;
        if config.print_query {
            let input: String = self.input.text.iter().collect();
            printer(input.as_bytes());
        }
        if !config.expect.is_empty() {
            printer(self.binding.pressed.as_bytes());
        }
        for text in &self.output.print_queue {
            printer(text);
        }
        let mut print_item = |item: ItemRef<'_>| {
            if let Some(transform) = &self.output.accept_nth {
                printer(&item.accept_nth(config.ansi, &config.delimiter, transform.as_ref()));
            } else {
                printer(&item.as_bytes(config.ansi));
            }
        };
        if !self.list.selected.is_empty() {
            for selected in self.list.sort_selected() {
                print_item(selected.item.as_ref());
            }
            true
        } else if let Some(item) = self.list.current_item() {
            print_item(item);
            true
        } else {
            false
        }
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
        if let Some(feedback) = self.wait.feedback.take() {
            feedback.store(false, Ordering::Relaxed);
        }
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
        let merger = &self.list.merger;
        let count = merger.len() as i32;
        let max_lines = self.max_items();
        let measure = self.line_measure();
        let multi = self.decorations.can_span_multi_lines();
        let mut item_lines = |index: i32, at_most| {
            self.list_cache
                .num_item_lines(merger.get(index as usize).unwrap(), at_most, measure)
        };

        self.list.offset = constrain(self.list.offset, 0, count);
        for _ in 0..max_lines {
            let mut num_items = max_lines;
            if multi && count > 0 {
                let mut found = 0;
                let mut lines_sum = 0;
                // Try the rows after the offset first, then fill from before it.
                for index in (self.list.offset..count).chain((0..self.list.offset).rev()) {
                    let (lines, overflow) = item_lines(index, max_lines - lines_sum);
                    lines_sum += lines;
                    if lines_sum >= max_lines {
                        // Allow a clipped item only if it is the first one.
                        found += i32::from(found == 0 || !overflow);
                        break;
                    }
                    found += 1;
                }
                num_items = found;
            }
            self.list.cy = constrain(self.list.cy, 0, (count - 1).max(0));
            let min_offset = (self.list.cy - num_items + 1).max(0);
            let max_offset = (count - num_items).min(self.list.cy).max(0);
            let prev_offset = self.list.offset;
            self.list.offset = constrain(self.list.offset, min_offset, max_offset);
            if self.decorations.scroll_off > 0 {
                let scroll_off = (max_lines / 2).min(self.decorations.scroll_off);
                let mut offset = self.list.offset;
                // Adjust in two phases to avoid alternating up and down.
                for phase in 0..2 {
                    loop {
                        let item_height = if multi && self.list.cy < count {
                            item_lines(self.list.cy, max_lines).0
                        } else {
                            1 + measure.gap
                        };
                        let lines_before = if multi {
                            (offset..self.list.cy.min(count)).fold(0, |sum, index| {
                                sum + item_lines(index, max_lines - sum - item_height).0
                            })
                        } else {
                            self.list.cy - offset
                        };
                        let lines_after = max_lines - lines_before - item_height;
                        if lines_before < scroll_off && lines_after < scroll_off {
                            break;
                        }
                        let next = if phase == 0 && lines_before < scroll_off {
                            min_offset.max(offset - 1)
                        } else if phase == 1 && lines_after < scroll_off {
                            max_offset.min(offset + 1)
                        } else {
                            offset
                        };
                        if next == offset {
                            break;
                        }
                        offset = next;
                    }
                }
                self.list.offset = offset;
            }
            if self.list.offset == prev_offset {
                break;
            }
        }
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
    state.wait.blocked = true;
    state.wait.blocked_at = Some(Instant::now());
    state.wait.pending = pending.to_vec();
    let active = Arc::new(AtomicBool::new(true));
    if let Some(previous) = state.wait.feedback.replace(Arc::clone(&active)) {
        previous.store(false, Ordering::Relaxed);
    }
    let requests = Arc::downgrade(&shared.req_box);
    std::thread::spawn(move || {
        std::thread::sleep(PROGRESS_MIN_DURATION);
        if active.load(Ordering::Relaxed)
            && let Some(requests) = requests.upgrade()
        {
            requests.set(ReqEvent::Request(Req::Prompt));
            requests.set(ReqEvent::Request(Req::Info));
        }
    });
}

impl Terminal {
    pub fn input(&self) -> (bool, Vec<char>) {
        let state = sif_util::trace_measure!("wait_state", self.0.state.lock().unwrap());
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

    pub fn update_count(
        &self,
        count: usize,
        final_: bool,
        failed_command: Option<std::ffi::OsString>,
    ) {
        let mut state = sif_util::trace_measure!("wait_state", self.0.state.lock().unwrap());
        state.info.count = count;
        if self.0.config.has_load_actions && state.info.reading && final_ {
            state.search.trigger_load = true;
        }
        state.info.reading = !final_;
        self.0.channels.set_reading(!final_);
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
        let final_ = result.is_final();
        let (Some(merger), Some(pass_merger)) = (result.merger, result.pass_merger) else {
            assert!(result.cancelled, "completed match must carry both mergers");
            return;
        };
        let shared = &self.0;
        let mut guard = sif_util::trace_measure!("wait_state", shared.state.lock().unwrap());
        let state = &mut *guard;
        let wait_was_blocked = state.wait.blocked;
        let mut wake_up = false;
        if final_ {
            state.wait.searching = false;
            if state.wait.blocked {
                state.unblock_wait();
                wake_up = !state.wait.pending.is_empty();
                // Do not display the intermediate cursor before replaying motions.
                state.search.pending_req_list |= wake_up;
            }
            state.info.progress = 100;
        }
        let revision = merger.revision;
        let compatible = state.search.revision.compatible(revision);
        let mut prev_index = None;
        if compatible && !state.tracking.track.disabled() {
            prev_index = if state.list.merger.is_empty() {
                merger.first().map(|item| item.index())
            } else {
                state.list.current_index()
            };
        }
        // Keep the target across results from before change-header-lines.
        if result.header_lines == state.sections.header_lines
            && let Some(index) = state.selection.target_index.take()
        {
            prev_index = Some(index);
        }
        state.search.result_query = result.query;
        state.list.merger = Arc::clone(if state.list.raw {
            &pass_merger
        } else {
            &merger
        });
        state.list.result_merger = merger;
        // Pass-through mergers have no Go pattern, even if an empty pattern
        // drove the search. In particular, keep-right must see no match positions.
        state.list.display_pattern = if Arc::ptr_eq(&state.list.result_merger, &pass_merger) {
            None
        } else {
            display_pattern
        };
        state.search.pass_merger = pass_merger;
        state.list.match_map.clear();
        if state.list.raw {
            state.list.match_map.extend(
                state
                    .list
                    .result_merger
                    .iter()
                    .map(|item| (item.index(), item.rank)),
            );
        }
        if state.search.revision != revision {
            if compatible {
                let min = state.list.result_merger.min_index;
                let max = state.list.result_merger.max_index;
                state.list.selected.retain(|&index, _| match min.cmp(&max) {
                    std::cmp::Ordering::Less => (min..max).contains(&index),
                    std::cmp::Ordering::Greater => index >= min || index < max,
                    std::cmp::Ordering::Equal => false,
                });
            } else {
                state.search.excluded = Default::default();
                if state.tracking.sync
                    && !state.tracking.id_nth.is_empty()
                    && state.selection.multi > 0
                    && !state.list.selected.is_empty()
                {
                    state.selection.pending = state
                        .list
                        .selected
                        .drain()
                        .map(|(_, selected)| {
                            let key = track_key_for(
                                selected.item.as_ref(),
                                &state.tracking.id_nth,
                                &shared.config,
                            );
                            (key, selected)
                        })
                        .collect();
                }
                state.list.selected.clear();
                state.clear_num_lines_cache();
            }
            state.search.revision = revision;
            state.selection.version += 1;
            if state
                .search
                .before_with_nth
                .is_some_and(|before| revision.after(before))
            {
                state.search.before_with_nth = None;
                state.clear_num_lines_cache();
                state.force_rerender_list();
                if state.selection.multi > 0 && !state.list.selected.is_empty() {
                    let matches = state.list.result_merger.to_map();
                    state
                        .list
                        .selected
                        .retain(|index, _| matches.contains_key(index));
                }
            }
        }
        let mut send_event = |event: EventType| {
            state.search.pending_req_list = true;
            shared.channels.send(LoopEvent::Internal(event.as_event()));
        };
        // ReadFin and a result from the preceding partial snapshot can be
        // delivered in the same coordinator batch. Load actions must operate
        // on the completed list, not whichever scan happened to finish first.
        if final_ && state.search.trigger_load {
            state.search.trigger_load = false;
            send_event(EventType::Load);
        }
        let track_was_blocked = state.tracking.blocked;
        if !state.tracking.key.is_empty() && (!state.tracking.sync || !state.info.reading) {
            let tracking = &mut state.tracking;
            let found = state.list.merger.iter().enumerate().find(|&(_, item)| {
                *tracking.key_cache.entry(item.index()).or_insert_with(|| {
                    track_key_for(item, &tracking.id_nth, &shared.config) == tracking.key
                })
            });
            if let Some((position, item)) = found {
                state.list.cy = position as i32;
                if tracking.track.current() {
                    tracking.track.index = Some(item.index());
                }
            }
            if found.is_some() || !state.info.reading {
                state.unblock_track();
            }
        } else if let Some(index) = prev_index.filter(|&index| index >= 0) {
            let pos = state.list.cy - state.list.offset;
            let count = state.list.merger.len() as i32;
            let shown = &state.list.merger;
            let position =
                if Arc::ptr_eq(shown, &state.search.pass_merger) && !shown.chunks.is_empty() {
                    // Go's pass merger computes an index even past the last row.
                    // The normal cursor constraint still runs after tracking.
                    let position = index.wrapping_sub(shown.min_index);
                    let position = if state.list.tac {
                        count - position - 1
                    } else {
                        position
                    };
                    (position >= 0).then_some(position)
                } else {
                    shown.find_index(index).map(|position| position as i32)
                };
            if let Some(position) = position {
                state.list.cy = position;
                state.list.offset = state.list.cy - pos;
            } else if state.tracking.track.current() {
                state.tracking.track = TRACK_DISABLED;
                state.list.cy = pos;
                state.list.offset = 0;
            } else if state.list.cy > count {
                state.list.cy = count - count.min(state.max_items()) + pos;
            }
        }
        if !state.list_held() {
            state.vset(state.list.cy);
        }
        if !state.info.reading && !state.selection.pending.is_empty() {
            for item in state.list.merger.iter() {
                let key = track_key_for(item, &state.tracking.id_nth, &shared.config);
                if let Some(selected) = state.selection.pending.remove(&key) {
                    state.list.selected.insert(
                        item.index(),
                        SelectedItem {
                            order: selected.order,
                            item: OwnedItemRef::new(&state.list.merger, item),
                        },
                    );
                }
                if state.selection.pending.is_empty() {
                    break;
                }
            }
            state.selection.pending.clear();
        }
        let mut need_activation = false;
        let mut send_if_bound = |kind: EventType| {
            if state.binding.keymap.contains_key(&kind.into()) {
                state.search.pending_req_list = true;
                shared.channels.send(LoopEvent::Internal(kind.as_event()));
            }
        };
        // ReadFin can clear the spinner before an older partial match arrives.
        // Do not run cardinality bindings on that snapshot (a preview action
        // would otherwise remain visible even after the final result).
        let complete = final_ && !state.info.reading;
        if complete {
            match state.list.result_merger.len() {
                0 => {
                    send_if_bound(EventType::Zero);
                    need_activation = state.suppress
                        && !shared.config.has_result_actions
                        && !shared.config.has_load_actions
                        && shared.config.has_focus_actions;
                }
                1 => send_if_bound(EventType::One),
                _ => {}
            }
        }
        if shared.config.has_result_actions {
            send_if_bound(EventType::Result);
            if complete {
                send_if_bound(EventType::ResultFinal);
            }
        }
        let update_list = !state.list_held() && !state.search.pending_req_list;
        let update_prompt =
            track_was_blocked && !state.tracking.blocked || wait_was_blocked && !state.wait.blocked;
        #[cfg(feature = "profiling")]
        sif_util::trace::instant(if final_ {
            "result_final"
        } else {
            "result_partial"
        });
        drop(guard);
        if wake_up {
            shared.channels.send(LoopEvent::Wake);
        }
        shared.request(Req::Info);
        if update_list {
            shared.request(Req::List);
        }
        if update_prompt {
            shared.request(Req::Prompt);
        }
        if need_activation {
            shared.request(Req::Activate);
        }
    }
}
