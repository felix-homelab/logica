//! The chunk cache: payloads and fine LODs, least recently used first out, within a byte budget
//! (`docs/architecture.md`, "Storage").
//!
//! The cache does no I/O. Inserting can push entries out; clean ones (already in the backing) are
//! dropped, dirty ones (not yet written) are set aside as leaving: still found, no longer counted
//! against the budget, until the store has appended them to the backing and says so
//! ([`ChunkCache::mark_clean`]). Once the backing could not be written ([`ChunkCache::hold_dirty`]),
//! dirty items are never pushed out again: they are the only copy, so the cache grows past its budget
//! rather than lose them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::chunk::Payload;
use super::lod::{CoarseLod, FineLod};

/// Which part of a chunk an entry holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Payload,
    FineLod,
    CoarseLod,
}

/// Identifies one cached item: a channel slot of the store, a chunk index and the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CacheKey {
    pub slot: u32,
    pub chunk: u64,
    pub part: Part,
}

/// A cached item. Readers keep the `Arc` while they use it.
#[derive(Clone, Debug)]
pub enum Cached {
    Payload(Arc<Payload>),
    FineLod(Arc<FineLod>),
    CoarseLod(Arc<CoarseLod>),
}

impl Cached {
    pub fn heap_bytes(&self) -> usize {
        match self {
            Cached::Payload(p) => p.heap_bytes(),
            Cached::FineLod(f) => f.heap_bytes(),
            Cached::CoarseLod(_) => std::mem::size_of::<CoarseLod>(),
        }
    }
}

#[derive(Debug)]
struct Entry {
    value: Cached,
    bytes: usize,
    tick: u64,
    dirty: bool,
}

/// Cache statistics, for tests, benchmarks and the status bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub budget: usize,
    /// Bytes held, with those on their way to the backing.
    pub used: usize,
    pub high_water: usize,
    pub entries: usize,
    pub evictions: u64,
}

#[derive(Debug)]
pub struct ChunkCache {
    budget: usize,
    used: usize,
    high_water: usize,
    evictions: u64,
    tick: u64,
    entries: HashMap<CacheKey, Entry>,
    /// Least recently used first.
    order: BTreeMap<u64, CacheKey>,
    /// Dirty items pushed out and not yet written, and the bytes they take.
    leaving: BTreeMap<CacheKey, Cached>,
    leaving_bytes: usize,
    /// Counts how often chunks were completed anew under keys that were in use before
    /// ([`ChunkCache::next_generation`]).
    generation: u32,
    /// Dirty items stay: the backing can no longer be written.
    hold: bool,
}

impl ChunkCache {
    pub fn new(budget: usize) -> Self {
        ChunkCache {
            budget,
            used: 0,
            high_water: 0,
            evictions: 0,
            tick: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
            leaving: BTreeMap::new(),
            leaving_bytes: 0,
            generation: 0,
            hold: false,
        }
    }

    /// From now on dirty items are never pushed out, only clean ones (the backing failed). Those
    /// that were leaving come back.
    pub fn hold_dirty(&mut self) {
        self.hold = true;
        self.leaving_bytes = 0;
        for (key, value) in std::mem::take(&mut self.leaving) {
            self.insert(key, value, true);
        }
    }

    /// Whether dirty items are held ([`ChunkCache::hold_dirty`]).
    pub fn holds_dirty(&self) -> bool {
        self.hold
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            budget: self.budget,
            used: self.used + self.leaving_bytes,
            high_water: self.high_water,
            entries: self.entries.len(),
            evictions: self.evictions,
        }
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Says that some keys stand for other data from now on (a channel was cut back).
    pub fn next_generation(&mut self) -> u32 {
        self.generation += 1;
        self.generation
    }

    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The item for `key`, marked as most recently used.
    pub fn get(&mut self, key: &CacheKey) -> Option<Cached> {
        let tick = self.next_tick();
        let Some(e) = self.entries.get_mut(key) else { return self.leaving.get(key).cloned() };
        self.order.remove(&e.tick);
        e.tick = tick;
        self.order.insert(tick, *key);
        Some(e.value.clone())
    }

    /// The item for `key`, which stays as recently used as it was.
    pub fn peek(&self, key: &CacheKey) -> Option<Cached> {
        self.entries.get(key).map(|e| &e.value).or_else(|| self.leaving.get(key)).cloned()
    }

