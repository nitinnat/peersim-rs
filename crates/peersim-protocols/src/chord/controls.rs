use super::links::{distance, Links};
use super::{Chord, Message};
use crate::kademlia::{int_in, percentile, positive_time, random_up};
use crate::observe;
use peersim_core::*;

fn pid_of<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Pid> {
    crate::pid_of::<Chord, R>(prefix, "Chord", sim)
}

fn protocol<R: SimRng>(sim: &Sim<R>, pid: Pid) -> SimResult<&Chord> {
    Ok(sim.protocols.column::<Local<Chord>>(pid)?.protocol())
}

/// The IDs of the nodes that are up and pass `filter`.
fn keys<R: SimRng>(sim: &Sim<R>, pid: Pid, filter: impl Fn(&super::Node) -> bool) -> SimResult<Vec<(u64, NodeId)>> {
    let column = sim.protocols.column::<Local<Chord>>(pid)?;
    let nodes = sim.network.nodes().iter().copied();
    Ok(nodes
        .filter(|&node| sim.network.is_up(node) && filter(column.node(node)))
        .map(|node| (column.protocol().key(node, &sim.network), node))
        .collect())
}

/// The successor of `key` among nodes in the order of their IDs.
fn successor(sorted: &[(u64, NodeId)], key: u64) -> NodeId {
    let i = sorted.partition_point(|&(id, _)| id < key);
    sorted[i % sorted.len()].1
}

/// The neighbors that the node at `i` should have: its first `most` successors, the predecessor,
/// and all fingers that differ from the first successor.
fn right_links(sorted: &[(u64, NodeId)], i: usize, most: usize) -> Links {
    let n = sorted.len();
    if n == 1 {
        return Links::default();
    }
    let own = sorted[i].0;
    let ahead = |by: usize| sorted[(i + by) % n];
    Links {
        predecessor: Some(ahead(n - 1).1),
        successors: (1..=most.min(n - 1)).map(|by| ahead(by).1).collect(),
        fingers: (Links::first_finger(own, ahead(1).0)..64)
            .map(|i| (i, successor(sorted, own.wrapping_add(1 << i))))
            .filter(|&(_, node)| node != sorted[i].1)
            .collect(),
        lost: None,
    }
}

/// `ChordInit`: links the nodes from what only the simulator knows.
pub struct Init {
    pid: Pid,
}

impl Init {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Init { pid: pid_of(prefix, sim)? })
    }
}

impl<R: SimRng> Control<R> for Init {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut sorted = keys(sim, self.pid, |_| true)?;
        sorted.sort_unstable();
        let &Chord { successors, stabilize, .. } = protocol(sim, self.pid)?;
        for (i, &(_, node)) in sorted.iter().enumerate() {
            let delay = stabilize.map(|period| sim.rng.next_long_bound(period));
            let time = sim.time();
            let state = sim.protocols.column_mut::<Local<Chord>>(self.pid)?.node_mut(node);
            state.joined = true;
            state.links = right_links(&sorted, i, successors);
            if let Some(delay) = delay {
                state.next_round = time.saturating_add(delay);
                sim.add_event(delay, Box::new(Message::Round), node, self.pid)?;
            }
        }
        Ok(false)
    }
}

/// `ChordJoin`, for all nodes or a new one.
pub struct Join {
    pid: Pid,
    contacts: usize,
    within: i64,
}

impl Join {
    pub fn all<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let within = positive_time(&format!("{prefix}.within"), sim)?;
        Ok(Join { within, ..Self::one(prefix, sim)? })
    }

    pub fn one<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let pid = pid_of(prefix, sim)?;
        if protocol(sim, pid)?.stabilize.is_none() {
            let name = format!("{}.stabilize", sim.protocols.name(pid));
            return Err(SimError::illegal_parameter(name, "must be set if nodes join"));
        }
        Ok(Join {
            pid,
            contacts: int_in(prefix, "contacts", 3, 1..=i32::MAX, sim)? as usize,
            within: 0,
        })
    }

    /// Lets `node` join through some of the first `known` nodes of the network.
    fn join<R: SimRng>(&self, node: NodeId, known: usize, delay: i64, sim: &mut Sim<R>) -> SimResult<()> {
        let contacts = (0..self.contacts).filter_map(|_| random_up(known, sim)).collect();
        sim.add_event(delay, Box::new(Message::Join { contacts }), node, self.pid)
    }
}

