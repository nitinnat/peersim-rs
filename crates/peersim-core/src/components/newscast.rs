//! `example.newscast.SimpleNewscast`.

use crate::error::{throw, SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::protocol::{CdProtocol, Linkable, Pid, Protocol};
use crate::sim::{Sim, SimRng, State};
use std::cmp::Ordering;

/// A cache of the freshest known nodes per node. In a cycle a node and one peer from its
/// cache merge their caches, and both keep the freshest entries plus each other.
pub struct SimpleNewscast {
    size: usize,
    /// `size` entries per node; the used entries come first.
    cache: Vec<Option<NodeId>>,
    tstamps: Vec<i32>,
    /// By slot: `onKill` has set the node's arrays to null.
    killed: Vec<bool>,
    merged: Vec<(NodeId, i32)>,
}

fn null_cache() -> SimError {
    SimError::null_pointer("Cannot read the array length because \"this.cache\" is null")
}

impl SimpleNewscast {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let size = sim.config.get_int(&format!("{prefix}.cache"))?;
        if size < 0 {
            return Err(SimError::java(
                "java.lang.NegativeArraySizeException",
                size.to_string(),
            ));
        }
        let size = size as usize;
        Ok(SimpleNewscast {
            size,
            cache: vec![None; size],
            tstamps: vec![0; size],
            killed: vec![false],
            merged: Vec::with_capacity(size.saturating_sub(1)),
        })
    }

    fn range(&self, node: NodeId) -> std::ops::Range<usize> {
        node.slot() * self.size..(node.slot() + 1) * self.size
    }

    /// The node's `cache` array; reading it throws once it is null.
    fn cache(&self, node: NodeId) -> &[Option<NodeId>] {
        if self.killed[node.slot()] {
            throw(null_cache());
        }
        &self.cache[self.range(node)]
    }

    fn used(&self, node: NodeId) -> usize {
        let cache = self.cache(node);
        cache.len() - cache.iter().rev().take_while(|c| c.is_none()).count()
    }

    fn get_peer<R: SimRng>(&self, node: NodeId, sim: &mut Sim<R>) -> Option<NodeId> {
        let d = self.used(node);
        if d == 0 {
            return None;
        }
        let cache = self.cache(node);
        let index = sim.rng.next_int_bound(d as i32) as usize;
        let up = |entry: &Option<NodeId>| entry.filter(|&n| sim.network.is_up(n));
        up(&cache[index])
            .or_else(|| cache[index + 1..d].iter().find_map(up))
            .or_else(|| cache[..index].iter().rev().find_map(up))
    }

    fn merge<R: SimRng>(&mut self, this: NodeId, peer: NodeId, sim: &mut Sim<R>) {
        // One draw seeds the alternating tie order, including ties on discarded entries.
        let mut prefer_left = !sim.rng.next_boolean();
        let [left, right] = [this, peer].map(|node| {
            let start = self.range(node).start;
            start..start + self.used(node)
        });
        let entries = |occupied: std::ops::Range<usize>| {
            self.cache[occupied.clone()]
                .iter()
                .copied()
                .zip(self.tstamps[occupied].iter().copied())
                .peekable()
        };
        let mut left = entries(left);
        let mut right = entries(right);
        let mut candidates = std::iter::from_fn(|| {
            let take_left = match (left.peek(), right.peek()) {
                (Some((_, a)), Some((_, b))) => match a.cmp(b) {
                    Ordering::Greater => true,
                    Ordering::Less => false,
                    Ordering::Equal => {
                        let take_left = prefer_left;
                        prefer_left = !prefer_left;
                        take_left
                    }
                },
                (Some(_), None) => true,
                (None, _) => false,
            };
            if take_left {
                left.next().map(|entry| (entry, peer))
            } else {
                right.next().map(|entry| (entry, this))
            }
        });

        self.merged.clear();
        // The first slot is reserved for the exchange partner.
        while self.merged.len() < self.size.saturating_sub(1) {
            let Some(((entry, timestamp), opposite)) = candidates.next() else {
                break;
            };
            let Some(entry) = entry.filter(|&node| node != opposite) else {
                continue;
            };
            if self.merged.iter().all(|&(node, _)| node != entry) {
                self.merged.push((entry, timestamp));
            }
        }
    }

    fn store_merged(&mut self, node: NodeId, first: NodeId, time: i32) {
        let range = self.range(node);
        let entries = std::iter::once((first, time)).chain(self.merged.iter().copied());
        for (slot, (entry, timestamp)) in range.clone().zip(entries) {
            self.cache[slot] = Some(entry);
            self.tstamps[slot] = timestamp;
        }
        self.cache[range.start + 1 + self.merged.len()..range.end].fill(None);
    }
}

