//! The k-buckets of a node.

use peersim_core::NodeId;
use std::ops::Range;

/// Which bucket a distance belongs to. With `b` bits per digit, bucket `level * (2^b - 1) +
/// digit - 1` holds the nodes that share `level` digits with the owner of the table and
/// then differ by `digit`.
#[derive(Clone, Copy)]
pub(super) struct Digits(pub u32);

impl Digits {
    fn per_level(self) -> u16 {
        (1 << self.0) - 1
    }

    fn level(self, distance: u64) -> u16 {
        (distance.leading_zeros() / self.0) as u16
    }

    /// `None` for the distance of a node to itself.
    pub fn bucket(self, distance: u64) -> Option<u16> {
        if distance == 0 {
            return None;
        }
        let level = self.level(distance);
        let digit = distance << (u32::from(level) * self.0) >> (64 - self.0);
        Some(level * self.per_level() + digit as u16 - 1)
    }

    /// The distance in `bucket` that has the bits of `random` after the digit.
    pub fn distance(self, bucket: u16, random: u64) -> u64 {
        let digit = u128::from(bucket % self.per_level() + 1);
        let bits = (u32::from(bucket / self.per_level()) + 1) * self.0;
        ((digit << 64 | u128::from(random)) >> bits) as u64
    }
}

#[derive(Clone, Copy)]
struct Contact {
    node: NodeId,
    bucket: u16,
    /// Requests in a row without an answer.
    failures: u8,
    /// In the replacement cache of the bucket.
    spare: bool,
}

/// All buckets in one list, by bucket. In a bucket the replacement cache comes last, with the
/// node seen last at the end.
#[derive(Clone, Default)]
pub(super) struct Table(Vec<Contact>);

impl Table {
    fn range(&self, buckets: Range<u16>) -> Range<usize> {
        let start = self.0.partition_point(|c| c.bucket < buckets.start);
        start..start + self.0[start..].partition_point(|c| c.bucket < buckets.end)
    }

    fn bucket_mut(&mut self, bucket: u16) -> (Range<usize>, &mut [Contact]) {
        let range = self.range(bucket..bucket + 1);
        (range.clone(), &mut self.0[range])
    }

    /// The contacts that are not in a replacement cache.
    pub fn nodes(&self) -> impl Iterator<Item = (u16, NodeId)> + '_ {
        self.0.iter().filter(|c| !c.spare).map(|c| (c.bucket, c.node))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The bucket of the closest nodes that are known.
    pub fn deepest(&self) -> Option<u16> {
        self.0.last().map(|c| c.bucket)
    }

    pub fn visit(&self, visit: &mut dyn FnMut(NodeId)) {
        self.0.iter().for_each(|c| visit(c.node));
    }

    /// Replaces everything. The buckets have to come in order, with at most k nodes each.
    pub fn fill(&mut self, nodes: impl Iterator<Item = (u16, NodeId)>) {
        self.0 = nodes.map(|(bucket, node)| Contact { node, bucket, failures: 0, spare: false }).collect();
    }

    /// A message from `node` has arrived.
    pub fn seen(&mut self, node: NodeId, bucket: u16, k: usize, cache: usize) {
        let (range, contacts) = self.bucket_mut(bucket);
        if let Some(i) = contacts.iter().position(|c| c.node == node) {
            contacts[i].failures = 0;
            if contacts[i].spare {
                contacts[i..].rotate_left(1);
            }
            return;
        }
        let spare = contacts.len() >= k;
        if spare && cache == 0 {
            return;
        }
        let contact = Contact { node, bucket, failures: 0, spare };
        if contacts.len() == k + cache {
            contacts[k] = contact;
            contacts[k..].rotate_left(1);
        } else {
            if self.0.len() == self.0.capacity() {
                // doubling would leave a third of the memory of large networks unused
                self.0.reserve_exact(16);
            }
            self.0.insert(range.end, contact);
        }
    }

    /// `node` has not answered. After `stale` times in a row the last seen node of the
    /// replacement cache takes its place. The last contact stays without one, or a node with an
    /// empty table could never find the network again.
    pub fn failed(&mut self, node: NodeId, bucket: u16, stale: u8) {
        let (range, contacts) = self.bucket_mut(bucket);
        let Some(i) = contacts.iter().position(|c| c.node == node) else {
            return;
        };
        contacts[i].failures = contacts[i].failures.saturating_add(1);
        if contacts[i].failures < stale {
            return;
        }
        if !contacts[i].spare && contacts.last().is_some_and(|c| c.spare) {
            contacts[i] = contacts[contacts.len() - 1];
            contacts[i].spare = false;
            self.0.remove(range.end - 1);
        } else if self.0.len() > 1 {
            self.0.remove(range.start + i);
        }
    }

