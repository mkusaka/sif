use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::{
    item::Item,
    kernels::{
        after_trim, count_chunks, push_record, skip_chunks, tail_drop, take_items, trim_chunks,
    },
    merger::Revision,
    tokenizer::Token,
};

pub use crate::kernels::CHUNK_SIZE;
pub type Chunks = Arc<[Arc<Chunk>]>;

#[derive(Debug, Default)]
pub struct Chunk {
    items: Vec<Item>,
    retired: AtomicBool,
    ascii_runs: OnceLock<Box<[AsciiRun]>>,
    tokens: OnceLock<Mutex<Option<(Revision, TokenSlots)>>>,
}

pub(crate) type TokenSlots = Arc<[OnceLock<Vec<Token>>]>;

#[derive(Debug)]
pub(crate) struct AsciiRun {
    pub first_item: usize,
    pub bounds: Range<usize>,
    // One end offset per record; the next starts just past the delimiter.
    pub ends: Box<[u32]>,
}

impl Chunk {
    pub(crate) fn token_slots(&self, revision: Revision) -> TokenSlots {
        let mut current = self.tokens.get_or_init(|| Mutex::new(None)).lock().unwrap();
        if let Some((r, slots)) = &*current
            && *r == revision
        {
            return Arc::clone(slots);
        }
        let slots: TokenSlots = (0..self.items.len()).map(|_| OnceLock::new()).collect();
        *current = Some((revision, Arc::clone(&slots)));
        slots
    }

    pub fn new(items: Vec<Item>) -> Self {
        assert!(items.len() <= CHUNK_SIZE);
        Self {
            items,
            ..Self::default()
        }
    }

    pub(crate) fn ascii_runs(&self) -> &[AsciiRun] {
        self.ascii_runs.get_or_init(|| {
            let mut items = self.items.iter().enumerate().peekable();
            let mut runs = Vec::new();
            while let Some((first_item, first)) = items.next() {
                let Some((bytes, first)) = first.text.ascii_span() else {
                    continue;
                };
                let (mut end, mut len) = (first.end, 1);
                while let Some(&(_, next)) = items.peek()
                    && let Some((next_bytes, range)) = next.text.ascii_span()
                    && std::ptr::eq(bytes, next_bytes)
                    && end.checked_add(1) == Some(range.start)
                {
                    items.next();
                    end = range.end;
                    len += 1;
                }
                // The batch search is for short records: on long records the
                // extra pass costs more than restarting the per-record search.
                if len >= 16 && (end - first.start) as usize / len <= 128 {
                    let ends = self.items[first_item..first_item + len]
                        .iter()
                        .map(|item| item.text.ascii_span().unwrap().1.end)
                        .collect();
                    runs.push(AsciiRun {
                        first_item,
                        bounds: first.start as usize..end as usize,
                        ends,
                    });
                }
            }
            runs.into()
        })
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn is_full(&self) -> bool {
        self.items.len() == CHUNK_SIZE
    }

    pub(crate) fn retire(&self) {
        self.retired.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Relaxed)
    }

    pub fn last_index(&self, fallback: i32) -> i32 {
        self.items
            .last()
            .map_or(fallback, |item| item.index().wrapping_add(1))
    }
}

pub fn count_items(chunks: &[Arc<Chunk>]) -> usize {
    count_chunks(chunks, |chunk| chunk.items.len())
}

// Unused by sif, and called only by tests in fzf as well. Kept for its Go test; see the note in
// `sif_util`.
pub fn get_items(chunks: &[Arc<Chunk>], n: usize) -> Vec<Item> {
    take_items(chunks, n, |c| c.items(), Item::uncached_copy)
}