impl<R: SimRng> Control<R> for Join {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.size();
        for i in 0..size {
            let delay = (i128::from(self.within) * i as i128 / size as i128) as i64;
            self.join(sim.network.get(i), i, delay, sim)?;
        }
        Ok(false)
    }
}

impl<R: SimRng> NodeInitializer<R> for Join {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        self.join(node, sim.network.size(), 0, sim)
    }
}

/// `ChordChurn`: nodes that come, and leave with or without a word.
pub struct Churn<R: SimRng> {
    pid: Pid,
    joins: f64,
    leaves: f64,
    fail: bool,
    inits: Vec<Box<dyn NodeInitializer<R>>>,
}

impl<R: SimRng> Churn<R> {
    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let mean = |name: &str| {
            let name = format!("{prefix}.{name}");
            let mean = sim.config.get_double_or(&name, 0.0)?;
            // `next_poisson` does not return for much larger ones
            match (0.0..=700.0).contains(&mean) {
                true => Ok(mean),
                false => Err(SimError::illegal_parameter(name, "must be from 0 to 700")),
            }
        };
        Ok(Churn {
            pid: pid_of(prefix, sim)?,
            joins: mean("joins")?,
            leaves: mean("leaves")?,
            fail: sim.config.contains(&format!("{prefix}.fail")),
            inits: sim.new_node_initializers(&format!("{prefix}.init"))?,
        })
    }

    fn say_goodbye(&self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        let links = &sim.protocols.column::<Local<Chord>>(self.pid)?.node(node).links;
        let predecessor = links.predecessor;
        let successors: Box<[_]> = links.successors.as_slice().into();
        let transport = sim.transport_pid(self.pid)?;
        let successor = successors.first().copied().filter(|&successor| Some(successor) != predecessor);
        for neighbor in predecessor.into_iter().chain(successor) {
            let message = Message::Leave { node, predecessor, successors: successors.clone() };
            sim.send(transport, node, neighbor, Box::new(message), self.pid)?;
        }
        Ok(())
    }
}

impl<R: SimRng> Control<R> for Churn<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let leaves = sim.rng.next_poisson(self.leaves) as usize;
        for _ in 0..leaves.min(sim.network.size()) {
            let i = sim.rng.next_int_bound(sim.network.java_size()) as usize;
            let node = sim.network.get(i);
            if !self.fail && sim.network.is_up(node) {
                self.say_goodbye(node, sim)?;
            }
            sim.remove_node(i)?;
        }
        for _ in 0..sim.rng.next_poisson(self.joins) {
            let node = sim.clone_node(NodeId::PROTOTYPE)?;
            for init in &mut self.inits {
                init.initialize(node, sim)?;
            }
            sim.network.add(node)?;
        }
        Ok(false)
    }
}

/// `ChordLookups`: the workload.
pub struct Lookups {
    pid: Pid,
    count: usize,
}

impl Lookups {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Lookups {
            pid: pid_of(prefix, sim)?,
            count: int_in(prefix, "count", 1, 0..=i32::MAX, sim)? as usize,
        })
    }
}

impl<R: SimRng> Control<R> for Lookups {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let nodes = keys(sim, self.pid, |node| node.joined)?;
        if nodes.is_empty() {
            return Ok(false);
        }
        for _ in 0..self.count {
            let (_, source) = nodes[sim.rng.next_int_bound(nodes.len() as i32) as usize];
            let key = sim.rng.next_long() as u64;
            let (_, successor) = nodes[1..].iter().fold(nodes[0], |closest, &node| {
                if distance(key, node.0) < distance(key, closest.0) { node } else { closest }
            });
            sim.add_event(0, Box::new(Message::Lookup { key, successor }), source, self.pid)?;
        }
        Ok(false)
    }
}