    /// The `count` nodes closest to `target` without `except`, with their distances to it.
    pub fn closest(
        &self,
        digits: Digits,
        own: u64,
        target: u64,
        count: usize,
        except: NodeId,
        key: impl Fn(NodeId) -> u64,
    ) -> Vec<(u64, NodeId)> {
        let mut found = Vec::with_capacity(self.0.len().min(2 * count));
        // the nodes of every group are closer than those of the next one
        let mut add = |buckets: Range<u16>, done: Option<u16>| {
            let start = found.len();
            let group = self.0[self.range(buckets)].iter();
            let group = group.filter(|c| !c.spare && Some(c.bucket) != done && c.node != except);
            found.extend(group.map(|c| (key(c.node) ^ target, c.node)));
            found[start..].sort_unstable();
            found.len() >= count
        };
        let bucket = digits.bucket(own ^ target);
        let mut full = bucket.is_some_and(|bucket| add(bucket..bucket + 1, None));
        let mut start = digits.level(own ^ target) * digits.per_level();
        full = full || add(start..u16::MAX, bucket);
        while !full && start > 0 {
            start -= digits.per_level();
            full = add(start..start + digits.per_level(), None);
        }
        found.truncate(count);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peersim_core::{engine, Config, JavaRandom, Properties, RandomSource, Registry, Sim};

    /// Only a simulation can make nodes.
    fn nodes() -> Vec<NodeId> {
        let mut properties = Properties::new();
        properties.load_parsed("network.size 2000\nsimulation.endtime 1\n").unwrap();
        let mut sim = Sim::untraced(Config::new(properties).unwrap(), Registry::new(), Box::new(std::io::sink()));
        engine::run(&mut sim).unwrap();
        sim.network.nodes().to_vec()
    }

    #[test]
    fn buckets_split_the_ids_by_digit() {
        let mut rng = JavaRandom::new(1);
        for b in 1..=8 {
            let digits = Digits(b);
            assert_eq!(digits.bucket(0), None);
            assert_eq!(digits.bucket(u64::MAX), Some((1 << b) - 2));
            let mut last = u16::MAX;
            for shift in 0..64 {
                let bucket = digits.bucket(1 << (63 - shift)).unwrap();
                assert!(shift % b != 0 || last == u16::MAX || bucket > last);
                last = bucket;
            }
            for bucket in 0..60 / b as u16 * digits.per_level() {
                let distance = digits.distance(bucket, rng.next_long() as u64);
                assert_eq!(digits.bucket(distance), Some(bucket));
            }
        }
    }

    #[test]
    fn closest_agrees_with_sorting_all_contacts() {
        let nodes = nodes();
        let mut rng = JavaRandom::new(2);
        let keys: Vec<_> = nodes.iter().map(|_| rng.next_long() as u64).collect();
        let first = nodes[0].slot();
        let key = |node: NodeId| keys[node.slot() - first];
        for b in [1, 2, 3, 5] {
            let digits = Digits(b);
            let own = rng.next_long() as u64;
            let mut table = Table::default();
            for &node in &nodes {
                table.seen(node, digits.bucket(own ^ key(node)).unwrap(), 7, 3);
            }
            let contacts: Vec<_> = table.nodes().map(|(_, node)| node).collect();
            for i in 0..500 {
                let target = match i {
                    0 => own,
                    _ => own ^ rng.next_long() as u64 >> rng.next_int_bound(16),
                };
                let except = contacts[rng.next_int_bound(contacts.len() as i32) as usize];
                let others = contacts.iter().filter(|&&node| node != except);
                let mut expected: Vec<_> = others.map(|&node| (key(node) ^ target, node)).collect();
                expected.sort_unstable();
                let count = 1 + i % 30;
                expected.truncate(count);
                assert_eq!(table.closest(digits, own, target, count, except, key), expected);
            }
        }
    }

    #[test]
    fn the_last_seen_spare_replaces_a_stale_contact() {
        let nodes = nodes();
        let mut table = Table::default();
        let show = |table: &Table| -> Vec<(usize, bool)> {
            let number = |node| nodes.iter().position(|&n| n == node).unwrap();
            table.0.iter().map(|c| (number(c.node), c.spare)).collect()
        };
        for &node in &nodes[..6] {
            table.seen(node, 4, 2, 3);
        }
        // 2 is the spare that was seen first, and has made room for 5
        assert_eq!(show(&table), [(0, false), (1, false), (3, true), (4, true), (5, true)]);
        table.seen(nodes[3], 4, 2, 3);
        table.failed(nodes[0], 4, 2);
        table.seen(nodes[0], 4, 2, 3);
        table.failed(nodes[0], 4, 2);
        assert_eq!(show(&table), [(0, false), (1, false), (4, true), (5, true), (3, true)]);
        table.failed(nodes[0], 4, 2);
        assert_eq!(show(&table), [(3, false), (1, false), (4, true), (5, true)]);
        table.failed(nodes[4], 4, 1);
        table.failed(nodes[5], 4, 1);
        table.failed(nodes[1], 4, 1);
        table.failed(nodes[3], 4, 1);
        assert_eq!(show(&table), [(3, false)]);
    }
}
