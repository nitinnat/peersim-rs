//! `peersim.edsim.Heap`.

use std::fmt;
use std::hint::select_unpredictable;

use crate::prefetch::prefetch;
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

/// From this length on the caches do not hold what a removal reads. Predicting the way down then
/// saves time, because the loads of the next levels start before the comparisons are done.
///
/// A simulation that runs alone gains from it only at about four times this length. In a sweep,
/// one simulation per core shares the caches, so it pays off sooner.
const LARGE: usize = 1 << 18;

/// Binary min-heap over keys `(time << pbits) | priority`. Entries with equal keys come out
/// in an order that depends on where every other entry is, so the array is always the same as
/// the original's.
///
/// Positions count from 1, so that the children of `i` are at `2 * i` and the descendants three
/// levels below it at `8 * i` to `8 * i + 7`.
#[derive(Debug, Clone)]
pub struct Heap<T> {
    keys: Vec<i64>,
    /// Where in `payloads` the payload of each entry is. After the entries come the vacant places.
    places: Vec<u32>,
    payloads: Vec<Option<T>>,
    len: usize,
    /// The original doubles its arrays when they are full, which cannot grow an empty one.
    can_grow: bool,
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
        let mut keys = Vec::with_capacity(size + 1);
        keys.push(0);
        let mut places = Vec::with_capacity(size + 1);
        places.push(0);
        Ok(Heap {
            keys,
            places,
            payloads: Vec::with_capacity(size),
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
        self.payloads().next()
    }

    /// In array order.
    pub fn payloads(&self) -> impl Iterator<Item = &T> {
        let places = &self.places[1..=self.len];
        places.iter().filter_map(|&place| self.payloads[place as usize].as_ref())
    }

    /// Removes all events, each with its time and priority, in array order.
    pub fn drain(&mut self) -> impl Iterator<Item = (i64, i64, T)> + '_ {
        let (pbits, mask) = (self.pbits, self.max_priority());
        let entries = 1..=std::mem::take(&mut self.len);
        entries.filter_map(move |i| {
            let payload = self.payloads[self.places[i] as usize].take()?;
            Some((self.keys[i] >> pbits, self.keys[i] & mask, payload))
        })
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
        if last == self.keys.len() {
            self.places.push(u32::try_from(self.payloads.len()).unwrap());
            self.keys.push(0);
            self.payloads.push(None);
        }
        self.len = last;
        let place = self.places[last];
        self.payloads[place as usize] = Some(payload);
        let (keys, places) = (&mut self.keys[..=last], &mut self.places[..=last]);
        rise(keys, places, last, (key, place), i64::gt);
        Ok(())
    }

    /// Returns the time and payload of the first event.
    #[inline(always)]
    pub fn remove_first(&mut self) -> Option<(i64, T)> {
        let last = self.len;
        if last == 0 {
            return None;
        }
        let first = self.keys[1];
        let place = self.places[1];
        let payload = self.payloads[place as usize].take();
        self.len -= 1;
        if self.len > 0 {
            let entry = (self.keys[last], self.places[last]);
            replace_first(&mut self.keys[..last], &mut self.places[..last], entry);
            // the payload of the next event, unless an earlier one is added before its removal, and
            // those that may follow it
            for &next in &self.places[1..last.min(4)] {
                prefetch(&self.payloads, next as usize);
            }
        }
        self.places[last] = place;
        Some((first >> self.pbits, payload?))
    }
}

/// Puts an entry into the hole after moving down the ancestors for which `moves(ancestor, key)`.
#[inline(always)]
fn rise(
    keys: &mut [i64],
    places: &mut [u32],
    mut hole: usize,
    (key, place): (i64, u32),
    moves: impl Fn(&i64, &i64) -> bool,
) {
    while hole > 1 && moves(&keys[hole / 2], &key) {
        fill(keys, places, hole, hole / 2);
        hole /= 2;
    }
    keys[hole] = key;
    places[hole] = place;
}

/// Overwrites the root with an entry and lets it sink.
#[inline]
fn replace_first(keys: &mut [i64], places: &mut [u32], entry: (i64, u32)) {
    if keys.len() < LARGE {
        sink_to_leaf(keys, places, entry);
    } else {
        sink(keys, places, entry);
    }
}

/// Goes down to a leaf without a look at the entry, which then rises from there. That finds the
/// same place as [`sink`], because the keys on the path never decrease.
///
/// The way down is computed and not predicted. Three levels at a time take little longer than
/// one, because only the last choices depend on the levels above.
#[inline]
fn sink_to_leaf(keys: &mut [i64], places: &mut [u32], entry: (i64, u32)) {
    let last = keys.len() - 1;
    let mut hole = 1;
    while 8 * hole + 7 <= last {
        let level = |width: usize| &keys[width * hole..][..width];
        let goes_right = |level: &[i64], left: usize| level[left + 1] < level[left];
        let (children, middle, low) = (level(2), level(4), level(8));
        let [a, b, c, d] = [0, 2, 4, 6].map(|left| left + usize::from(goes_right(low, left)));
        let ab = select_unpredictable(goes_right(middle, 0), b, a);
        let cd = select_unpredictable(goes_right(middle, 2), d, c);
        let next = 8 * hole + select_unpredictable(goes_right(children, 0), cd, ab);
        fill(keys, places, hole, next / 4);
        fill(keys, places, next / 4, next / 2);
        fill(keys, places, next / 2, next);
        hole = next;
    }
    while 2 * hole < last {
        let left = 2 * hole;
        let child = left + usize::from(keys[left + 1] < keys[left]);
        fill(keys, places, hole, child);
        hole = child;
    }
    if 2 * hole == last {
        fill(keys, places, hole, last);
        hole = last;
    }
    rise(keys, places, hole, entry, i64::ge);
}

/// The loop of the original. One arm per child, or the compiler replaces the branch.
#[inline(never)]
fn sink(keys: &mut [i64], places: &mut [u32], (key, place): (i64, u32)) {
    let mut hole = 1;
    let last = keys.len() - 1;
    while 2 * hole <= last {
        let left = 2 * hole;
        if left < last && keys[left + 1] < keys[left] {
            if key <= keys[left + 1] {
                break;
            }
            fill(keys, places, hole, left + 1);
            hole = left + 1;
        } else {
            if key <= keys[left] {
                break;
            }
            fill(keys, places, hole, left);
            hole = left;
        }
    }
    keys[hole] = key;
    places[hole] = place;
}

#[inline(always)]
fn fill(keys: &mut [i64], places: &mut [u32], hole: usize, from: usize) {
    keys[hole] = keys[from];
    places[hole] = places[from];
}

/// Java `toString`: the raw keys in array order.
impl<T> fmt::Display for Heap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[Size: {} Times: ", self.len)?;
        for key in &self.keys[1..=self.len] {
            write!(f, "{key},")?;
        }
        f.write_str("]")
    }
}
