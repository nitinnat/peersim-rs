use std::fmt;

use crate::JavaHash;

type Entry<K, V> = (i32, K, V);

/// Key/value storage with a separate index for Java's enumeration order.
pub struct JavaHashtable<K, V> {
    entries: Vec<Option<Entry<K, V>>>,
    vacant: Vec<usize>,
    buckets: Vec<Vec<usize>>,
    len: usize,
}

impl<K: JavaHash, V> Default for JavaHashtable<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: JavaHash, V> JavaHashtable<K, V> {
    pub fn new() -> Self {
        Self::with_capacity(11)
    }

    pub fn with_capacity(initial_capacity: usize) -> Self {
        Self {
            entries: Vec::new(),
            vacant: Vec::new(),
            buckets: vec![Vec::new(); initial_capacity.max(1)],
            len: 0,
        }
    }

    fn bucket(hash: i32, capacity: usize) -> usize {
        (hash & i32::MAX) as usize % capacity
    }

    fn ordered_ids(&self) -> impl Iterator<Item = usize> + '_ {
        self.buckets.iter().rev().flat_map(|ids| ids.iter().rev().copied())
    }

    fn entry(&self, id: usize) -> &Entry<K, V> {
        self.entries[id].as_ref().unwrap()
    }

    fn position(&self, key: &K) -> Option<(usize, usize)> {
        let hash = key.java_hash();
        let bucket = Self::bucket(hash, self.buckets.len());
        let offset = self.buckets[bucket].iter().position(|&id| {
            let (stored_hash, stored_key, _) = self.entry(id);
            *stored_hash == hash && stored_key == key
        })?;
        Some((bucket, offset))
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some((bucket, offset)) = self.position(&key) {
            let id = self.buckets[bucket][offset];
            return Some(std::mem::replace(&mut self.entries[id].as_mut().unwrap().2, value));
        }

        let capacity = self.buckets.len();
        if self.len >= capacity * 3 / 4 {
            let capacity = capacity * 2 + 1;
            let mut next = vec![Vec::new(); capacity];
            for id in self.ordered_ids() {
                next[Self::bucket(self.entry(id).0, capacity)].push(id);
            }
            self.buckets = next;
        }

        let hash = key.java_hash();
        let id = if let Some(id) = self.vacant.pop() {
            self.entries[id] = Some((hash, key, value));
            id
        } else {
            self.entries.push(Some((hash, key, value)));
            self.entries.len() - 1
        };
        let bucket = Self::bucket(hash, self.buckets.len());
        self.buckets[bucket].push(id);
        self.len += 1;
        None
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let (bucket, offset) = self.position(key)?;
        Some(&self.entry(self.buckets[bucket][offset]).2)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.position(key).is_some()
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (bucket, offset) = self.position(key)?;
        let id = self.buckets[bucket].remove(offset);
        self.len -= 1;
        self.vacant.push(id);
        Some(self.entries[id].take().unwrap().2)
    }

    pub fn clear(&mut self) {
        self.buckets.iter_mut().for_each(Vec::clear);
        self.entries.clear();
        self.vacant.clear();
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.ordered_ids().map(|id| {
            let (_, key, value) = self.entry(id);
            (key, value)
        })
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    pub fn into_keys(self) -> impl Iterator<Item = K> {
        let mut entries = self.entries;
        self.buckets
            .into_iter()
            .rev()
            .flat_map(|bucket| bucket.into_iter().rev())
            .map(move |id| entries[id].take().unwrap().1)
    }
}

impl<K: JavaHash + fmt::Display, V: fmt::Display> fmt::Display for JavaHashtable<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        crate::hashmap::fmt_entries(f, self.iter())
    }
}