impl<R: SimRng> Protocol<R> for SimpleNewscast {
    fn java_class(&self) -> &'static str {
        "example.newscast.SimpleNewscast"
    }

    fn clone_node(&mut self, from: NodeId) {
        let range = self.range(from);
        self.cache.extend_from_within(range.clone());
        self.tstamps.extend_from_within(range);
        self.killed.push(false);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        let (range, start) = (self.range(from), self.range(to).start);
        self.cache.copy_within(range.clone(), start);
        self.tstamps.copy_within(range, start);
        self.killed[to.slot()] = false;
    }

    fn node_refs(&self, node: NodeId, visit: &mut dyn FnMut(NodeId)) {
        self.cache[self.range(node)].iter().flatten().for_each(|&n| visit(n));
    }

    fn on_kill(&mut self, node: NodeId) {
        let range = self.range(node);
        self.cache[range].fill(None);
        self.killed[node.slot()] = true;
    }

    fn linkable(&self) -> Option<&dyn Linkable> {
        Some(self)
    }

    fn linkable_mut(&mut self) -> Option<&mut dyn Linkable> {
        Some(self)
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl Linkable for SimpleNewscast {
    fn degree(&self, node: NodeId, _: &Network) -> usize {
        self.used(node)
    }

    fn neighbor(&self, node: NodeId, i: usize, _: &Network) -> NodeId {
        self.cache(node)[i].expect("no neighbour at this position")
    }

    fn add_neighbor(
        &mut self,
        node: NodeId,
        neighbor: NodeId,
        _: &Network,
        state: &State,
    ) -> SimResult<bool> {
        if self.killed[node.slot()] {
            return Err(null_cache());
        }
        let range = self.range(node);
        let (cache, tstamps) = (&mut self.cache[range.clone()], &mut self.tstamps[range]);
        let Some(used) = cache
            .iter()
            .position(|&entry| entry.is_none() || entry == Some(neighbor))
        else {
            return Err(SimError::Java {
                class: "java.lang.IndexOutOfBoundsException",
                message: None,
            });
        };
        if cache[used].is_some() {
            return Ok(false);
        }
        let now = state.clock.int_time();
        let slot = if used > 0 && tstamps[used - 1] < now {
            cache[..=used].rotate_right(1);
            tstamps[..=used].rotate_right(1);
            0
        } else {
            used
        };
        cache[slot] = Some(neighbor);
        tstamps[slot] = now;
        Ok(true)
    }

    fn contains(&self, node: NodeId, neighbor: NodeId, _: &Network) -> bool {
        self.cache(node).contains(&Some(neighbor))
    }

    fn pack(&mut self, _: NodeId) {}
}

impl<R: SimRng> CdProtocol<R> for SimpleNewscast {
    fn next_cycle(&mut self, node: NodeId, _pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let Some(peer) = self.get_peer(node, sim) else {
            eprintln!("Newscast: no accessible peer");
            return Ok(());
        };
        self.merge(node, peer, sim);
        let now = sim.state.clock.int_time();
        // the peer's cache is written last, as in the original, which matters when a node
        // picks itself
        self.store_merged(node, peer, now);
        self.store_merged(peer, node, now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registry, TraceObserver};
    use peersim_javarand::{JavaRandom, RandomSource};
    use peersim_config::{Config, Properties};
    use peersim_trace::NullTracer;

    #[test]
    fn rejected_ties_still_alternate_before_deduplication_and_capacity() {
        let mut properties = Properties::new();
        properties.load_parsed("nc.cache 4\n").unwrap();
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        let config = Config::new(properties).unwrap();
        let mut sim = Sim::new(config, Registry::new(), rng, Box::new(std::io::sink()), 0);
        let [node, peer, a, b, c, d] = std::array::from_fn(|_| sim.network.new_slot());
        let mut protocol = SimpleNewscast::new("nc", &sim).unwrap();
        Protocol::<JavaRandom<TraceObserver<NullTracer>>>::clone_node(&mut protocol, node);
        protocol.cache[..8].copy_from_slice(&[
            Some(a),
            Some(peer),
            Some(b),
            Some(d),
            Some(node),
            Some(b),
            Some(c),
            None,
        ]);
        protocol.tstamps[..8].copy_from_slice(&[10, 10, 10, 7, 10, 10, 9, 0]);

        protocol.merge(node, peer, &mut sim);
        assert_eq!(protocol.merged, [(a, 10), (b, 10), (c, 9)]);
        protocol.store_merged(node, peer, 11);
        assert_eq!(
            protocol.cache(node),
            [Some(peer), Some(a), Some(b), Some(c)]
        );

        let mut expected_rng = JavaRandom::new(0);
        assert!(expected_rng.next_boolean());
        assert_eq!(sim.rng.next_long(), expected_rng.next_long());
    }

    #[test]
    fn insertion_preserves_equal_timestamp_order_and_full_cache_errors() {
        let mut properties = Properties::new();
        properties.load_parsed("nc.cache 3\n").unwrap();
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        let config = Config::new(properties).unwrap();
        let mut sim = Sim::new(config, Registry::new(), rng, Box::new(std::io::sink()), 0);
        let [node, a, b, c, d] = std::array::from_fn(|_| sim.network.new_slot());
        let mut protocol = SimpleNewscast::new("nc", &sim).unwrap();
        sim.state.clock.set_end_time(100, false).unwrap();

        for (now, neighbor) in [(4, a), (4, b), (5, c)] {
            sim.state.clock.set_time(now);
            assert!(protocol
                .add_neighbor(node, neighbor, &sim.network, &sim.state)
                .unwrap());
        }
        assert!(!protocol
            .add_neighbor(node, b, &sim.network, &sim.state)
            .unwrap());
        assert_eq!(
            protocol.add_neighbor(node, d, &sim.network, &sim.state),
            Err(SimError::Java {
                class: "java.lang.IndexOutOfBoundsException",
                message: None,
            }),
        );
        assert_eq!(protocol.cache(node), [Some(c), Some(a), Some(b)]);
        assert_eq!(protocol.tstamps, [5, 4, 4]);
    }
}
