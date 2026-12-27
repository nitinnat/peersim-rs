//! The Kademlia distributed hash table, event-driven.
//!
//! It follows P. Maymounkov and D. Mazières, "Kademlia: A Peer-to-peer Information System Based
//! on the XOR Metric" (IPTPS 2002). Every node keeps up to `k` contacts for each part of the ID
//! space that starts to differ from its own ID at a certain digit. A lookup asks `alpha` nodes
//! at a time for the `k` nodes closest to a key that they know, until the `k` closest ones have
//! answered.
//!
//! ```text
//! peersim crates/peersim-protocols/configs/kademlia.txt
//! peersim crates/peersim-protocols/configs/kademlia_churn.txt
//! ```
//!
//! # `Kademlia`
//!
//! The protocol. Times are in the unit of the transport.
//!
//! | Parameter | Meaning | Default |
//! | --- | --- | --- |
//! | `transport` | Any transport | |
//! | `timeout` | How long a node waits for an answer | |
//! | `k` | Size of a bucket and of the result of a lookup | 20 |
//! | `alpha` | Requests of a lookup that can be under way at a time | 3 |
//! | `b` | Bits per digit, 1 to 8. Larger ones make longer tables and shorter lookups | 1 |
//! | `stale` | Requests in a row without an answer after which a contact is dropped | 1 |
//! | `cache` | Size of the replacement cache of a bucket | 5 |
//! | `refresh` | Every node refreshes the buckets that no lookup has used for this long | never |
//!
//! It is a [`LocalProtocol`], so it also runs in time windows (`simulation.threads=1`).
//!
//! # Building the network
//!
//! | Component | Used as | Parameters |
//! | --- | --- | --- |
//! | `KademliaInit` | initializer | `protocol`. Fills all tables as in a network that has been stable for long: `k` random nodes for every bucket, or all if there are fewer. |
//! | `KademliaJoin` | initializer | `protocol`, `within`, `contacts`. The nodes join one after the other during the time `within`, evenly spaced. |
//! | `KademliaJoin` | node initializer, as in `control.churn.init.0` of `DynamicNetwork` | `protocol`, `contacts`. The new node joins at once. |
//!
//! A node joins through `contacts` random nodes (default 3) that are in the network. It looks up
//! its own ID, then refreshes all buckets up to that of its closest neighbor. If none of the
//! contacts answers, it tries them again.
//!
//! Lookups are shorter with `KademliaInit`: 1.9 hops instead of 2.2 with 1,000 nodes. A joining
//! node fills a bucket with what a lookup of one key in it finds, and these nodes are close to each
//! other. H. Salah, S. Roos and T. Strufe, "A Lightweight Approach for Improving the Lookup
//! Performance in Kademlia-type Systems" (2014), study this effect of the diversity in a bucket.
//!
//! A node that goes down (not removed) gives up its lookups. When it is back up it still has its
//! table, refreshes all buckets if a refresh was due meanwhile, and starts its join over if it had
//! not ended. This needs a control that uses [`Sim::set_up`], such as `RandomOutages` or
//! `MassCrash`. [`Network::set_up`] does not tell the node. A lookup of a node that goes down at the
//! very time it should start does not count.
//!
//! # Measuring
//!
//! | Component | Parameters and output |
//! | --- | --- |
//! | `KademliaLookups` | `protocol`, `count` (default 1), `replicas` (default 1). In each run of the control, `count` random nodes look up a random key each. |
//! | `KademliaObserver` | `protocol`. The lookups of `KademliaLookups` that ended since its last run. |
//! | `KademliaTables` | `protocol`. The state of the routing tables. |
//!
//! A lookup succeeds if one of the `replicas` nodes that were closest to the key when it started
//! answers. With 1 it has to reach the closest node. More of them stand for a value stored at
//! that many nodes.
//!
//! `KademliaObserver` prints its name, the time and these values, separated by spaces. The names
//! are those of the columns in a table written with `--results`.
//!
//! | Column | Value |
//! | --- | --- |
//! | `lookups` | Lookups that ended |
//! | `given_up` | Lookups that were given up, because the node that ran it or all replicas left or went down |
//! | `success` | The share of successful lookups among those that ended |
//! | `hops` | Mean hops to the first replica that answered. A contact from the node's own table is one hop away, and one that it learns from a node `h` hops away is `h + 1` |
//! | `max_hops` | The most hops of a lookup |
//! | `latency` | Mean time from the start of the lookup to that answer |
//! | `latency_median`, `latency_p95` | Its median and 95th percentile |
//! | `requests` | Mean requests per lookup |
//! | `timeouts` | Mean requests per lookup that were not answered in time while it ran |
//!
//! The hops and latencies are of successful lookups. `NaN` means that there were none.
//!
//! `KademliaTables` does the same with:
//!
//! | Column | Value |
//! | --- | --- |
//! | `nodes` | Nodes that are up |
//! | `contacts` | Mean contacts per node, without replacement caches |
//! | `live` | The share of contacts that are up |
//! | `filled` | How full the buckets are: contacts that are up, as a share of what they could hold, which is `k` or all nodes that belong there if they are fewer |
//!
//! # Differences from the paper
//!
//! - IDs have 64 bits, not 160. That is enough for all to be different, and only about the first
//!   log2(n) bits decide where a message goes. They are a hash of the node's PeerSim ID and a
//!   random number of the run.
//! - Only the lookup of nodes is simulated, not `STORE` and `FIND_VALUE`.
//! - Full buckets are handled as in section 4.1: a node that does not fit goes to the replacement
//!   cache, and contacts are checked only by the requests that lookups send. A contact that fails
//!   `stale` times goes even if no replacement is known, unless it is the last one of the node.
//! - The switch from `alpha` to `k` parallel requests comes after `alpha` answers in a row that
//!   had no closer node, because there are no rounds.
//! - Digits of `b` bits split the table into 2^b - 1 buckets per digit, not only near the node.

