use std::ops::Deref;

use crate::{chunklist::Chunk, item::Item};

pub type Offset = [i32; 2];

/// A rank contains only coordinates into the merger's snapshot and its sort key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RankedItem {
    pub chunk: u32,
    pub item: u32,
    pub points: [u16; 4],
}

const _: () = assert!(size_of::<RankedItem>() == 16);

impl RankedItem {
    pub fn resolve(self, chunks: &[std::sync::Arc<Chunk>]) -> ItemRef<'_> {
        ItemRef { item: &chunks[self.chunk as usize].items()[self.item as usize], rank: self }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ItemRef<'a> {
    pub item: &'a Item,
    pub rank: RankedItem,
}

impl Deref for ItemRef<'_> {
    type Target = Item;

    fn deref(&self) -> &Self::Target { self.item }
}
