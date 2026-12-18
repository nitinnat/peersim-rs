//! `example.newscast.SimpleNewscast`.

use crate::error::{throw, SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::protocol::{CdProtocol, Linkable, Pid, Protocol};
use crate::sim::{Sim, SimRng, State};

/// A cache of the freshest known nodes per node. In a cycle a node and one peer from its
/// cache merge their caches, and both keep the freshest entries plus each other.
pub struct SimpleNewscast {
    size: usize,
    /// `size` entries per node; the used entries come first.
    cache: Vec<Option<NodeId>>,
    tstamps: Vec<i32>,
    /// By slot: `onKill` has set the node's arrays to null.
    killed: Vec<bool>,
    /// The merged cache being built, `SimpleNewscast.tn` and `ts`. Entry 0 is never written.
    merged: Vec<(Option<NodeId>, i32)>,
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
            merged: vec![(None, 0); size],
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

    /// Fills `merged[1..]` with the freshest entries of the two caches, without duplicates
    /// and without the two nodes themselves.
    fn merge<R: SimRng>(&mut self, this: NodeId, peer: NodeId, sim: &mut Sim<R>) {
        let (r1, r2) = (self.range(this), self.range(peer));
        let mut last_tie_winner = sim.rng.next_boolean();
        let (d1, d2, size) = (self.used(this), self.used(peer), self.size);
        let (cache1, ts1) = (&self.cache[r1.clone()], &self.tstamps[r1]);
        let (cache2, ts2) = (&self.cache[r2.clone()], &self.tstamps[r2]);
        let merged = &mut self.merged;
        let (mut i1, mut i2, mut i) = (0, 0, 1);
        let mut take = |i: &mut usize, entry: Option<NodeId>, tstamp: i32, other: NodeId| {
            if entry != Some(other) && !merged[..*i].iter().any(|m| m.0 == entry) {
                merged[*i] = (entry, tstamp);
                *i += 1;
            }
        };
        while i < size && i1 < d1 && i2 < d2 {
            let first = if ts1[i1] == ts2[i2] {
                last_tie_winner = !last_tie_winner;
                last_tie_winner
            } else {
                ts1[i1] > ts2[i2]
            };
            if first {
                take(&mut i, cache1[i1], ts1[i1], peer);
                i1 += 1;
            } else {
                take(&mut i, cache2[i2], ts2[i2], this);
                i2 += 1;
            }
        }
        while i1 < d1 && i < size {
            take(&mut i, cache1[i1], ts1[i1], peer);
            i1 += 1;
        }
        while i2 < d2 && i < size {
            take(&mut i, cache2[i2], ts2[i2], this);
            i2 += 1;
        }
        for slot in merged.iter_mut().skip(i) {
            slot.0 = None;
        }
    }

    fn store_merged(&mut self, node: NodeId, first: NodeId, time: i32) {
        let range = self.range(node);
        for (k, &(entry, tstamp)) in range.zip(&self.merged) {
            self.cache[k] = entry;
            self.tstamps[k] = tstamp;
        }
        let start = node.slot() * self.size;
        self.cache[start] = Some(first);
        self.tstamps[start] = time;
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
        let mut i = 0;
        while i < cache.len() && cache[i].is_some() {
            if cache[i] == Some(neighbor) {
                return Ok(false);
            }
            i += 1;
        }
        if i == cache.len() {
            return Err(SimError::Java {
                class: "java.lang.IndexOutOfBoundsException",
                message: None,
            });
        }
        let now = state.clock.int_time();
        if i > 0 && tstamps[i - 1] < now {
            cache.copy_within(..cache.len() - 1, 1);
            tstamps.copy_within(..tstamps.len() - 1, 1);
            i = 0;
        }
        cache[i] = Some(neighbor);
        tstamps[i] = now;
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
