use std::{collections::BTreeMap, fmt};

#[derive(Clone, Debug, Default)]
pub struct JavaHashSet(peersim_javacoll::JavaHashSet<i32>);

impl JavaHashSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, key: i32) -> bool {
        self.0.contains(&key)
    }

    pub fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.0.iter().copied()
    }

    pub fn to_vec(&self) -> Vec<i32> {
        let mut values = Vec::with_capacity(self.len());
        values.extend(self.iter());
        values
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn add(&mut self, key: i32) -> bool {
        self.0.insert(key)
    }

    pub fn remove(&mut self, key: i32) -> bool {
        self.0.remove(&key)
    }

    #[doc(hidden)]
    pub fn debug_structure(&self) -> String {
        self.0.debug_structure()
    }
}

/// A `Hashtable<Integer,Integer>` created with `new Hashtable<>()`. Iteration runs from the
/// highest bucket down, newest entry of a bucket first.
#[derive(Clone, Debug)]
pub struct JavaHashtable {
    entries: BTreeMap<i32, i32>,
    buckets: Vec<Vec<i32>>,
}

impl Default for JavaHashtable {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            buckets: vec![Vec::new(); 11],
        }
    }
}

impl JavaHashtable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn bucket(key: i32, capacity: usize) -> usize {
        (key & i32::MAX) as usize % capacity
    }

    pub fn get(&self, key: i32) -> Option<i32> {
        self.entries.get(&key).copied()
    }

    /// Returns the previous value.
    pub fn put(&mut self, key: i32, value: i32) -> Option<i32> {
        let previous = self.entries.insert(key, value);
        if previous.is_none() {
            let capacity = self.buckets.len();
            if self.entries.len() > capacity * 3 / 4 {
                let mut next = vec![Vec::new(); capacity * 2 + 1];
                for existing_key in self.keys() {
                    next[Self::bucket(existing_key, capacity * 2 + 1)].push(existing_key);
                }
                self.buckets = next;
            }
            let bucket = Self::bucket(key, self.buckets.len());
            self.buckets[bucket].push(key);
        }
        previous
    }

    pub fn iter(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.keys().map(|key| (key, self.entries[&key]))
    }

    pub fn keys(&self) -> impl Iterator<Item = i32> + '_ {
        self.buckets.iter().rev().flat_map(|keys| keys.iter().rev().copied())
    }

    pub fn values(&self) -> impl Iterator<Item = i32> + '_ {
        self.keys().map(|key| self.entries[&key])
    }
}

/// `Hashtable.toString()`: `{k=v, k=v}`.
impl fmt::Display for JavaHashtable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("{")?;
        for (n, (k, v)) in self.iter().enumerate() {
            if n > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{k}={v}")?;
        }
        f.write_str("}")
    }
}