mod controls;
mod table;

use peersim_core::*;
use std::sync::{Mutex, MutexGuard};
use table::{Digits, Table};

pub(crate) use controls::{percentile, random_up};
pub use controls::{Init, Join, Lookups, Observer, Tables};

pub(crate) fn register<R: SimRng>(registry: &mut Registry<R>) {
    registry.protocol("protocols.kademlia.Kademlia", |prefix, sim| {
        Ok(Box::new(Local::new(Kademlia::new(prefix, sim)?, Node::default())))
    });
    registry.control("protocols.kademlia.KademliaInit", |prefix, sim| {
        Ok(Box::new(Init::new(prefix, sim)?))
    });
    registry.control("protocols.kademlia.KademliaJoin", |prefix, sim| {
        Ok(Box::new(Join::all(prefix, sim)?))
    });
    registry.node_initializer("protocols.kademlia.KademliaJoin", |prefix, sim| {
        Ok(Box::new(Join::one(prefix, sim)?))
    });
    registry.control("protocols.kademlia.KademliaLookups", |prefix, sim| {
        Ok(Box::new(Lookups::new(prefix, sim)?))
    });
    registry.control("protocols.kademlia.KademliaObserver", |prefix, sim| {
        Ok(Box::new(Observer::new(prefix, sim)?))
    });
    registry.control("protocols.kademlia.KademliaTables", |prefix, sim| {
        Ok(Box::new(Tables::new(prefix, sim)?))
    });
}

/// The protocol, in a [`Local`]. See the [module](self).
pub struct Kademlia {
    k: usize,
    alpha: usize,
    digits: Digits,
    timeout: i64,
    stale: u8,
    cache: usize,
    refresh: Option<i64>,
    /// Makes the IDs of the nodes different in every run.
    salt: u64,
    results: Mutex<Results>,
}

/// The lookups of [`Lookups`] so far.
#[derive(Default)]
pub struct Results {
    pub ended: Vec<Outcome>,
    /// See the [module](self) on `KademliaObserver`.
    pub given_up: usize,
}

/// A lookup that ended.
#[derive(Clone, Copy, Debug)]
pub struct Outcome {
    /// `None` if no replica answered.
    pub found: Option<Found>,
    pub requests: u32,
    pub timeouts: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub hops: u32,
    /// From the start of the lookup to the answer.
    pub latency: i64,
}

