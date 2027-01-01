#[cfg(test)]
#[path = "tests/selection.rs"]
mod tests;

use std::collections::{HashMap, hash_map::Entry};
use std::sync::Arc;

use crate::{ItemRef, Merger};

use super::list::OwnedItemRef;

#[derive(Clone)]
struct SelectedItem {
    order: i64,
    item: OwnedItemRef,
}

/// A bulk selection of an initially unselected pass-through result. Position
/// in the result determines both the item index and its selection order. Only
/// allocate a bitmap if some items in the run are deselected.
#[derive(Clone)]
struct SelectionRun {
    merger: Arc<Merger>,
    first_index: i32,
    reversed: bool,
    len: usize,
    initial_len: usize,
    first_order: i64,
    removed: Vec<u64>,
}

impl SelectionRun {
    fn position(&self, index: i32) -> Option<usize> {
        let pos = if self.reversed {
            self.first_index.wrapping_sub(index)
        } else {
            index.wrapping_sub(self.first_index)
        } as u32 as usize;
        (pos < self.initial_len && !self.is_removed(pos)).then_some(pos)
    }

    fn is_removed(&self, pos: usize) -> bool {
        self.removed
            .get(pos / 64)
            .is_some_and(|word| word & (1 << (pos % 64)) != 0)
    }

    fn remove(&mut self, pos: usize) {
        if self.removed.is_empty() {
            self.removed.resize(self.initial_len.div_ceil(64), 0);
        }
        self.removed[pos / 64] |= 1 << (pos % 64);
        self.len -= 1;
    }

    fn positions(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.initial_len).filter(|&pos| !self.is_removed(pos))
    }

    fn item(&self, pos: usize) -> ItemRef<'_> {
        self.merger.get(pos).expect("valid selection position")
    }

    fn order(&self, pos: usize) -> i64 {
        self.first_order + pos as i64
    }

    fn iter(&self) -> impl Iterator<Item = (i64, ItemRef<'_>)> + '_ {
        self.positions()
            .map(|pos| (self.order(pos), self.item(pos)))
    }
}

#[derive(Clone, Default)]
pub(super) struct Selections {
    run: Option<SelectionRun>,
    singles: HashMap<i32, SelectedItem>,
}

impl Selections {
    pub fn len(&self) -> usize {
        self.singles.len() + self.run.as_ref().map_or(0, |run| run.len)
    }

    pub fn is_empty(&self) -> bool {
        self.run.is_none() && self.singles.is_empty()
    }

    pub fn clear(&mut self) {
        self.run = None;
        self.singles.clear();
    }

    pub fn contains(&self, index: i32) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.position(index).is_some())
            || self.singles.contains_key(&index)
    }

    pub fn insert(&mut self, item: OwnedItemRef, order: i64) -> bool {
        let index = item.as_ref().index();
        if self
            .run
            .as_ref()
            .is_some_and(|run| run.position(index).is_some())
        {
            return false;
        }
        if let Entry::Vacant(entry) = self.singles.entry(index) {
            entry.insert(SelectedItem { order, item });
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, index: i32) -> bool {
        if let Some(run) = &mut self.run
            && let Some(pos) = run.position(index)
        {
            run.remove(pos);
            if run.len == 0 {
                self.run = None;
            }
            true
        } else {
            self.singles.remove(&index).is_some()
        }
    }

    /// A restored selection can replace a newer item and carry an order that
    /// predates the run (created while the new source was still loading).
    pub fn restore(&mut self, item: OwnedItemRef, order: i64) {
        self.materialize_run();
        self.singles
            .insert(item.as_ref().index(), SelectedItem { order, item });
    }

    fn materialize_run(&mut self) {
        if let Some(run) = self.run.take() {
            self.singles.extend(run.positions().map(|pos| {
                let item = run.item(pos);
                (
                    item.index(),
                    SelectedItem {
                        order: run.order(pos),
                        item: OwnedItemRef::new(&run.merger, item),
                    },
                )
            }));
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(i32) -> bool) {
        self.singles.retain(|&index, _| keep(index));
        if let Some(run) = &mut self.run {
            for pos in 0..run.initial_len {
                if !run.is_removed(pos) && !keep(run.item(pos).index()) {
                    run.remove(pos);
                }
            }
            // In particular, a rolling tail should not keep a mostly expired
            // snapshot alive. Keep only the chunks of the remaining items.
            if run.len <= run.initial_len / 2 {
                self.materialize_run();
            }
        }
    }

    pub fn set_run(&mut self, merger: &Arc<Merger>, len: usize, first_order: i64) -> bool {
        // Small selections are cheaper to keep as individual items and need
        // not hold the rest of the result alive (e.g. --multi=2).
        if !self.is_empty() || len < 64 || len < merger.len().div_ceil(2) {
            return false;
        }
        let Some((first_index, reversed)) = merger.contiguous_pass_order() else {
            return false;
        };
        self.run = Some(SelectionRun {
            merger: Arc::clone(merger),
            first_index,
            reversed,
            len,
            initial_len: len,
            first_order,
            removed: Vec::new(),
        });
        true
    }

    /// Fast path for toggling/deselecting the unchanged full result a second time.
    pub fn clear_full_run(&mut self, merger: &Arc<Merger>) -> bool {
        if self.singles.is_empty()
            && self
                .run
                .as_ref()
                .is_some_and(|run| run.len == merger.len() && Arc::ptr_eq(&run.merger, merger))
        {
            self.run = None;
            true
        } else {
            false
        }
    }

    pub fn unordered(&self) -> impl Iterator<Item = (i64, ItemRef<'_>)> + '_ {
        self.run.iter().flat_map(SelectionRun::iter).chain(
            self.singles
                .values()
                .map(|selected| (selected.order, selected.item.as_ref())),
        )
    }

    fn sorted_singles(&self) -> Vec<&SelectedItem> {
        #[cfg(feature = "profiling")]
        let _span = sif_util::trace::span("selection_order");
        let mut singles: Vec<_> = self.singles.values().collect();
        singles.sort_unstable_by_key(|item| item.order);
        singles
    }

    pub fn ordered(&self) -> impl Iterator<Item = ItemRef<'_>> + '_ {
        // The run is installed only when empty, so it precedes every single.
        self.run
            .iter()
            .flat_map(|run| run.positions().map(|pos| run.item(pos)))
            .chain(
                self.sorted_singles()
                    .into_iter()
                    .map(|selected| selected.item.as_ref()),
            )
    }

    pub fn ordered_owned(&self) -> impl Iterator<Item = OwnedItemRef> + '_ {
        self.run
            .iter()
            .flat_map(|run| {
                run.positions()
                    .map(|pos| OwnedItemRef::new(&run.merger, run.item(pos)))
            })
            .chain(
                self.sorted_singles()
                    .into_iter()
                    .map(|selected| selected.item.clone()),
            )
    }
}
