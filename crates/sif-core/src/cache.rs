use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use crate::chunklist::{CHUNK_SIZE, Chunk};

pub type ChunkBitmap = [u64; CHUNK_SIZE.div_ceil(64)];
type Queries = HashMap<Vec<u8>, ChunkBitmap>;

#[derive(Default, Debug)]
pub struct ChunkCache {
    entries: Mutex<HashMap<usize, (Weak<Chunk>, Queries)>>,
}

impl ChunkCache {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }

    pub fn prune(&self) {
        self.entries
            .lock()
            .unwrap()
            .retain(|_, (chunk, _)| chunk.upgrade().is_some_and(|c| !c.is_retired()));
    }

    pub fn retire(&self, chunk: &Arc<Chunk>) {
        chunk.retire();
        self.entries
            .lock()
            .unwrap()
            .remove(&(Arc::as_ptr(chunk) as usize));
    }

    pub fn add(&self, chunk: &Arc<Chunk>, key: &str, bitmap: ChunkBitmap, count: usize) {
        if key.is_empty() || !chunk.is_full() || count > CHUNK_SIZE / 2 {
            return;
        }
        let mut entries = self.entries.lock().unwrap();
        if chunk.is_retired() {
            return;
        }
        let (_, queries) = entries
            .entry(Arc::as_ptr(chunk) as usize)
            .or_insert_with(|| (Arc::downgrade(chunk), Queries::new()));
        queries.insert(key.as_bytes().into(), bitmap);
    }

    fn read(
        &self,
        chunk: &Arc<Chunk>,
        key: &str,
        f: impl FnOnce(&Queries, &[u8]) -> Option<ChunkBitmap>,
    ) -> Option<ChunkBitmap> {
        if key.is_empty() || !chunk.is_full() || chunk.is_retired() {
            return None;
        }
        let entries = self.entries.lock().unwrap();
        let (_, queries) = entries.get(&(Arc::as_ptr(chunk) as usize))?;
        f(queries, key.as_bytes())
    }

    pub fn lookup(&self, chunk: &Arc<Chunk>, key: &str) -> Option<ChunkBitmap> {
        self.read(chunk, key, |q, k| q.get(k).copied())
    }

    pub fn search(&self, chunk: &Arc<Chunk>, key: &str) -> Option<ChunkBitmap> {
        self.read(chunk, key, |q, k| {
            (1..k.len()).find_map(|i| q.get(&k[..k.len() - i]).or_else(|| q.get(&k[i..])).copied())
        })
    }
}
