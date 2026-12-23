//! Compares the heap with a direct transcription of the original's sift loops, which swap.

use peersim_kernel::heap::{Heap, HeapError};
use std::fmt::Write;
use std::rc::Rc;

struct Reference {
    entries: Vec<(i64, u32)>,
    pbits: u32,
}

impl Reference {
    fn add(&mut self, time: i64, payload: u32, priority: i64) {
        let key = (time << self.pbits) | priority;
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
    }

    fn remove_first(&mut self) -> Option<(i64, u32)> {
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

    fn keys(&self) -> String {
        let mut text = format!("[Size: {} Times: ", self.entries.len());
        for (key, _) in &self.entries {
            write!(text, "{key},").unwrap();
        }
        text + "]"
    }
}

struct Pair {
    heap: Heap<Rc<u32>>,
    reference: Reference,
    /// Keeps every payload to see which of them the heap still holds.
    payloads: Vec<Rc<u32>>,
}

impl Pair {
    fn new(pbits: i32, size: usize) -> Self {
        Pair {
            heap: Heap::new(pbits, size).unwrap(),
            reference: Reference {
                entries: Vec::new(),
                pbits: pbits as u32,
            },
            payloads: Vec::new(),
        }
    }

    fn add(&mut self, time: i64, priority: i64) {
        let id = self.payloads.len() as u32;
        self.payloads.push(Rc::new(id));
        let payload = self.payloads[id as usize].clone();
        self.heap
            .add_with_priority(time, payload, priority)
            .unwrap();
        self.reference.add(time, id, priority);
    }

    fn remove(&mut self) -> Option<i64> {
        let first = self.heap.first().map(|id| **id);
        let removed = self.heap.remove_first().map(|(time, id)| (time, *id));
        assert_eq!(first, removed.map(|(_, id)| id));
        assert_eq!(removed, self.reference.remove_first());
        removed.map(|(time, _)| time)
    }

    /// The whole arrays, and that each payload is held once if it is queued and dropped if not.
    fn check(&self) {
        assert_eq!(self.heap.size(), self.reference.entries.len());
        assert_eq!(self.heap.to_string(), self.reference.keys());
        let queued = self.reference.entries.iter().map(|&(_, id)| id);
        assert!(self.heap.payloads().map(|id| **id).eq(queued.clone()));
        let mut held = vec![1; self.payloads.len()];
        queued.for_each(|id| held[id as usize] += 1);
        assert!(self.payloads.iter().map(Rc::strong_count).eq(held));
    }
}

struct SplitMix(u64);

impl SplitMix {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % n
    }
}

#[test]
fn every_pbits_and_initial_size() {
    let ops = 20_000;
    for pbits in 8..31 {
        for size in [1, 2, 3, 16, 1000, 65536] {
            for (times, priorities) in [(1, 1), (1, 3), (4, 2), (50, 256), (1 << 20, 1 << pbits)] {
                let mut rng = SplitMix((pbits as u64) << 32 | size as u64 * times + priorities);
                let mut pair = Pair::new(pbits, size);
                let mut now = 0;
                for op in 0..ops {
                    // grows, shrinks to nothing and stays level in turn
                    let adds = [70, 25, 50][op * 9 / ops % 3];
                    if rng.below(100) < adds {
                        let time = now + rng.below(times) as i64;
                        pair.add(time, rng.below(priorities) as i64);
                    } else if let Some(time) = pair.remove() {
                        now = time;
                    }
                    if op % (ops / 20) == 0 {
                        pair.check();
                    }
                }
                while pair.remove().is_some() {}
                pair.check();
            }
        }
    }
}

/// Removal goes down three levels at a time, so where it ends depends on the length.
#[test]
fn every_length_up_to_1100() {
    let mut rng = SplitMix(73);
    for keys in [2, 5, 256] {
        let mut pair = Pair::new(8, 1);
        for len in 1..=1100 {
            pair.add(0, rng.below(keys) as i64);
            for _ in 0..8 {
                pair.remove();
                pair.add(0, rng.below(keys) as i64);
            }
            assert_eq!(pair.heap.size(), len);
            pair.check();
        }
        while pair.remove().is_some() {
            pair.check();
        }
    }
}