pub fn skip_items(chunks: &[Arc<Chunk>], n: usize) -> Chunks {
    let (chunks, n) = skip_chunks(chunks, n, |c| c.items.len());
    if n > 0
        && let Some((first, rest)) = chunks.split_first()
    {
        let tail = first.items[n..].iter().map(Item::uncached_copy).collect();
        std::iter::once(Arc::new(Chunk::new(tail)))
            .chain(rest.iter().cloned())
            .collect()
    } else {
        chunks.into()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChunkSnapshot {
    pub chunks: Chunks,
    pub pinned: Arc<[Item]>,
}

impl ChunkSnapshot {
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.pinned
            .iter()
            .chain(self.chunks.iter().flat_map(|c| c.items()))
    }
    pub fn count(&self) -> usize {
        self.pinned.len() + count_items(&self.chunks)
    }
    pub fn header(&self, n: usize) -> Vec<Item> {
        self.items().take(n).map(Item::detached_copy).collect()
    }
    pub fn body(&self, n: usize) -> Chunks {
        let skip = n.saturating_sub(self.pinned.len());
        if skip == 0 {
            Arc::clone(&self.chunks)
        } else {
            skip_items(&self.chunks, skip)
        }
    }
}

/// Only the filling chunk is mutable. Full chunks can be shared with a scan.
pub struct ChunkList<B> {
    build: B,
    chunks: VecDeque<Arc<Chunk>>,
    filling: Vec<Item>,
    pinned: Vec<Item>,
    count: usize,
    pub tail: usize,
    pub header_lines: usize,
}

impl ChunkList<()> {
    pub(crate) fn new_unbuilt() -> Self {
        Self::with_builder(())
    }
}

impl<B: FnMut(&[u8]) -> Option<Item>> ChunkList<B> {
    pub fn new(build: B) -> Self {
        Self::with_builder(build)
    }

    pub fn push(&mut self, data: &[u8]) -> bool {
        self.trim_for_push();
        let Some(item) = (self.build)(data) else {
            return false;
        };
        self.push_item(item);
        true
    }
}

impl<B> ChunkList<B> {
    fn with_builder(build: B) -> Self {
        Self {
            build,
            chunks: VecDeque::new(),
            filling: Vec::new(),
            pinned: Vec::new(),
            count: 0,
            tail: 0,
            header_lines: 0,
        }
    }

    fn trim_for_push(&mut self) {
        if self.filling.is_empty()
            && self.tail != 0
            && let Some(first) = self.chunks.front()
            && self.count.saturating_sub(self.tail) >= first.items.len()
        {
            self.trim_front(first.items.len());
        }
    }

    pub(crate) fn push_built_item(&mut self, item: Item) {
        self.trim_for_push();
        self.push_item(item);
    }

    /// Publish a new representation without mutating chunks shared by readers.
    pub(crate) fn remap_items(&mut self, mut map: impl FnMut(&Item) -> Item) {
        self.pinned = self.pinned.iter().map(&mut map).collect();
        for chunk in &mut self.chunks {
            let items = chunk.items().iter().map(&mut map).collect();
            chunk.retire();
            *chunk = Arc::new(Chunk::new(items));
        }
        self.filling = self.filling.iter().map(map).collect();
    }

    fn push_item(&mut self, item: Item) {
        push_record(
            &mut self.chunks,
            &mut self.filling,
            &mut self.count,
            CHUNK_SIZE,
            item,
            |items| Arc::new(Chunk::new(items)),
        );
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn clear(&mut self) {
        for c in &self.chunks {
            c.retire();
        }
        self.chunks.clear();
        self.filling.clear();
        self.pinned.clear();
        self.count = 0;
    }

    fn trim_front(&mut self, n: usize) {
        let (count, pin) = after_trim(self.count, n, self.header_lines, self.pinned.len());
        self.count = count;
        self.pinned.extend(
            self.chunks
                .iter()
                .flat_map(|c| c.items())
                .chain(&self.filling)
                .take(pin)
                .map(Item::detached_copy),
        );
        let drain = trim_chunks(
            &mut self.chunks,
            n,
            |c| c.items.len(),
            |c| c.retire(),
            |c, n| {
                Arc::new(Chunk::new(
                    c.items[n..].iter().map(Item::uncached_copy).collect(),
                ))
            },
        );
        if drain != 0 {
            self.filling.drain(..drain);
        }
    }

    pub fn snapshot(&mut self, tail: usize) -> (ChunkSnapshot, bool) {
        self.pinned.truncate(self.header_lines);
        let drop = tail_drop(self.count, tail);
        self.trim_front(drop);
        let partial =
            (!self.filling.is_empty()).then(|| Arc::new(Chunk::new(self.filling.clone())));
        let chunks = self.chunks.iter().cloned().chain(partial).collect();
        (
            ChunkSnapshot {
                chunks,
                pinned: self.pinned.clone().into(),
            },
            drop != 0,
        )
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.pinned
            .iter()
            .chain(self.chunks.iter().flat_map(|c| c.items()))
            .chain(&self.filling)
    }
}

#[cfg(test)]
#[test]
fn ascii_runs_do_not_cross_gaps_or_arena_boundaries() {
    use sif_util::chars::TextArena;

    let a = TextArena::new(&[b'a'; 100]);
    let b = TextArena::new(&[b'b'; 100]);
    let mut items = Vec::new();
    for (arena, base) in [(&a, 0), (&a, 42), (&b, 66)] {
        for i in 0..12 {
            let start = base + i * 2;
            items.push(Item {
                text: arena.view(start..start + 1),
                ..Item::default()
            });
        }
    }
    assert!(Chunk::new(items).ascii_runs().is_empty());

    let bytes = [b'x'; 16 * 130 + 128];
    let arena = TextArena::new(&bytes);
    for (width, runs) in [(128, 1), (130, 0)] {
        let chunk = Chunk::new(
            (0..16)
                .map(|i| {
                    let start = 128 + i * width;
                    Item {
                        text: arena.view(start..start + width - 1),
                        ..Item::default()
                    }
                })
                .collect(),
        );
        assert_eq!(chunk.ascii_runs().len(), runs, "{width}");
    }
}