/// The state of a node.
#[derive(Clone, Default)]
pub struct Node {
    table: Table,
    lookups: Vec<Lookup>,
    started: u32,
    /// The buckets that measured lookups have used since the last refresh.
    used: Vec<u16>,
    /// Any other timer is one from before the node joined again.
    next_refresh: i64,
}

#[derive(Clone)]
struct Lookup {
    id: u32,
    target: u64,
    purpose: Purpose,
    start: i64,
    found: Option<Found>,
    requests: u32,
    timeouts: u32,
    /// Answers in a row that had no node closer than all before.
    no_closer: usize,
    /// By distance.
    candidates: Vec<Candidate>,
}

#[derive(Clone)]
enum Purpose {
    Measure { replicas: Box<[NodeId]> },
    Join { contacts: Box<[NodeId]> },
    Refresh,
}

#[derive(Clone)]
struct Candidate {
    distance: u64,
    node: NodeId,
    hops: u32,
    state: State,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    New,
    Asked,
    Answered,
    Failed,
}

#[derive(Clone)]
pub enum Message {
    /// From [`Lookups`]: look up `target`, and see whether one of `replicas` answers.
    Lookup { target: u64, replicas: Box<[NodeId]> },
    /// From [`Join`].
    Join { contacts: Box<[NodeId]> },
    FindNode { lookup: u32, from: NodeId, target: u64 },
    Nodes { lookup: u32, from: NodeId, nodes: Box<[NodeId]> },
    /// A timer for the answer of `node`.
    Timeout { lookup: u32, node: NodeId },
    /// A timer.
    Refresh,
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Lookup { .. } => "protocols.kademlia.Lookup",
            Message::Join { .. } => "protocols.kademlia.Join",
            Message::FindNode { .. } => "protocols.kademlia.FindNode",
            Message::Nodes { .. } => "protocols.kademlia.Nodes",
            Message::Timeout { .. } => "protocols.kademlia.Timeout",
            Message::Refresh => "protocols.kademlia.Refresh",
        }
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        match self {
            Message::Lookup { replicas: nodes, .. } | Message::Join { contacts: nodes } => {
                nodes.iter().copied().for_each(visit)
            }
            Message::Nodes { from, nodes, .. } => {
                visit(*from);
                nodes.iter().copied().for_each(visit);
            }
            Message::FindNode { from: node, .. } | Message::Timeout { node, .. } => visit(*node),
            Message::Refresh => {}
        }
    }

    fn held_while_down(&self) -> bool {
        matches!(self, Message::Join { .. })
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

/// An `int` parameter that has to be in a range.
pub(crate) fn int_in<R: SimRng>(
    prefix: &str,
    name: &str,
    default: i32,
    range: std::ops::RangeInclusive<i32>,
    sim: &Sim<R>,
) -> SimResult<i32> {
    let name = format!("{prefix}.{name}");
    let value = sim.config.get_int_or(&name, default)?;
    if range.contains(&value) {
        return Ok(value);
    }
    let message = match range.into_inner() {
        (min, i32::MAX) => format!("must be at least {min}"),
        (min, max) => format!("must be from {min} to {max}"),
    };
    Err(SimError::illegal_parameter(name, message))
}

pub(crate) fn positive_time<R: SimRng>(name: &str, sim: &Sim<R>) -> SimResult<i64> {
    match sim.config.get_long(name)? {
        time @ 1.. => Ok(time),
        _ => Err(SimError::illegal_parameter(name.to_string(), "must be at least 1")),
    }
}

/// An ID with 64 bits. Two nodes never have the same one, because every step of the hash
/// (SplitMix64 of Steele et al., 2014) can be undone.
pub(crate) fn node_key(node: NodeId, salt: u64, network: &Network) -> u64 {
    let mut z = (network.id(node) as u64).wrapping_add(salt).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

impl Kademlia {
    pub fn new<R: SimRng>(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let refresh = format!("{prefix}.refresh");
        Ok(Kademlia {
            k: int_in(prefix, "k", 20, 1..=i32::MAX, sim)? as usize,
            alpha: int_in(prefix, "alpha", 3, 1..=i32::MAX, sim)? as usize,
            digits: Digits(int_in(prefix, "b", 1, 1..=8, sim)? as u32),
            timeout: positive_time(&format!("{prefix}.timeout"), sim)?,
            stale: int_in(prefix, "stale", 1, 1..=255, sim)? as u8,
            cache: int_in(prefix, "cache", 5, 0..=i32::MAX, sim)? as usize,
            refresh: match sim.config.contains(&refresh) {
                true => Some(positive_time(&refresh, sim)?),
                false => None,
            },
            salt: sim.rng.next_long() as u64,
            results: Mutex::default(),
        })
    }

    /// The Kademlia ID of a node.
    pub fn key(&self, node: NodeId, network: &Network) -> u64 {
        node_key(node, self.salt, network)
    }

    pub fn results(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap()
    }

    /// The bucket for `other` in the table of a node. `None` if it is the node itself.
    fn bucket(&self, own: u64, other: NodeId, network: &Network) -> Option<u16> {
        self.digits.bucket(own ^ self.key(other, network))
    }

    fn seen(&self, node: &mut Node, other: NodeId, ctx: &impl LocalCtx<Message>) {
        let own = self.key(ctx.node(), ctx.network());
        if let Some(bucket) = self.bucket(own, other, ctx.network()) {
            node.table.seen(other, bucket, self.k, self.cache);
        }
    }

    /// The `k` contacts closest to `target`, without `except`.
    fn closest(
        &self,
        node: &Node,
        target: u64,
        except: NodeId,
        ctx: &impl LocalCtx<Message>,
    ) -> impl Iterator<Item = NodeId> {
        let key = |other| self.key(other, ctx.network());
        let closest = node.table.closest(self.digits, key(ctx.node()), target, self.k, except, key);
        closest.into_iter().map(|(_, contact)| contact)
    }

    fn start(
        &self,
        node: &mut Node,
        target: u64,
        purpose: Purpose,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        // a refresh must not make the next one skip its bucket
        if self.refresh.is_some() && matches!(purpose, Purpose::Measure { .. }) {
            let own = self.key(ctx.node(), ctx.network());
            if let Some(bucket) = self.digits.bucket(own ^ target).filter(|bucket| !node.used.contains(bucket)) {
                node.used.push(bucket);
            }
        }
        let mut known: Vec<_> = self.closest(node, target, ctx.node(), ctx).collect();
        if let Purpose::Join { contacts } = &purpose {
            known.extend_from_slice(contacts);
        }
        let mut lookup = Lookup {
            id: node.started,
            target,
            purpose,
            start: ctx.time(),
            found: None,
            requests: 0,
            timeouts: 0,
            no_closer: 0,
            candidates: Vec::new(),
        };
        node.started = node.started.wrapping_add(1);
        self.add_candidates(&mut lookup, known.into_iter(), 1, ctx);
        node.lookups.push(lookup);
        self.advance(node, node.lookups.len() - 1, ctx)
    }

    fn add_candidates(
        &self,
        lookup: &mut Lookup,
        nodes: impl Iterator<Item = NodeId>,
        hops: u32,
        ctx: &impl LocalCtx<Message>,
    ) {
        let candidates = &mut lookup.candidates;
        for node in nodes.filter(|&node| node != ctx.node()) {
            let distance = self.key(node, ctx.network()) ^ lookup.target;
            if let Err(i) = candidates.binary_search_by_key(&distance, |c| c.distance) {
                candidates.insert(i, Candidate { distance, node, hops, state: State::New });
            }
        }
        // the second k are there in case some of the first fail
        let mut usable = 0;
        let end = candidates.iter().position(|c| {
            usable += usize::from(c.state != State::Failed);
            usable > 2 * self.k
        });
        candidates.truncate(end.unwrap_or(candidates.len()));
    }

    /// Sends the next requests of a lookup, or ends it.
    fn advance(&self, node: &mut Node, i: usize, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let lookup = &mut node.lookups[i];
        let limit = if lookup.no_closer < self.alpha { self.alpha } else { self.alpha.max(self.k) };
        let mut under_way = lookup.candidates.iter().filter(|c| c.state == State::Asked).count();
        let mut waiting = false;
        for candidate in lookup.candidates.iter_mut().filter(|c| c.state != State::Failed).take(self.k) {
            if candidate.state == State::New && under_way < limit {
                candidate.state = State::Asked;
                under_way += 1;
                lookup.requests += 1;
                let from = ctx.node();
                ctx.send(candidate.node, Message::FindNode { lookup: lookup.id, from, target: lookup.target })?;
                ctx.send_self(self.timeout, Message::Timeout { lookup: lookup.id, node: candidate.node })?;
            }
            waiting |= candidate.state != State::Answered;
        }
        if waiting {
            return Ok(());
        }
        let lookup = node.lookups.swap_remove(i);
        match lookup.purpose {
            Purpose::Measure { replicas } => {
                let mut results = self.results();
                if lookup.found.is_none() && !replicas.iter().any(|&replica| ctx.network().is_up(replica)) {
                    results.given_up += 1;
                } else {
                    results.ended.push(Outcome {
                        found: lookup.found,
                        requests: lookup.requests,
                        timeouts: lookup.timeouts,
                    });
                }
                Ok(())
            }
            Purpose::Join { contacts } if node.table.is_empty() => {
                if contacts.is_empty() {
                    return Ok(());
                }
                ctx.send_self(self.timeout, Message::Join { contacts })
            }
            Purpose::Join { .. } => {
                let deepest = node.table.deepest().unwrap_or(0);
                (0..deepest).try_for_each(|bucket| self.refresh(node, bucket, ctx))
            }
            Purpose::Refresh => Ok(()),
        }
    }

    fn refresh(&self, node: &mut Node, bucket: u16, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let random = ctx.rng().next_long() as u64;
        let target = self.key(ctx.node(), ctx.network()) ^ self.digits.distance(bucket, random);
        self.start(node, target, Purpose::Refresh, ctx)
    }

    fn answer(
        &self,
        node: &mut Node,
        id: u32,
        from: NodeId,
        nodes: Box<[NodeId]>,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        let Some(i) = node.lookups.iter().position(|l| l.id == id) else {
            return Ok(());
        };
        let lookup = &mut node.lookups[i];
        let Some(candidate) = lookup.candidates.iter_mut().find(|c| c.node == from) else {
            return Ok(());
        };
        candidate.state = State::Answered;
        let hops = candidate.hops;
        if let Purpose::Measure { replicas } = &lookup.purpose {
            if lookup.found.is_none() && replicas.contains(&from) {
                lookup.found = Some(Found { hops, latency: ctx.time() - lookup.start });
            }
        }
        let closest = |lookup: &Lookup| lookup.candidates.first().map(|c| c.distance);
        let before = closest(lookup);
        self.add_candidates(lookup, nodes.iter().copied(), hops + 1, ctx);
        lookup.no_closer = if closest(lookup) < before { 0 } else { lookup.no_closer + 1 };
        self.advance(node, i, ctx)
    }

    fn timeout(&self, node: &mut Node, id: u32, other: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Some(i) = node.lookups.iter().position(|l| l.id == id) else {
            return Ok(());
        };
        let lookup = &mut node.lookups[i];
        let asked = |c: &&mut Candidate| c.node == other && c.state == State::Asked;
        let Some(candidate) = lookup.candidates.iter_mut().find(asked) else {
            return Ok(());
        };
        candidate.state = State::Failed;
        lookup.timeouts += 1;
        let own = self.key(ctx.node(), ctx.network());
        if let Some(bucket) = self.bucket(own, other, ctx.network()) {
            node.table.failed(other, bucket, self.stale);
        }
        self.advance(node, i, ctx)
    }

    fn join(&self, node: &mut Node, contacts: Box<[NodeId]>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.give_up(node);
        if let Some(period) = self.refresh {
            self.schedule_refresh(node, period, ctx)?;
        }
        let own = self.key(ctx.node(), ctx.network());
        self.start(node, own, Purpose::Join { contacts }, ctx)
    }

    /// Forgets the lookups of a node that leaves or starts over.
    fn give_up(&self, node: &mut Node) {
        let measured = |l: &Lookup| matches!(l.purpose, Purpose::Measure { .. });
        self.results().given_up += node.lookups.drain(..).filter(measured).count();
    }

    /// Sets the timer for the next refresh.
    fn schedule_refresh(&self, node: &mut Node, delay: i64, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.used.clear();
        node.next_refresh = ctx.time().saturating_add(delay);
        ctx.send_self(delay, Message::Refresh)
    }
}

impl LocalProtocol for Kademlia {
    type Node = Node;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        "protocols.kademlia.Kademlia"
    }

    fn message(&self, node: &mut Node, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        match message {
            Message::Lookup { target, replicas } => self.start(node, target, Purpose::Measure { replicas }, ctx),
            Message::Join { contacts } => self.join(node, contacts, ctx),
            Message::FindNode { lookup, from, target } => {
                let nodes = self.closest(node, target, from, ctx).collect();
                self.seen(node, from, ctx);
                ctx.send(from, Message::Nodes { lookup, from: ctx.node(), nodes })
            }
            Message::Nodes { lookup, from, nodes } => {
                self.seen(node, from, ctx);
                self.answer(node, lookup, from, nodes, ctx)
            }
            Message::Timeout { lookup, node: other } => self.timeout(node, lookup, other, ctx),
            Message::Refresh => {
                let Some(period) = self.refresh.filter(|_| node.next_refresh == ctx.time()) else {
                    return Ok(());
                };
                let used = std::mem::take(&mut node.used);
                self.schedule_refresh(node, period, ctx)?;
                let Some(deepest) = node.table.deepest() else {
                    return Ok(());
                };
                (0..=deepest)
                    .filter(|bucket| !used.contains(bucket))
                    .try_for_each(|bucket| self.refresh(node, bucket, ctx))
            }
        }
    }

    fn node_refs(node: &Node, visit: &mut dyn FnMut(NodeId)) {
        node.table.visit(visit);
        for lookup in &node.lookups {
            lookup.candidates.iter().for_each(|c| visit(c.node));
            if let Purpose::Measure { replicas: nodes } | Purpose::Join { contacts: nodes } = &lookup.purpose {
                nodes.iter().copied().for_each(&mut *visit);
            }
        }
    }

    fn on_kill(&self, node: &mut Node) {
        self.give_up(node);
        *node = Node::default();
    }

    fn on_down(&self, node: &mut Node, _: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let is_join = |l: &Lookup| matches!(l.purpose, Purpose::Join { .. });
        let join = node.lookups.iter().position(is_join).map(|i| node.lookups.swap_remove(i));
        self.give_up(node);
        node.lookups.extend(join);
        Ok(())
    }

    fn on_up(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let Some(Lookup { purpose: Purpose::Join { contacts }, .. }) = node.lookups.pop() {
            return self.join(node, contacts, ctx);
        }
        if self.refresh.is_some() && !node.table.is_empty() && node.next_refresh <= ctx.time() {
            return self.schedule_refresh(node, 0, ctx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_unused_bucket_is_refreshed_in_every_period() {
        let args = [
            concat!(env!("CARGO_MANIFEST_DIR"), "/configs/kademlia.txt"),
            "network.size=200",
            "simulation.endtime=50000",
            "control.load.count=0",
            "protocol.dht.refresh=10000",
        ];
        let properties = Properties::from_args(&args.map(String::from), false).unwrap().properties;
        let mut registry = Registry::new();
        register(&mut registry);
        let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
        engine::run(&mut sim).unwrap();
        let pid = sim.config.lookup_pid("dht").unwrap() as Pid;
        let column = sim.protocols.column::<Local<Kademlia>>(pid).unwrap();
        for &node in sim.network.nodes() {
            let node = column.node(node);
            assert_eq!(node.started, 5 * (u32::from(node.table.deepest().unwrap()) + 1));
        }
    }
}
