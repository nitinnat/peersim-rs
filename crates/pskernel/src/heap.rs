//! `peersim.edsim.Heap`.

mod sift;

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
///
/// Positions count from 1, so the children of `i` are `pairs[i]` and share a cache line.
#[derive(Debug, Clone)]
pub struct Heap<T> {
    pairs: Vec<Pair<T>>,
    len: usize,
    /// The original doubles its arrays when they are full, which cannot grow an empty one.
    can_grow: bool,
    pbits: u32,
    overflow_mask: i64,
}

#[derive(Debug, Clone)]
#[repr(align(64))]
struct Pair<T>([Entry<T>; 2]);

#[derive(Debug, Clone)]
struct Entry<T> {
    key: i64,
    /// `None` outside `1..=len`.
    payload: Option<T>,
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
            pairs: Vec::with_capacity(size / 2 + 1),
            len: 0,
            can_grow: size != 0,
            pbits: pbits as u32,
            overflow_mask: !(i64::MAX >> pbits),
        })
    }

    pub fn size(&self) -> usize {
        self.len
    }

    /// The payload that [`remove_first`](Self::remove_first) would return.
    #[inline]
    pub fn first(&self) -> Option<&T> {
        self.pairs.first()?.0[1].payload.as_ref()
    }

    /// In array order.
    pub fn payloads(&self) -> impl Iterator<Item = &T> {
        self.entries().filter_map(|entry| entry.payload.as_ref())
    }

    /// Removes all events, each with its time and priority, in array order.
    pub fn drain(&mut self) -> impl Iterator<Item = (i64, i64, T)> + '_ {
        let (pbits, mask) = (self.pbits, self.max_priority());
        let len = std::mem::take(&mut self.len);
        let places = self.pairs.iter_mut().flat_map(|pair| &mut pair.0);
        places.skip(1).take(len).filter_map(move |entry| {
            Some((entry.key >> pbits, entry.key & mask, entry.payload.take()?))
        })
    }

    fn entries(&self) -> impl Iterator<Item = &Entry<T>> {
        let places = self.pairs.iter().flat_map(|pair| &pair.0);
        places.skip(1).take(self.len)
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

        assert!(self.can_grow, "Index 0 out of bounds for length 0");
        let last = self.len + 1;
        if last / 2 >= self.pairs.len() {
            let vacant = || Entry {
                key: 0,
                payload: None,
            };
            self.pairs
                .resize_with(last / 2 + 1, || Pair([vacant(), vacant()]));
        }
        let entry = Entry {
            key,
            payload: Some(payload),
        };
        sift::insert(&mut self.pairs, last, entry);
        self.len = last;
        Ok(())
    }

    /// Returns the time and payload of the first event.
    pub fn remove_first(&mut self) -> Option<(i64, T)> {
        if self.len == 0 {
            return None;
        }
        let last = &mut self.pairs[self.len / 2].0[self.len % 2];
        let last = Entry {
            key: last.key,
            payload: last.payload.take(),
        };
        self.len -= 1;
        let first = if self.len == 0 {
            last
        } else {
            sift::replace_first(&mut self.pairs, self.len, last)
        };
        Some((first.key >> self.pbits, first.payload?))
    }
}

/// Java `toString`: the raw keys in array order.
impl<T> fmt::Display for Heap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[Size: {} Times: ", self.len)?;
        for entry in self.entries() {
            write!(f, "{},", entry.key)?;
        }
        f.write_str("]")
    }
}