/// `ChordObserver`: path length, latency, cost and success of the lookups.
pub struct Observer {
    prefix: String,
    pid: Pid,
    ended: usize,
    given_up: usize,
}

impl Observer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Observer {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
            ended: 0,
            given_up: 0,
        })
    }
}

impl<R: SimRng> Control<R> for Observer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let results = protocol(sim, self.pid)?.results();
        let ended = &results.ended[self.ended..];
        let mean = |sum: i64, count: usize| Value::from(sum as f64 / count as f64);
        let sorted = |value: fn(&super::Outcome) -> i64| {
            let mut values: Vec<_> = ended.iter().filter(|o| o.correct).map(value).collect();
            values.sort_unstable();
            values
        };
        let hops = sorted(|o| o.hops.into());
        let latency = sorted(|o| o.latency);
        let columns = [
            ("lookups", ended.len().into()),
            ("given_up", (results.given_up - self.given_up).into()),
            ("success", mean(hops.len() as i64, ended.len())),
            ("hops", mean(hops.iter().sum(), hops.len())),
            ("hops_p01", percentile(&hops, 0.01)),
            ("hops_p99", percentile(&hops, 0.99)),
            ("max_hops", percentile(&hops, 1.0)),
            ("latency", mean(latency.iter().sum(), latency.len())),
            ("latency_median", percentile(&latency, 0.5)),
            ("latency_p95", percentile(&latency, 0.95)),
            ("requests", mean(ended.iter().map(|o| i64::from(o.requests)).sum(), ended.len())),
            ("timeouts", mean(ended.iter().map(|o| i64::from(o.timeouts)).sum(), ended.len())),
        ];
        self.ended = results.ended.len();
        self.given_up = results.given_up;
        drop(results);
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}

/// `ChordRing`: how right the links are.
pub struct Ring {
    prefix: String,
    pid: Pid,
}

impl Ring {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Ring {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
        })
    }
}

impl<R: SimRng> Control<R> for Ring {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut sorted = keys(sim, self.pid, |node| node.joined)?;
        sorted.sort_unstable();
        let up = sim.network.nodes().iter().filter(|&&node| sim.network.is_up(node)).count();
        let column = sim.protocols.column::<Local<Chord>>(self.pid)?;
        let (mut first, mut predecessor) = (0, 0);
        let (mut successors, mut places) = (0, 0);
        let (mut fingers, mut possible) = (0, 0);
        let (mut live, mut known) = (0, 0);
        for (i, &(_, node)) in sorted.iter().enumerate() {
            let right = right_links(&sorted, i, column.protocol().successors);
            let links = &column.node(node).links;
            first += usize::from(links.successors.first() == right.successors.first());
            predecessor += usize::from(links.predecessor == right.predecessor);
            successors += links.successors.iter().zip(&right.successors).filter(|(a, b)| a == b).count();
            places += right.successors.len();
            fingers += right.fingers.iter().filter(|finger| links.fingers.contains(finger)).count();
            possible += right.fingers.len();
            live += links.fingers.iter().filter(|(_, finger)| sim.network.is_up(*finger)).count();
            known += links.fingers.len();
        }
        let ratio = |a: usize, b: usize| Value::from(a as f64 / b as f64);
        let columns = [
            ("nodes", up.into()),
            ("joined", sorted.len().into()),
            ("successor", ratio(first, sorted.len())),
            ("predecessor", ratio(predecessor, sorted.len())),
            ("successors", ratio(successors, places)),
            ("fingers", ratio(fingers, possible)),
            ("live", ratio(live, known)),
        ];
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}
