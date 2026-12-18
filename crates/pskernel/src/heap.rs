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
    keys: Vec<i64>,
    payloads: Vec<T>,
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
            keys: Vec::with_capacity(size),
            payloads: Vec::with_capacity(size),
            capacity: size,
            pbits: pbits as u32,
            overflow_mask: !(i64::MAX >> pbits),
        })
    }

    pub fn size(&self) -> usize {
        self.keys.len()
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

        if self.keys.len() == self.capacity {
            assert!(self.capacity != 0, "Index 0 out of bounds for length 0");
            self.keys.reserve_exact(self.capacity);
            self.payloads.reserve_exact(self.capacity);
            self.capacity *= 2;
        }
        self.keys.push(key);
        self.payloads.push(payload);
        let mut pos = self.keys.len();
        while pos > 1 && self.keys[pos / 2 - 1] > key {
            self.swap(pos, pos / 2);
            pos /= 2;
        }
        Ok(())
    }

    /// Returns the time and payload of the first event.
    pub fn remove_first(&mut self) -> Option<(i64, T)> {
        if self.keys.is_empty() {
            return None;
        }
        let key = self.keys.swap_remove(0);
        let payload = self.payloads.swap_remove(0);
        self.min_heapify();
        Some((key >> self.pbits, payload))
    }

    fn min_heapify(&mut self) {
        let size = self.keys.len();
        if size == 0 {
            return;
        }
        let time = self.keys[0];
        let mut minindex = 1;
        loop {
            let index = minindex;
            let mut mintime = time;
            let l = index << 1;
            let r = l + 1;
            if l <= size && self.keys[l - 1] < mintime {
                minindex = l;
                mintime = self.keys[l - 1];
            }
            if r <= size && self.keys[r - 1] < mintime {
                minindex = r;
            }
            if minindex == index {
                break;
            }
            self.swap(minindex, index);
        }
    }

    fn swap(&mut self, i1: usize, i2: usize) {
        self.keys.swap(i1 - 1, i2 - 1);
        self.payloads.swap(i1 - 1, i2 - 1);
    }
}

/// Java `toString`: the raw keys in array order.
impl<T> fmt::Display for Heap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[Size: {} Times: ", self.keys.len())?;
        for key in &self.keys {
            write!(f, "{key},")?;
        }
        f.write_str("]")
    }
}
