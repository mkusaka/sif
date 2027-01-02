use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::Mutex,
};

use crate::chunklist::{CHUNK_SIZE, Chunks, count_items};
use crate::result::{ItemRef, RankedItem};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision {
    pub major: u64,
    pub minor: u64,
}

impl Revision {
    pub fn bump_major(&mut self) {
        self.major += 1;
        self.minor = 0;
    }
    pub fn bump_minor(&mut self) {
        self.minor += 1;
    }
    pub fn compatible(self, other: Self) -> bool {
        self.major == other.major
    }
    pub fn after(self, other: Self) -> bool {
        self > other
    }
}

/// Owns the snapshot and exposes a single result order through shared borrows.
#[derive(Debug)]
pub struct Merger {
    pub(crate) chunks: Chunks,
    ranks: Vec<RankedItem>,
    pass_start: Option<usize>,
    merge: Option<Mutex<MergeState>>,
    count: usize,
    sorted: bool,
    tac: bool,
    pub final_: bool,
    pub revision: Revision,
    pub min_index: i32,
    pub max_index: i32,
}

type Priority = Reverse<(u64, i32, usize)>;

#[derive(Debug)]
struct MergeState {
    lists: Vec<std::vec::IntoIter<RankedItem>>,
    // Heap entries point to the current head of each worker's list.
    heap: BinaryHeap<Priority>,
    merged: Vec<RankedItem>,
}

fn priority(chunks: &Chunks, rank: RankedItem, list: usize, sorted: bool, tac: bool) -> Priority {
    let index = rank.resolve(chunks).index();
    Reverse((
        if sorted { rank.sort_key() } else { 0 },
        if sorted && tac { !index } else { index },
        list,
    ))
}

impl Merger {
    pub fn empty(revision: Revision) -> Self {
        Self::new(Chunks::default(), Vec::new(), false, false, revision, 0, 0)
    }

    pub fn new(
        chunks: Chunks,
        ranks: Vec<RankedItem>,
        sorted: bool,
        tac: bool,
        revision: Revision,
        min_index: i32,
        max_index: i32,
    ) -> Self {
        Self {
            chunks,
            count: ranks.len(),
            ranks,
            pass_start: None,
            merge: None,
            sorted,
            tac,
            final_: false,
            revision,
            min_index,
            max_index,
        }
    }

    pub fn pass(chunks: Chunks, tac: bool, revision: Revision, start: usize) -> Self {
        let (min, max) = index_bounds(&chunks);
        Self {
            count: count_items(&chunks).saturating_sub(start),
            chunks,
            ranks: Vec::new(),
            pass_start: Some(start),
            merge: None,
            sorted: false,
            tac,
            final_: false,
            revision,
            min_index: min.wrapping_add(start as i32),
            max_index: max,
        }
    }