    /// Adds or replaces an item. `dirty` means it is not in the backing yet. The item just inserted
    /// is never pushed out to stay within the budget, even if it alone is over it.
    pub fn insert(&mut self, key: CacheKey, value: Cached, dirty: bool) {
        self.remove(&key);
        let tick = self.next_tick();
        let bytes = value.heap_bytes();
        self.used += bytes;
        self.high_water = self.high_water.max(self.used + self.leaving_bytes);
        self.entries.insert(key, Entry { value, bytes, tick, dirty });
        self.order.insert(tick, key);

        self.evict(Some(key));
    }

    /// Adds an item read from the backing, unless another reader was faster.
    pub fn insert_read(&mut self, key: CacheKey, value: Cached) {
        if !self.entries.contains_key(&key) && !self.leaving.contains_key(&key) {
            self.insert(key, value, false);
        }
    }

    /// An item to append to the backing; it stays until [`ChunkCache::mark_clean`].
    pub fn next_leaving(&self) -> Option<(CacheKey, Cached)> {
        self.leaving.first_key_value().map(|(k, v)| (*k, v.clone()))
    }

    fn drop_leaving(&mut self, key: &CacheKey) {
        if let Some(item) = self.leaving.remove(key) {
            self.leaving_bytes -= item.heap_bytes();
        }
    }

    /// Pushes out least recently used items until the cache is within its budget, never `keep`
    /// (the item just inserted) and, while dirty items are held, never a dirty one.
    fn evict(&mut self, keep: Option<CacheKey>) {
        let mut from = 0u64;
        while self.used > self.budget {
            let Some((&tick, &victim)) = self.order.range(from..).next() else {
                break;
            };
            from = tick + 1;
            if Some(victim) == keep {
                // the newest item: everything older is gone or held
                break;
            }
            if self.hold && self.entries.get(&victim).is_some_and(|e| e.dirty) {
                continue;
            }
            self.order.remove(&tick);
            if let Some(e) = self.entries.remove(&victim) {
                self.used -= e.bytes;
                self.evictions += 1;
                if e.dirty {
                    self.leaving_bytes += e.bytes;
                    self.leaving.insert(victim, e.value);
                }
            }
        }
    }

    /// Removes an item, returning it with its dirty flag.
    pub fn remove(&mut self, key: &CacheKey) -> Option<(Cached, bool)> {
        let e = self.entries.remove(key)?;
        self.order.remove(&e.tick);
        self.used -= e.bytes;
        Some((e.value, e.dirty))
    }

    /// Keys of the items not yet in the backing, in key order (for saving).
    pub fn dirty_keys(&self) -> Vec<CacheKey> {
        let held = self.entries.iter().filter(|(_, e)| e.dirty).map(|(k, _)| k);
        let mut keys: Vec<CacheKey> = held.chain(self.leaving.keys()).copied().collect();
        keys.sort();
        keys
    }

    /// Records that an item has been written to the backing.
    pub fn mark_clean(&mut self, key: &CacheKey) {
        self.drop_leaving(key);
        if let Some(e) = self.entries.get_mut(key) {
            e.dirty = false;
        }
    }

