#[cfg(test)]
#[path = "tests/selection.rs"]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use crate::kernels::{
    SelectedItem, SelectionRun as Run, SelectionSource, materialize_selection, new_run_mask,
    run_length_eligible, run_next, run_order, run_position, run_remove, run_removed,
    selection_insert, selection_remove, selection_toggle,
};
use crate::{ItemRef, Merger};

use super::list::OwnedItemRef;

/// A bulk selection of an initially unselected pass-through result. Position
/// in the result determines both the item index and its selection order. Only
/// allocate a bitmap if some items in the run are deselected.
type SelectionRun = Run<Arc<Merger>>;

impl SelectionSource<OwnedItemRef> for Arc<Merger> {
    #[inline]
    fn own_at(&self, pos: usize) -> (i32, OwnedItemRef) {
        let item = self.get(pos).expect("valid selection position");
        (item.index(), OwnedItemRef::new(self, item))
    }
}

impl SelectionRun {
    fn position(&self, index: i32) -> Option<usize> {
        run_position(&self.mask, index)
    }

    fn positions(&self) -> impl Iterator<Item = usize> + '_ {
        let mut from = 0;
        std::iter::from_fn(move || {
            let pos = run_next(&self.mask, from)?;
            from = pos + 1;
            Some(pos)
        })
    }

    fn item(&self, pos: usize) -> ItemRef<'_> {
        self.merger.get(pos).expect("valid selection position")
    }

    fn order(&self, pos: usize) -> i64 {
        run_order(&self.mask, pos)
    }

    fn iter(&self) -> impl Iterator<Item = (i64, ItemRef<'_>)> + '_ {
        self.positions()
            .map(|pos| (self.order(pos), self.item(pos)))
    }
}

#[derive(Clone, Default)]
pub(super) struct Selections {
    run: Option<SelectionRun>,
    singles: HashMap<i32, SelectedItem<OwnedItemRef>>,
}

impl Selections {
    pub fn len(&self) -> usize {
        self.singles.len() + self.run.as_ref().map_or(0, |run| run.mask.len)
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
        selection_insert(&self.run, &mut self.singles, index, item, order)
    }

    pub fn remove(&mut self, index: i32) -> bool {
        selection_remove(&mut self.run, &mut self.singles, index)
    }

    pub fn toggle(&mut self, item: OwnedItemRef, version: &mut i64, limit: usize) -> bool {
        let index = item.as_ref().index();
        selection_toggle(
            &mut self.run,
            &mut self.singles,
            index,
            item,
            version,
            limit,
        )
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
            materialize_selection(&run, &mut self.singles);
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(i32) -> bool) {
        self.singles.retain(|&index, _| keep(index));
        if let Some(run) = &mut self.run {
            for pos in 0..run.mask.initial_len {
                if !run_removed(&run.mask.removed, pos) && !keep(run.item(pos).index()) {
                    run_remove(&mut run.mask, pos);
                }
            }
            // In particular, a rolling tail should not keep a mostly expired
            // snapshot alive. Keep only the chunks of the remaining items.
            if run.mask.len <= run.mask.initial_len / 2 {
                self.materialize_run();
            }
        }
    }

    pub fn set_run(&mut self, merger: &Arc<Merger>, len: usize, first_order: i64) -> bool {
        // Small selections are cheaper to keep as individual items and need
        // not hold the rest of the result alive (e.g. --multi=2).
        if !self.is_empty() || !run_length_eligible(len, merger.len()) {
            return false;
        }
        let Some((first_index, reversed)) = merger.contiguous_pass_order() else {
            return false;
        };
        self.run = Some(SelectionRun {
            merger: Arc::clone(merger),
            mask: new_run_mask(first_index, reversed, len, first_order),
        });
        true
    }

    /// Fast path for toggling/deselecting the unchanged full result a second time.
    pub fn clear_full_run(&mut self, merger: &Arc<Merger>) -> bool {
        if self.singles.is_empty()
            && self
                .run
                .as_ref()
                .is_some_and(|run| run.mask.len == merger.len() && Arc::ptr_eq(&run.merger, merger))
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

    fn sorted_singles(&self) -> Vec<&SelectedItem<OwnedItemRef>> {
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
