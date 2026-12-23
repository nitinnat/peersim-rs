//! Moves entries up and down the array. The only `unsafe` code of the heap: entries are copied
//! into a hole instead of swapped, and positions are not checked again at each step.

use super::{Entry, Pair};
use std::hint::select_unpredictable;
use std::mem::ManuallyDrop;
use std::ptr;

/// In a heap this small the caches hold most of what a removal reads, so a mispredicted
/// branch costs more than waiting for a comparison. In a larger one predicting the branch
/// lets the loads of the next levels start early.
const SMALL: usize = 1 << 13;

/// Puts `entry` at `last`, which must be vacant, and lets it rise.
#[inline]
pub(super) fn insert<T>(pairs: &mut [Pair<T>], last: usize, entry: Entry<T>) {
    let (mut hole, vacant) = Hole::new(pairs, last, last, entry);
    debug_assert!(vacant.payload.is_none());
    // SAFETY: `parent` is above the hole, so it is in 1..=last.
    unsafe {
        while hole.position > 1 {
            let parent = hole.position / 2;
            if hole.key_at(parent) <= hole.entry.key {
                break;
            }
            hole.fill_from(parent);
        }
    }
}

/// Takes the root of a heap that ends at `last` and lets `entry` sink from there.
#[inline]
pub(super) fn replace_first<T>(pairs: &mut [Pair<T>], last: usize, entry: Entry<T>) -> Entry<T> {
    let (mut hole, first) = Hole::new(pairs, last, 1, entry);
    let key = hole.entry.key;
    // SAFETY: a child is only used if it is at most `last`, and is below the hole. A parent
    // is above it.
    unsafe {
        if last < SMALL {
            // Go down to a leaf without looking at `key`, then back up. This finds the same
            // place, because the keys on the path never decrease.
            while 2 * hole.position < last {
                let left = 2 * hole.position;
                let right_first = hole.key_at(left + 1) < hole.key_at(left);
                hole.fill_from(select_unpredictable(right_first, left + 1, left));
            }
            if 2 * hole.position == last {
                hole.fill_from(last);
            }
            while hole.position > 1 {
                let parent = hole.position / 2;
                if hole.key_at(parent) < key {
                    break;
                }
                hole.fill_from(parent);
            }
        } else {
            while 2 * hole.position <= last {
                let left = 2 * hole.position;
                let left_key = hole.key_at(left);
                // One arm per child, or the compiler replaces the branch.
                if left < last && hole.key_at(left + 1) < left_key {
                    if key <= hole.key_at(left + 1) {
                        break;
                    }
                    hole.fill_from(left + 1);
                } else {
                    if key <= left_key {
                        break;
                    }
                    hole.fill_from(left);
                }
            }
        }
    }
    first
}

/// A place in the array for `entry`, whose final position is still being searched.
///
/// Every position in 1..=last is within `pairs`. The bits at `position` are a stale copy of
/// an entry that is somewhere else: they are never used, and dropping the hole overwrites them
/// with `entry`, so that the array owns each of its entries exactly once again.
struct Hole<'a, T> {
    pairs: &'a mut [Pair<T>],
    last: usize,
    position: usize,
    entry: ManuallyDrop<Entry<T>>,
}

impl<'a, T> Hole<'a, T> {
    /// Also returns the entry that was at `position`.
    #[inline(always)]
    fn new(
        pairs: &'a mut [Pair<T>],
        last: usize,
        position: usize,
        entry: Entry<T>,
    ) -> (Self, Entry<T>) {
        assert!((1..=last).contains(&position) && last / 2 < pairs.len());
        let hole = Hole {
            pairs,
            last,
            position,
            entry: ManuallyDrop::new(entry),
        };
        // SAFETY: the position was checked, and the bits left behind are stale from here on.
        let old = unsafe { ptr::read(hole.at(position)) };
        (hole, old)
    }

    /// # Safety
    /// `position` must be in 1..=last.
    #[inline(always)]
    unsafe fn at(&self, position: usize) -> &Entry<T> {
        debug_assert!((1..=self.last).contains(&position));
        &self.pairs.get_unchecked(position / 2).0[position % 2]
    }

    /// # Safety
    /// `position` must be in 1..=last.
    #[inline(always)]
    unsafe fn key_at(&self, position: usize) -> i64 {
        self.at(position).key
    }

    /// Moves the entry at `from` into the hole, which is at `from` afterwards.
    ///
    /// # Safety
    /// `from` must be in 1..=last and not be the hole.
    #[inline(always)]
    unsafe fn fill_from(&mut self, from: usize) {
        debug_assert_ne!(from, self.position);
        let entry = ptr::read(self.at(from));
        self.write(entry);
        self.position = from;
    }

    /// # Safety
    /// The bits at `position` must be stale.
    #[inline(always)]
    unsafe fn write(&mut self, entry: Entry<T>) {
        let position = self.position;
        ptr::write(
            &mut self.pairs.get_unchecked_mut(position / 2).0[position % 2],
            entry,
        );
    }
}

impl<T> Drop for Hole<'_, T> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: `entry` is taken only here, and the bits in the hole are stale.
        unsafe {
            let entry = ManuallyDrop::take(&mut self.entry);
            self.write(entry);
        }
    }
}
