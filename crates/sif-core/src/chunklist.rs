use std::sync::Arc;

use crate::item::Item;

pub const CHUNK_SIZE: usize = 1024;
pub type Chunks = Arc<[Arc<Chunk>]>;

#[derive(Debug, Default)]
pub struct Chunk {
    items: Vec<Item>,
}

impl Chunk {
    pub fn new(items: Vec<Item>) -> Self {
        assert!(items.len() <= CHUNK_SIZE);
        Self { items }
    }

    pub fn items(&self) -> &[Item] { &self.items }

    pub fn is_full(&self) -> bool { self.items.len() == CHUNK_SIZE }

    pub fn last_index(&self, fallback: i32) -> i32 {
        self.items.last().map_or(fallback, |item| item.index().wrapping_add(1))
    }
}

pub fn count_items(chunks: &[Arc<Chunk>]) -> usize {
    chunks.iter().map(|chunk| chunk.items.len()).sum()
}
