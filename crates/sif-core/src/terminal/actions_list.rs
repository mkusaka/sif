use std::collections::HashSet;
use std::sync::Arc;

use sif_tui::Window;

use crate::actions::{Action, ActionType};
use crate::options::{LayoutType, TRACK_DISABLED, TRACK_ENABLED, track_current};

use super::Req;
use super::event_loop::EventLoop;
use super::layout::WindowId;
use super::list::OwnedItemRef;

impl EventLoop<'_> {
    pub fn do_list_action(&mut self, action: &Action) -> bool {
        use ActionType::*;
        let multi = self.locked.selection.multi > 0;
        let reversed = self.locked.layout.kind != LayoutType::Default;
        match action.t {
            Exclude | ExcludeMulti => {
                if action.t == ExcludeMulti && !self.locked.list.selected.is_empty() {
                    self.denylist.extend(
                        self.locked
                            .list
                            .selected
                            .unordered()
                            .map(|(_, item)| item.index()),
                    );
                    self.locked.list.selected.clear();
                    self.locked.selection.version += 1;
                    self.changed = true;
                } else if let Some(index) = self.locked.list.current_index() {
                    self.denylist.push(index);
                    if action.t == Exclude {
                        self.locked.deselect_item(index);
                    }
                    self.changed = true;
                }
                self.changed |= action.t == ExcludeMulti;
            }
            RestoreExcluded => {
                self.denylist.clear();
                let excluded = &mut self.locked.search.excluded;
                if !excluded.indices.is_empty() {
                    excluded.indices = Arc::default();
                    excluded.version += 1;
                    self.changed = true;
                }
            }
            ClearSelection if multi => {
                self.locked.list.selected.clear();
                self.locked.selection.version += 1;
                self.req(&[Req::List, Req::Info]);
            }
            SelectAll | DeselectAll | ToggleAll if multi => {
                #[cfg(feature = "profiling")]
                let _span = sif_util::trace::span("bulk_selection");
                let merger = Arc::clone(&self.locked.list.result_merger);
                let limit = merger.len().min(self.locked.selection.multi);
                let order = self.locked.selection.version + 1;
                if action.t != DeselectAll
                    && self.locked.list.selected.set_run(&merger, limit, order)
                {
                    self.locked.selection.version += limit as i64;
                    self.req(&[Req::List, Req::Info]);
                    return true;
                }
                if action.t != SelectAll && self.locked.list.selected.clear_full_run(&merger) {
                    self.locked.selection.version += merger.len() as i64;
                    self.req(&[Req::List, Req::Info]);
                    return true;
                }
                let mut previous = HashSet::new();
                if action.t != SelectAll {
                    for i in 0..merger.len() {
                        if self.locked.list.selected.is_empty() {
                            break;
                        }
                        let index = merger.get(i).expect("valid result index").index();
                        if action.t == DeselectAll || self.locked.list.selected.contains(index) {
                            if action.t == ToggleAll {
                                previous.insert(i);
                            }
                            self.locked.deselect_item(index);
                        }
                    }
                }
                if action.t != DeselectAll {
                    for i in 0..merger.len() {
                        if !previous.contains(&i) {
                            let item = OwnedItemRef::new(
                                &merger,
                                merger.get(i).expect("valid result index"),
                            );
                            if !self.locked.select_item(item) {
                                break;
                            }
                        }
                    }
                }
                self.req(&[Req::List, Req::Info]);
            }
            Select if multi => {
                if let Some(item) = self.locked.list.current_owned_item()
                    && self.locked.select_item_changed(item)
                {
                    self.req(&[Req::List, Req::Info]);
                }
            }
            Deselect if multi => {
                if let Some(index) = self.locked.list.current_index()
                    && self.locked.deselect_item_changed(index)
                {
                    self.req(&[Req::List, Req::Info]);
                }
            }
            ToggleIn | ToggleOut => {
                let up = (action.t == ToggleIn) == reversed;
                return self.do_action(&Action::new(if up { ToggleUp } else { ToggleDown }).into());
            }
            Toggle | ToggleUp | ToggleDown if multi => {
                if let Some(item) = self.locked.list.current_owned_item()
                    && self.locked.toggle_item(item)
                {
                    if action.t != Toggle {
                        self.locked
                            .vmove(if action.t == ToggleUp { 1 } else { -1 }, true);
                    }
                    self.req(&[Req::Info, Req::List]);
                }
            }
            Down | DownMatch | Up | UpMatch => {
                let dir = if matches!(action.t, Up | UpMatch) {
                    1
                } else {
                    -1
                };
                if self.locked.list.raw && matches!(action.t, DownMatch | UpMatch) {
                    if !self.locked.list.result_merger.is_empty() {
                        let cy = self.locked.list.cy;
                        while self.locked.vmove(dir, true)
                            && !self.locked.list.is_current_item_match()
                        {}
                        if !self.locked.list.is_current_item_match() {
                            self.locked.vset(cy);
                        }
                    }
                } else {
                    self.locked.vmove(dir, true);
                }
                self.req(&[Req::List]);
            }
            ToggleRaw | EnableRaw | DisableRaw => self.set_raw(match action.t {
                ToggleRaw => !self.locked.list.raw,
                EnableRaw => true,
                _ => false,
            }),
            First | Best | Last | Position => {
                let total = self.locked.list.merger.len() as i32;
                let target = match action.t {
                    Best if self.locked.list.raw => self
                        .locked
                        .list
                        .result_merger
                        .get(0)
                        .and_then(|item| self.locked.list.merger.find_index(item.index()))
                        .map(|index| index as i32),
                    Last => Some(total - 1),
                    Position => {
                        let Ok(mut n) = action.a.parse::<i64>() else {
                            return true;
                        };
                        if n > 0 {
                            n -= 1;
                        } else if n < 0 {
                            n += i64::from(total);
                        }
                        Some(n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                    }
                    _ => Some(0),
                };
                if let Some(target) = target {
                    self.locked.vset(target);
                }
                self.locked.constrain();
                self.req(&[Req::List]);
            }
            PageUp | PageDown | HalfPageUp | HalfPageDown => {
                let up = matches!(action.t, PageUp | HalfPageUp);
                let half = matches!(action.t, HalfPageUp | HalfPageDown);
                self.move_page(if up != reversed { 1 } else { -1 }, half);
            }
            OffsetUp | OffsetDown => {
                let diff = if action.t == OffsetUp { 1 } else { -1 };
                self.locked.list.offset += if reversed { -diff } else { diff };
                let before = self.locked.list.offset;
                self.locked.constrain();
                if before != self.locked.list.offset {
                    self.locked.list.offset = before;
                    self.locked.vmove(diff, false);
                }
                self.req(&[Req::List]);
            }
            OffsetMiddle => {
                let height = self.locked.windows.get(WindowId::List).height();
                let previous = std::mem::replace(&mut self.locked.decorations.scroll_off, height);
                self.locked.constrain();
                self.locked.decorations.scroll_off = previous;
                self.req(&[Req::List]);
            }
            PrevSelected | NextSelected => {
                if !self.locked.list.selected.is_empty() {
                    let total = self.locked.list.merger.len() as i32;
                    let direction = if reversed == (action.t == NextSelected) {
                        1
                    } else {
                        -1
                    };
                    for i in 1..total {
                        let y = (self.locked.list.cy + direction * i).rem_euclid(total);
                        if self
                            .locked
                            .list
                            .merger
                            .get(y as usize)
                            .is_some_and(|item| self.locked.list.selected.contains(item.index()))
                        {
                            self.locked.vset(y);
                            self.req(&[Req::List]);
                            break;
                        }
                    }
                }
            }
            ToggleSort => {
                self.locked.search.sort = !self.locked.search.sort;
                self.changed = true;
            }
            ToggleTrack | ToggleTrackCurrent | TrackCurrent | UntrackCurrent => {
                let track = self.locked.tracking.track;
                let current = || {
                    self.locked
                        .list
                        .current_index()
                        .map_or(TRACK_ENABLED, track_current)
                };
                self.locked.tracking.track = match action.t {
                    ToggleTrack if track.disabled() => TRACK_ENABLED,
                    ToggleTrack if track.global() => TRACK_DISABLED,
                    ToggleTrackCurrent | UntrackCurrent if track.current() => TRACK_DISABLED,
                    ToggleTrackCurrent if track.disabled() => current(),
                    TrackCurrent if !track.global() => current(),
                    _ => track,
                };
                if action.t == TrackCurrent {
                    self.req(&[Req::Info]);
                } else {
                    self.req(&[Req::Prompt, Req::Info]);
                }
            }
            _ => {}
        }
        true
    }

    fn set_raw(&mut self, raw: bool) {
        if raw == self.locked.list.raw {
            return;
        }
        let pos = self.locked.list.cy - self.locked.list.offset;
        let mut index = self.locked.list.current_index();
        if raw {
            if self.locked.list.match_map.is_empty() {
                self.locked.list.match_map = self
                    .locked
                    .list
                    .result_merger
                    .to_map()
                    .into_iter()
                    .map(|(index, item)| (index, item.rank))
                    .collect();
            }
            self.locked.list.merger = Arc::clone(&self.locked.search.pass_merger);
        } else {
            if !self.locked.list.is_current_item_match() && self.locked.list.result_merger.len() > 1
            {
                let cy = self.locked.list.cy;
                let total = self.locked.list.merger.len() as i32;
                'nearest: for distance in 1..total {
                    for y in [cy + distance, cy - distance] {
                        if let Some(item) = self.locked.list.merger.get(y as usize)
                            && self.locked.list.is_item_match(item)
                        {
                            index = Some(item.index());
                            break 'nearest;
                        }
                    }
                }
            }
            self.locked.list.merger = Arc::clone(&self.locked.list.result_merger);
            if self.locked.selection.multi > 0 && !self.locked.list.selected.is_empty() {
                self.locked.filter_selected();
                self.req(&[Req::Info]);
            }
        }
        self.locked.list.raw = raw;
        if let Some(index) = index {
            self.locked.list.cy = self.locked.list.merger.find_index(index).unwrap_or(0) as i32;
            self.locked.list.offset = self.locked.list.cy - pos;
        }
        self.locked.force_rerender_list();
        self.req(&[Req::List]);
    }

    fn move_page(&mut self, direction: i32, half: bool) {
        let max = self.locked.max_items();
        let steps = (if half { max / 2 } else { max - 1 }).max(1);
        if !self.locked.decorations.can_span_multi_lines() {
            let cy = self.locked.list.cy;
            self.locked.vset(cy + direction * steps);
        } else {
            self.locked.constrain();
            let measure = self.locked.line_measure();
            let state = &mut *self.locked;
            let mut edge = state.list.offset;
            let mut sum = 0;
            while let Some(item) = state.list.merger.get(edge as usize) {
                sum += state.list_cache.num_item_lines(item, max, measure).0;
                if sum >= max {
                    if direction < 0 && sum > max {
                        edge += 1;
                    }
                    break;
                }
                edge += direction;
            }
            for i in 0..steps {
                let (cy, offset) = (self.locked.list.cy, self.locked.list.offset);
                self.locked.vset(cy + direction);
                self.locked.constrain();
                if cy == self.locked.list.cy {
                    break;
                }
                if i > 0 && (self.locked.list.offset - edge) * direction > 0 {
                    self.locked.list.cy = cy;
                    self.locked.list.offset = offset;
                    break;
                }
            }
        }
        self.req(&[Req::List]);
    }
}
