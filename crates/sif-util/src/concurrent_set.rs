use std::collections::HashSet;
use std::hash::Hash;
use std::sync::RwLock;

/// A thread-safe set whose enumeration holds a shared lock.
pub struct ConcurrentSet<T> {
    items: RwLock<HashSet<T>>,
}

impl<T> Default for ConcurrentSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ConcurrentSet<T> {
    pub fn new() -> Self {
        Self {
            items: RwLock::new(HashSet::new()),
        }
    }
}

impl<T: Eq + Hash> ConcurrentSet<T> {
    pub fn add(&self, item: T) {
        self.items.write().unwrap().insert(item);
    }

    pub fn remove(&self, item: &T) {
        self.items.write().unwrap().remove(item);
    }

    pub fn for_each(&self, mut callback: impl FnMut(&T)) {
        for item in self.items.read().unwrap().iter() {
            callback(item);
        }
    }
}
