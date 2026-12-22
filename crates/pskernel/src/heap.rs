//! `peersim.edsim.Heap`.

use std::fmt;

use crate::RandomSource;

pub const DEFAULT_PBITS: i32 = 8;
pub const DEFAULT_SIZE: usize = 65536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeapError {
    /// Java throws `IllegalParameterException(prefix + ".pbits", <this message>)`.
    IllegalPbits(i32),
    /// Java throws `IllegalArgumentException(<this message>)`.
    TimeOverflow(i64),
}

impl fmt::Display for HeapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeapError::IllegalPbits(_) => f.write_str("This parameter should be >= 8 or < 31"),
            HeapError::TimeOverflow(time) => write!(f, "Time overflow: time={time}"),
        }
    }
}

impl std::error::Error for HeapError {}

/// Binary min-heap over keys `(time << pbits) | priority`. Entries with equal keys come out
/// in an order fixed by the sift algorithm, which is the same as the original's.
#[derive(Debug, Clone)]
pub struct Heap<T> {
    entries: Vec<(i64, T)>,
    capacity: usize,
    pbits: u32,
    overflow_mask: i64,
}

impl<T> Default for Heap<T> {
    fn default() -> Self {
        Self::new(DEFAULT_PBITS, DEFAULT_SIZE).unwrap()
    }
}

pub fn validate_pbits(pbits: i32) -> Result<(), HeapError> {
    if !(8..31).contains(&pbits) {
        return Err(HeapError::IllegalPbits(pbits));
    }
    Ok(())
}

impl<T> Heap<T> {
    pub fn new(pbits: i32, size: usize) -> Result<Self, HeapError> {
        validate_pbits(pbits)?;
        Ok(Heap {
            entries: Vec::with_capacity(size),
            capacity: size,
            pbits: pbits as u32,
            overflow_mask: !(i64::MAX >> pbits),
        })
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    pub fn payloads(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|(_, payload)| payload)
    }

    pub fn pbits(&self) -> u32 {
        self.pbits
    }

    pub fn max_time(&self) -> i64 {
        i64::MAX >> self.pbits
    }

    pub fn max_priority(&self) -> i64 {
        (1 << self.pbits) - 1
    }

    /// The 4-argument Java `add`: draws the priority as `nextInt(1 << pbits)`. Like the
    /// original, the draw happens before the overflow check, so it is consumed even on error.
    pub fn add<R: RandomSource + ?Sized>(
        &mut self,
        time: i64,
        payload: T,
        rng: &mut R,
    ) -> Result<(), HeapError> {
        let priority = rng.next_int(1 << self.pbits);
        self.add_with_priority(time, payload, i64::from(priority))
    }

    /// The 5-argument Java `add`. The priority is not range checked (neither is it in the
    /// original): bits above `pbits` are or-ed into the time.
    pub fn add_with_priority(
        &mut self,
        time: i64,
        payload: T,
        priority: i64,
    ) -> Result<(), HeapError> {
        if time & self.overflow_mask != 0 {
            return Err(HeapError::TimeOverflow(time));
        }
        let key = (time << self.pbits) | priority;

        if self.entries.len() == self.capacity {
            assert!(self.capacity != 0, "Index 0 out of bounds for length 0");
            self.entries.reserve_exact(self.capacity);
            self.capacity *= 2;
        }
        let mut position = self.entries.len();
        self.entries.push((key, payload));
        while position != 0 {
            let parent = (position - 1) / 2;
            if self.entries[parent].0 <= key {
                break;
            }
            self.entries.swap(position, parent);
            position = parent;
        }
        Ok(())
    }

    /// Returns the time and payload of the first event.
    pub fn remove_first(&mut self) -> Option<(i64, T)> {
        if self.entries.is_empty() {
            return None;
        }
        let (key, payload) = self.entries.swap_remove(0);
        let mut parent = 0;
        while parent < self.entries.len() / 2 {
            let left = parent * 2 + 1;
            let child = match self.entries.get(left + 1) {
                Some(right) if right.0 < self.entries[left].0 => left + 1,
                _ => left,
            };
            if self.entries[parent].0 <= self.entries[child].0 {
                break;
            }
            self.entries.swap(parent, child);
            parent = child;
        }
        Some((key >> self.pbits, payload))
    }
}

/// Java `toString`: the raw keys in array order.
impl<T> fmt::Display for Heap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[Size: {} Times: ", self.entries.len())?;
        for (key, _) in &self.entries {
            write!(f, "{key},")?;
        }
        f.write_str("]")
    }
}
