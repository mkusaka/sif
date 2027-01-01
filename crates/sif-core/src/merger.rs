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
    chunks: Chunks,
    ranks: Vec<RankedItem>,
    pass_start: Option<usize>,
    count: usize,
    sorted: bool,
    tac: bool,
    pub final_: bool,
    pub revision: Revision,
    pub min_index: i32,
    pub max_index: i32,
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
            sorted: false,
            tac,
            final_: false,
            revision,
            min_index: min.wrapping_add(start as i32),
            max_index: max,
        }
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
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