/// Removal works differently from 2^18 entries on.
#[test]
fn large_heaps() {
    const LARGE: usize = 1 << 18;
    let small = [(1, 1), (1, 256), (3, 2), (1000, 256), (1 << 40, 256)];
    let small = small.map(|workload| (100_000, workload));
    let large = [(1, 2), (1000, 256)].map(|workload| (LARGE + 50_000, workload));
    for (len, (times, priorities)) in small.into_iter().chain(large) {
        let mut rng = SplitMix(times + priorities);
        let mut pair = Pair::new(8, 1);
        for _ in 0..len {
            pair.add(rng.below(times) as i64, rng.below(priorities) as i64);
        }
        pair.check();
        for _ in 0..300_000 {
            let time = pair.remove().unwrap() + rng.below(times) as i64;
            pair.add(time, rng.below(priorities) as i64);
        }
        pair.check();
        // the clone must hold its own payloads
        let clone = pair.heap.clone();
        assert_eq!(clone.to_string(), pair.heap.to_string());
        drop(clone);
        for _ in 0..100_000 {
            pair.remove();
        }
        pair.check();
    }
}

/// Why the array has to be the original's: an event that is long gone decides which of two
/// events with equal keys comes first.
#[test]
fn other_events_change_the_order_of_equal_keys() {
    for (earlier, order) in [(false, [0, 1]), (true, [1, 0])] {
        let mut heap = Heap::new(8, 16).unwrap();
        if earlier {
            heap.add_with_priority(1, 9, 0).unwrap();
        }
        heap.add_with_priority(5, 0, 0).unwrap();
        heap.add_with_priority(5, 1, 0).unwrap();
        if earlier {
            assert_eq!(heap.remove_first(), Some((1, 9)));
        }
        let removed = [(); 2].map(|()| heap.remove_first().unwrap());
        assert_eq!(removed, order.map(|id| (5, id)));
    }
}

#[test]
fn periodic_events_and_messages() {
    let nodes = 20_000;
    let mut rng = SplitMix(7);
    let mut pair = Pair::new(8, 65536);
    for _ in 0..nodes {
        pair.add(0, rng.below(256) as i64);
    }
    for _ in 0..20 * nodes {
        let time = pair.remove().unwrap();
        if rng.below(3) == 0 {
            pair.add(time, rng.below(256) as i64);
        }
        if rng.below(3) != 0 {
            pair.add(time + 1000, rng.below(256) as i64);
        }
        if pair.heap.size() == 0 {
            pair.add(time, 0);
        }
    }
    pair.check();
}

#[test]
fn time_limits_and_unchecked_priorities() {
    for pbits in 8..31 {
        let mut pair = Pair::new(pbits, 1);
        let max = pair.heap.max_time();
        for time in [max, 0, max - 1, max, 1] {
            for priority in [pair.heap.max_priority(), 0, 1 << pbits, -1, i64::MIN] {
                pair.add(time, priority);
            }
            for time in [max + 1, -1, i64::MIN, i64::MAX] {
                let payload = Rc::new(0);
                let result = pair.heap.add_with_priority(time, payload.clone(), 0);
                assert_eq!(result, Err(HeapError::TimeOverflow(time)));
                assert_eq!(Rc::strong_count(&payload), 1);
            }
        }
        pair.check();
        while pair.remove().is_some() {}
        pair.check();
    }
}

#[test]
#[should_panic(expected = "Index 0 out of bounds for length 0")]
fn a_heap_of_size_0_cannot_grow() {
    Pair::new(8, 0).add(0, 0);
}

#[test]
fn drain_empties_the_heap() {
    let mut heap = Heap::new(8, 1).unwrap();
    for _ in 0..2 {
        for i in 0..5 {
            heap.add_with_priority(10 - i, i, 3 * i).unwrap();
        }
        let drained: Vec<_> = heap.drain().collect();
        assert_eq!(drained, [(6, 12, 4), (7, 9, 3), (9, 3, 1), (10, 0, 0), (8, 6, 2)]);
        assert_eq!((heap.size(), heap.remove_first()), (0, None));
    }
}
