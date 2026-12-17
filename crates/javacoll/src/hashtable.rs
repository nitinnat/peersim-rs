use std::fmt;

use crate::JavaHash;

/// `java.util.Hashtable`: prime-sized table, new entries at the head of their chain,
/// enumeration from the last bucket to the first.
pub struct JavaHashtable<K, V> {
    /// Each chain is stored head first.
    table: Vec<Vec<(i32, K, V)>>,
    len: usize,
    threshold: usize,
}

impl<K: JavaHash, V> Default for JavaHashtable<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: JavaHash, V> JavaHashtable<K, V> {
    /// `new Hashtable()`.
    pub fn new() -> Self {
        Self::with_capacity(11)
    }

    /// `new Hashtable(initialCapacity)`.
    pub fn with_capacity(initial_capacity: usize) -> Self {
        let capacity = initial_capacity.max(1);
        Self { table: (0..capacity).map(|_| Vec::new()).collect(), len: 0, threshold: capacity * 3 / 4 }
    }

    fn index(&self, hash: i32) -> usize {
        (hash & 0x7fff_ffff) as usize % self.table.len()
    }

    fn position(&self, key: &K) -> Option<(usize, usize)> {
        let hash = key.java_hash();
        let index = self.index(hash);
        let at = self.table[index].iter().position(|(h, k, _)| *h == hash && k == key)?;
        Some((index, at))
    }

    /// `put`: returns the previous value.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some((index, at)) = self.position(&key) {
            return Some(std::mem::replace(&mut self.table[index][at].2, value));
        }
        if self.len >= self.threshold {
            self.rehash();
        }
        let hash = key.java_hash();
        let index = self.index(hash);
        self.table[index].insert(0, (hash, key, value));
        self.len += 1;
        None
    }

    fn rehash(&mut self) {
        let capacity = self.table.len() * 2 + 1;
        let old = std::mem::replace(&mut self.table, (0..capacity).map(|_| Vec::new()).collect());
        self.threshold = capacity * 3 / 4;
        for entry in old.into_iter().rev().flatten() {
            let index = self.index(entry.0);
            self.table[index].insert(0, entry);
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.position(key).map(|(index, at)| &self.table[index][at].2)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.position(key).is_some()
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (index, at) = self.position(key)?;
        self.len -= 1;
        Some(self.table[index].remove(at).2)
    }

    /// `clear`: the table keeps its size.
    pub fn clear(&mut self) {
        self.table.iter_mut().for_each(Vec::clear);
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The order of `keys()`, `elements()`, `entrySet()` and `toString()`.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.table.iter().rev().flatten().map(|(_, k, v)| (k, v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
}

impl<K: JavaHash + fmt::Display, V: fmt::Display> fmt::Display for JavaHashtable<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        crate::hashmap::fmt_entries(f, self.iter())
    }
}