    pub fn from_lists(
        chunks: Chunks,
        lists: Vec<Vec<RankedItem>>,
        sorted: bool,
        tac: bool,
        revision: Revision,
    ) -> Self {
        let (min, max) = index_bounds(&chunks);
        let mut merger = Self::new(chunks, Vec::new(), sorted, tac, revision, min, max);
        let mut lists = lists.into_iter().filter(|l| !l.is_empty());
        let first = lists.next().unwrap_or_default();
        let Some(second) = lists.next() else {
            merger.count = first.len();
            merger.ranks = first;
            return merger;
        };
        let lists: Vec<_> = [first, second]
            .into_iter()
            .chain(lists)
            .map(Vec::into_iter)
            .collect();
        merger.count = lists.iter().map(ExactSizeIterator::len).sum();
        let heap = lists
            .iter()
            .enumerate()
            .map(|(i, r)| priority(&merger.chunks, r.as_slice()[0], i, sorted, tac))
            .collect();
        merger.merge = Some(Mutex::new(MergeState {
            lists,
            heap,
            merged: Vec::new(),
        }));
        merger
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Reader snapshots have consecutive indices (including across wraparound).
    /// Ranked results may have gaps or a different order and cannot use a run.
    pub(crate) fn contiguous_pass_order(&self) -> Option<(i32, bool)> {
        self.pass_start?;
        if self.count == 0
            || self.max_index.wrapping_sub(self.min_index) as u32 as usize != self.count
        {
            return None;
        }
        Some((
            if self.tac {
                self.max_index.wrapping_sub(1)
            } else {
                self.min_index
            },
            self.tac,
        ))
    }

    pub fn get(&self, mut index: usize) -> Option<ItemRef<'_>> {
        if index >= self.count {
            return None;
        }
        if self.tac && !self.sorted {
            index = self.count - index - 1;
        }
        let rank = if let Some(start) = self.pass_start {
            let index = index + start;
            let first = self.chunks[0].items().len();
            let (chunk, item) = if index < first {
                (0, index)
            } else {
                (
                    1 + (index - first) / CHUNK_SIZE,
                    (index - first) % CHUNK_SIZE,
                )
            };
            RankedItem {
                chunk: chunk as u32,
                item: item as u32,
                points: [0; 4],
            }
        } else if let Some(state) = &self.merge {
            let mut state = state.lock().unwrap();
            while state.merged.len() <= index {
                let Reverse((_, _, list)) = state.heap.pop().expect("valid result index");
                let rank = state.lists[list].next().expect("nonempty merge list");
                if let Some(&next) = state.lists[list].as_slice().first() {
                    state
                        .heap
                        .push(priority(&self.chunks, next, list, self.sorted, self.tac));
                }
                state.merged.push(rank);
            }
            state.merged[index]
        } else {
            self.ranks[index]
        };
        Some(rank.resolve(&self.chunks))
    }

    pub fn first(&self) -> Option<ItemRef<'_>> {
        if self.tac && !self.sorted {
            self.get(self.count.saturating_sub(1))
        } else {
            self.get(0)
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = ItemRef<'_>> + '_ {
        (0..self.count).map(|i| self.get(i).expect("valid result index"))
    }

    pub fn find_index(&self, index: i32) -> Option<usize> {
        if self.pass_start.is_some() {
            let i = usize::try_from(i64::from(index) - i64::from(self.min_index)).ok()?;
            (i < self.count).then(|| if self.tac { self.count - i - 1 } else { i })
        } else {
            self.iter().position(|item| item.index() == index)
        }
    }

    pub fn same_items(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        if self.revision != other.revision || self.count != other.count {
            return false;
        }
        if self.pass_start.is_some() && other.pass_start.is_some() {
            return self.min_index == other.min_index && self.tac == other.tac;
        }
        self.iter()
            .map(|r| r.index())
            .eq(other.iter().map(|r| r.index()))
    }

    pub fn to_map(&self) -> HashMap<i32, ItemRef<'_>> {
        self.iter().map(|r| (r.index(), r)).collect()
    }

    pub fn cacheable(&self) -> bool {
        self.count < 100_000
    }
}

pub(crate) fn index_bounds(chunks: &Chunks) -> (i32, i32) {
    let min = chunks
        .first()
        .and_then(|c| c.items().first())
        .map_or(0, |item| item.index());
    let max = chunks.last().map_or(min, |chunk| chunk.last_index(min));
    (min, max)
}

#[cfg(test)]
#[test]
fn pass_order_requires_nonempty_contiguous_indices() {
    use std::sync::Arc;

    use crate::{Item, chunklist::Chunk};

    for (indices, expected) in [
        (&[][..], None),
        (&[10, 11][..], Some((11, true))),
        (&[10, 12][..], None),
        (&[i32::MAX, i32::MIN][..], Some((i32::MIN, true))),
    ] {
        let chunks = if indices.is_empty() {
            Arc::from([])
        } else {
            vec![Arc::new(Chunk::new(
                indices.iter().map(|&i| Item::new(b"item", i)).collect(),
            ))]
            .into()
        };
        let merger = Merger::pass(chunks, true, Revision::default(), 0);
        assert_eq!(merger.contiguous_pass_order(), expected, "{indices:?}");
    }
}