    /// Changes the budget, pushing out what no longer fits.
    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.evict(None);
    }

    /// Removes every item whose key `drop` selects (the chunks of a channel that was cut back).
    pub fn remove_where(&mut self, mut drop: impl FnMut(&CacheKey) -> bool) {
        let all = self.entries.keys().chain(self.leaving.keys());
        let keys: Vec<CacheKey> = all.filter(|k| drop(k)).copied().collect();
        for k in keys {
            self.remove(&k);
            self.drop_leaving(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(chunk: u64) -> CacheKey {
        CacheKey { slot: 0, chunk, part: Part::Payload }
    }
    fn offsets(n: usize) -> Cached {
        Cached::Payload(Arc::new(Payload::Offsets(vec![0; n].into_boxed_slice())))
    }

    fn leaving(c: &ChunkCache) -> Vec<u64> {
        c.leaving.keys().map(|k| k.chunk).collect()
    }

    #[test]
    fn evicts_least_recently_used_and_sets_only_dirty_items_aside() {
        let mut c = ChunkCache::new(40);
        c.insert(key(0), offsets(4), true); // 16 bytes
        c.insert(key(1), offsets(4), false); // 32
        c.get(&key(0)); // 1 is now the oldest
        c.insert(key(2), offsets(4), true); // 48 > 40: 1 goes, clean
        assert!(c.next_leaving().is_none());
        assert!(c.get(&key(1)).is_none());
        c.insert(key(3), offsets(4), true); // 0 goes, dirty
        assert_eq!(leaving(&c), [0]);
        assert_eq!(c.stats().high_water, 48);
        assert_eq!(c.stats().evictions, 2);
        // it is found and counted until it is written
        assert!(c.get(&key(0)).is_some());
        assert_eq!(c.stats().used, 48);
        c.mark_clean(&key(0));
        assert!(c.get(&key(0)).is_none() && c.next_leaving().is_none());
        assert_eq!(c.stats().used, 32);
    }

    #[test]
    fn an_item_larger_than_the_budget_stays_until_the_next_insert() {
        let mut c = ChunkCache::new(8);
        c.insert(key(0), offsets(100), true);
        assert!(c.next_leaving().is_none());
        c.insert(key(1), offsets(1), false);
        assert_eq!(leaving(&c), [0]);
        c.mark_clean(&key(0));
        assert_eq!(c.stats().used, 4);
    }

    #[test]
    fn dirty_tracking_for_save() {
        let mut c = ChunkCache::new(1000);
        c.insert(key(2), offsets(1), true);
        c.insert(key(1), offsets(1), true);
        c.insert(key(0), offsets(1), false);
        assert_eq!(c.dirty_keys(), vec![key(1), key(2)]);
        c.mark_clean(&key(1));
        assert_eq!(c.dirty_keys(), vec![key(2)]);
        c.set_budget(0);
        assert_eq!(leaving(&c), [2]);
        assert_eq!(c.stats().entries, 0);
        assert_eq!(c.dirty_keys(), vec![key(2)], "one on its way is not written yet");
    }

    #[test]
    fn what_a_slower_reader_read_does_not_replace_an_item() {
        let mut c = ChunkCache::new(16);
        c.insert(key(0), offsets(4), true);
        c.insert_read(key(0), offsets(1));
        assert_eq!((c.dirty_keys(), c.stats().used), (vec![key(0)], 16));
        c.insert_read(key(1), offsets(4));
        c.insert_read(key(0), offsets(1));
        assert_eq!((leaving(&c), c.stats().used), (vec![0], 32));
    }

    #[test]
    fn leaving_items_come_back_when_the_backing_fails_and_go_with_their_chunks() {
        let mut c = ChunkCache::new(16);
        for k in 0..3 {
            c.insert(key(k), offsets(4), true);
        }
        assert_eq!(leaving(&c), [0, 1]);
        c.remove_where(|k| k.chunk == 0);
        assert_eq!((leaving(&c), c.stats().used), (vec![1], 32));
        c.hold_dirty();
        assert!(c.next_leaving().is_none());
        assert_eq!((c.dirty_keys(), c.stats().used), (vec![key(1), key(2)], 32));
    }

    #[test]
    fn replacing_an_item_keeps_the_byte_count_right() {
        let mut c = ChunkCache::new(1000);
        c.insert(key(0), offsets(10), true);
        c.insert(key(0), offsets(2), false);
        assert_eq!(c.stats().used, 8);
        assert_eq!(c.remove(&key(0)).map(|(_, d)| d), Some(false));
        assert_eq!(c.stats().used, 0);
    }

    #[test]
    fn held_dirty_items_are_never_pushed_out() {
        let mut c = ChunkCache::new(40);
        c.insert(key(0), offsets(4), true);
        c.insert(key(1), offsets(4), false);
        c.hold_dirty();
        assert!(c.holds_dirty());
        // 48 > 40: the clean item goes, the older dirty one stays
        c.insert(key(2), offsets(4), true);
        assert!(c.get(&key(1)).is_none());
        assert!(c.get(&key(0)).is_some());
        // over the budget with only dirty items: nothing is pushed out
        c.insert(key(3), offsets(4), true);
        assert_eq!(c.stats().entries, 3);
        assert_eq!(c.stats().used, 48);
        c.set_budget(0);
        assert!(c.next_leaving().is_none());
        assert_eq!(c.dirty_keys().len(), 3);
        c.remove_where(|k| k.chunk >= 2);
        assert_eq!(c.dirty_keys(), vec![key(0)]);
        assert_eq!(c.stats().used, 16);
    }
}
