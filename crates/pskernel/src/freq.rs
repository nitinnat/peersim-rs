//! `peersim.util.IncrementalFreq`.

use std::fmt;

/// Strict `remove` found `other` larger somewhere. As in the original, elements above the
/// offending index have already been subtracted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotSmaller;

#[derive(Debug, Clone)]
pub struct IncrementalFreq {
    n: i32,
    freq: Vec<i32>,
    /// Java field `N`: `maxvalue + 1`; values at or above it are ignored if it is positive.
    capacity: i32,
}

impl Default for IncrementalFreq {
    fn default() -> Self {
        Self::new(-1)
    }
}

impl IncrementalFreq {
    pub fn new(maxvalue: i32) -> Self {
        IncrementalFreq {
            n: 0,
            freq: Vec::new(),
            capacity: maxvalue.wrapping_add(1),
        }
    }

    /// Keeps the length of the counter array (visible through [`Self::all`]) unless no
    /// maximum was set.
    pub fn reset(&mut self) {
        if self.capacity == 0 {
            self.freq = Vec::new();
        } else {
            self.freq.fill(0);
        }
        self.n = 0;
    }

    pub fn add(&mut self, i: i32) {
        self.add_n(i, 1);
    }

    /// Java `add(i, k)`.
    pub fn add_n(&mut self, i: i32, k: i32) {
        if (self.capacity > 0 && i >= self.capacity) || i < 0 || k <= 0 {
            return;
        }
        self.n = self.n.wrapping_add(k);
        let i = i as usize;
        if i >= self.freq.len() {
            self.freq.resize(i + 1, 0);
        }
        self.freq[i] = self.freq[i].wrapping_add(k);
    }

    pub fn n(&self) -> i32 {
        self.n
    }

    pub fn freq(&self, i: i32) -> i32 {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.freq.get(i))
            .copied()
            .unwrap_or(0)
    }

    pub fn remove(&mut self, other: &IncrementalFreq, strict: bool) -> Result<(), NotSmaller> {
        if strict
            && other.freq[self.freq.len().min(other.freq.len())..]
                .iter()
                .any(|&f| f != 0)
        {
            return Err(NotSmaller);
        }
        for i in (0..other.freq.len().min(self.freq.len())).rev() {
            if strict && self.freq[i] < other.freq[i] {
                return Err(NotSmaller);
            }
            let remove = other.freq[i].min(self.freq[i]);
            self.n = self.n.wrapping_sub(remove);
            self.freq[i] -= remove;
        }
        Ok(())
    }

    /// The `(value, occurrences)` rows of Java `printAll`.
    pub fn all(&self) -> impl DoubleEndedIterator<Item = (usize, i32)> + '_ {
        self.freq.iter().copied().enumerate()
    }

    /// The `(value, occurrences)` rows of Java `print`.
    pub fn nonzero(&self) -> impl DoubleEndedIterator<Item = (usize, i32)> + '_ {
        self.all().filter(|&(_, f)| f != 0)
    }

    pub fn to_arithmetic_expression(&self) -> String {
        let terms: Vec<String> = self
            .nonzero()
            .rev()
            .map(|(i, f)| format!("{f}*{i}"))
            .collect();
        if terms.is_empty() {
            "(empty)".to_owned()
        } else {
            terms.join("+")
        }
    }

    /// Java `hashCode`.
    pub fn hash_code(&self) -> i32 {
        self.all().fold(0i32, |sum, (i, f)| {
            sum.wrapping_add(f.wrapping_mul(i as i32))
        })
    }
}

/// Java `toString`.
impl fmt::Display for IncrementalFreq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.nonzero()
            .try_for_each(|(i, count)| write!(f, " ({i},{count})"))
    }
}

/// Java `equals`: same occurrences for every value, whatever the array lengths.
impl PartialEq for IncrementalFreq {
    fn eq(&self, other: &Self) -> bool {
        let (short, long) = if self.freq.len() <= other.freq.len() {
            (self, other)
        } else {
            (other, self)
        };
        short.freq[..] == long.freq[..short.freq.len()]
            && long.freq[short.freq.len()..].iter().all(|&f| f == 0)
    }
}
