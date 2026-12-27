//! The Chord distributed hash table, event-driven.
//!
//! It follows I. Stoica, R. Morris, D. Liben-Nowell, D. Karger, M. F. Kaashoek, F. Dabek and
//! H. Balakrishnan, "Chord: A Scalable Peer-to-peer Lookup Protocol for Internet Applications"
//! (IEEE/ACM Transactions on Networking, 2003). The IDs of nodes and keys form a ring, and a key
//! belongs to its successor, the first node at or after it. Every node knows the next nodes of
//! the ring and its fingers, the successors of the IDs 1, 2, 4, 8, ... after its own.
//!
//! Lookups are iterative, as in the simulations of the paper: the node that looks up a key asks
//! one node after the other for the next one on the way.
//!
//! ```text
//! peersim crates/peersim-protocols/configs/chord.txt
//! peersim crates/peersim-protocols/configs/chord_churn.txt
//! ```
//!
//! # `Chord`
//!
//! The protocol. Times are in the unit of the transport.
//!
//! | Parameter | Meaning | Default |
//! | --- | --- | --- |
//! | `transport` | Any transport | |
//! | `timeout` | How long a node waits for an answer | |
//! | `successors` | Length of the successor list. The paper advises 2 log2(n) | 20 |
//! | `retries` | How often a request without an answer is sent again before the other node counts as failed. Set it if messages can be lost | 0 |
//! | `stabilize` | Mean time between two rounds of stabilization of a node. Each interval is random, from half to one and a half of it | never |
//! | `fix` | With `stabilize`: fingers that are looked up again in a round | 1 |
//!
//! In a round, a node
//!
//! - asks its successor for its predecessor and successor list. It takes the list over. If the
//!   predecessor lies between the two, it becomes the new successor and is asked next, otherwise
//!   the successor is notified. If there is no answer, the next node of the list follows.
//! - checks that its predecessor answers.
//! - looks up the next `fix` fingers. It has about log2(n) that differ from its successor.
//!
//! Without `stabilize`, a node never drops another one that fails. Failures then have the effect
//! that they have before any repair, as in section V-D of the paper. `ChordJoin` needs it, because
//! the ring takes in new nodes by stabilization.
//!
//! It is a [`LocalProtocol`], so it also runs in time windows (`simulation.threads=1`).
//!
//! # Building and changing the network
//!
//! | Component | Used as | Parameters |
//! | --- | --- | --- |
//! | `ChordInit` | initializer | `protocol`. Gives all nodes the right successors, predecessors and fingers. |
//! | `ChordJoin` | initializer | `protocol`, `within`, `contacts`. The nodes join one after the other during the time `within`, evenly spaced. |
//! | `ChordJoin` | node initializer, as in `control.churn.init.0` of `ChordChurn` or `DynamicNetwork` | `protocol`, `contacts`. The new node joins at once. |
//! | `ChordChurn` | control | `protocol`, `joins`, `leaves`, `fail`, `init`. In each run, Poisson distributed numbers of nodes with the means `joins` and `leaves` (default 0, at most 700) come and go. The nodes that leave are random. They tell their neighbors, or fail without a word if `fail` is set. New nodes are set up by the `init` components. With equal means the size of the network is a random walk around its start; `DynamicNetwork` with `substitute` keeps it. |
//!
//! A node joins through `contacts` random nodes (default 3) that are in the network, one after
//! the other until one finds its successor. If none does, it tries others, and if it is the oldest
//! node that is up, it starts a new ring. Its first round of stabilization follows at once, and
//! gives it the successor list. The fingers come with the rounds.
//!
//! `DynamicNetwork` and other controls that remove nodes make them fail. A node that goes down (not
//! removed) gives up its lookups. When it is back up it still has its links, and a round of
//! stabilization brings it back into the ring. If it had not joined yet, it starts over. This needs
//! a control that uses [`Sim::set_up`], such as `RandomOutages` or `MassCrash`.
//! [`Network::set_up`] does not tell the node. A lookup of a node that goes down at the very time it
//! should start does not count. If all nodes of a young ring are down at once, a node that joins
//! starts another ring, and only a node that was alone in the old one changes over.
//!
//! # Measuring
//!
//! | Component | Parameters and output |
//! | --- | --- |
//! | `ChordLookups` | `protocol`, `count` (default 1). In each run of the control, `count` random nodes that have joined look up a random key each. |
//! | `ChordObserver` | `protocol`. The lookups of `ChordLookups` that ended since its last run. |
//! | `ChordRing` | `protocol`. The state of the ring and the fingers. |
//!
//! A lookup succeeds if it ends at the successor of the key among the nodes that are up and have
//! joined. A node has joined when it knows its successor, even if no other node knows it yet.
//!
//! `ChordObserver` prints its name, the time and these values, separated by spaces. The names are
//! those of the columns in a table written with `--results`.
//!
//! | Column | Value |
//! | --- | --- |
//! | `lookups` | Lookups that ended |
//! | `given_up` | Lookups that do not count, because the node that ran it or the successor of the key left or went down |
//! | `success` | The share of successful lookups among those that ended |
//! | `hops` | Mean path length: the nodes that answered on the way from the one that ran the lookup to the predecessor of the key. The request to the successor of the key is one more |
//! | `hops_p01`, `hops_p99`, `max_hops` | Its 1st and 99th percentile and the most hops |
//! | `latency` | Mean time from the start of the lookup to the answer of the successor |
//! | `latency_median`, `latency_p95` | Its median and 95th percentile |
//! | `requests` | Mean requests per lookup |
//! | `timeouts` | Mean requests per lookup that were not answered in time |
//!
//! The hops and latencies are of successful lookups. `NaN` means that there were none.
//!
//! `ChordRing` does the same with:
//!
//! | Column | Value |
//! | --- | --- |
//! | `nodes` | Nodes that are up |
//! | `joined` | Those that have joined. The other columns are about these |
//! | `successor` | The share of nodes whose first successor is the right one. If it is 1, the nodes form one ring |
//! | `predecessor` | The share of nodes with the right predecessor |
//! | `successors` | The share of the places in the successor lists that hold the right node |
//! | `fingers` | The share of right fingers among those that differ from the first successor |
//! | `live` | The share of known fingers that are up |
//!
//! # Differences from the paper
//!
//! - IDs have 64 bits, not 160. They are a hash of the node's PeerSim ID and a random number of
//!   the run. Only the fingers that differ from the first successor are kept and looked up.
//! - A round takes over the whole successor list of the successor, as section IV-E.3 describes.
//!   In the simulations of the paper, it renews one entry of the list or the finger table.
//! - A lookup, also one for a finger, ends with a request to the node that it found. So the node
//!   is alive. If one on the way has failed, the node before it is asked for another. If that knows
//!   none, the lookup has failed.
//! - A round goes on until the successor is the closest that can be found, not by one node only.
//!   Otherwise a ring that many nodes join within a few rounds takes hours to get in order.
//! - A node that hears that its successor did not answer somebody else checks it in a round of
//!   its own instead of dropping it, because the message may have been lost.
//! - A node that has lost all others goes on alone, and asks the last of them in every round
//!   whether it is back.
//! - Left out are the storage and transfer of keys and values, virtual nodes, recursive lookups
//!   and the choice of fingers by latency (section V-F).
//!
//! As in the simulations of the paper, a node that gets a new predecessor tells the old one about
//! it. Rings that have split are not joined again, which the paper leaves open.

mod controls;
mod links;

use crate::kademlia::{int_in, node_key, positive_time};
use links::{between, distance, Links};
use peersim_core::*;
use std::sync::{Mutex, MutexGuard};

pub use controls::{Churn, Init, Join, Lookups, Observer, Ring};
pub use links::Hop;

pub(crate) fn register<R: SimRng>(registry: &mut Registry<R>) {
    registry.protocol("protocols.chord.Chord", |prefix, sim| {
        Ok(Box::new(Local::new(Chord::new(prefix, sim)?, Node::default())))
    });
    registry.control("protocols.chord.ChordInit", |prefix, sim| Ok(Box::new(Init::new(prefix, sim)?)));
    registry.control("protocols.chord.ChordJoin", |prefix, sim| Ok(Box::new(Join::all(prefix, sim)?)));
    registry.node_initializer("protocols.chord.ChordJoin", |prefix, sim| {
        Ok(Box::new(Join::one(prefix, sim)?))
    });
    registry.control("protocols.chord.ChordChurn", |prefix, sim| Ok(Box::new(Churn::new(prefix, sim)?)));
    registry.control("protocols.chord.ChordLookups", |prefix, sim| {
        Ok(Box::new(Lookups::new(prefix, sim)?))
    });
    registry.control("protocols.chord.ChordObserver", |prefix, sim| {
        Ok(Box::new(Observer::new(prefix, sim)?))
    });
    registry.control("protocols.chord.ChordRing", |prefix, sim| Ok(Box::new(Ring::new(prefix, sim)?)));
}

/// The protocol, in a [`Local`]. See the [module](self).
pub struct Chord {
    successors: usize,
    fix: usize,
    timeout: i64,
    retries: u32,
    stabilize: Option<i64>,
    /// Makes the IDs of the nodes different in every run.
    salt: u64,
    results: Mutex<Results>,
}

/// The lookups of [`Lookups`] so far.
#[derive(Default)]
pub struct Results {
    pub ended: Vec<Outcome>,
    /// See the [module](self) on `ChordObserver`.
    pub given_up: usize,
}

/// A lookup that ended.
#[derive(Clone, Copy, Debug)]
pub struct Outcome {
    pub key: u64,
    /// The ID of the node that it ended at. `None` if no node knew a way.
    pub found: Option<u64>,
    /// This node is the successor of the key.
    pub correct: bool,
    pub hops: u32,
    pub latency: i64,
    pub requests: u32,
    pub timeouts: u32,
}

/// The state of a node.
#[derive(Clone, Default)]
pub struct Node {
    joined: bool,
    links: Links,
    requests: Vec<Request>,
    /// The ID of the next request.
    next_request: u32,
    next_finger: u8,
    /// Any other timer is one from before the node joined again.
    next_round: i64,
}

/// A request that waits for its answer.
#[derive(Clone)]
struct Request {
    id: u32,
    to: NodeId,
    sent: u32,
    purpose: Purpose,
}

#[derive(Clone)]
enum Purpose {
    /// The first successor before this one has just failed.
    Successor { failed: Option<NodeId> },
    Predecessor,
    Lookup(Box<Lookup>),
}

#[derive(Clone)]
struct Lookup {
    target: u64,
    goal: Goal,
    start: i64,
    /// The nodes that have answered and led here.
    path: Vec<NodeId>,
    /// The nodes that have not answered, and the contacts of a join that knew no way.
    avoid: Vec<NodeId>,
    /// The node that is asked is the successor of the target.
    last: bool,
    /// The node that is asked has answered before.
    again: bool,
    hops: u32,
    requests: u32,
    timeouts: u32,
}

#[derive(Clone)]
enum Goal {
    Measure { successor: NodeId },
    Join { contacts: Box<[NodeId]> },
    Finger(u8),
}

#[derive(Clone)]
pub enum Message {
    /// From [`Lookups`]: look up `key`, which belongs to `successor`.
    Lookup { key: u64, successor: NodeId },
    /// From [`Join`].
    Join { contacts: Box<[NodeId]> },
    Ask { id: u32, from: NodeId, question: Question },
    Answer { id: u32, answer: Answer },
    /// The sender may be the predecessor.
    Notify { from: NodeId },
    /// To a node that was the predecessor: `node` now is, and follows it.
    Successor { node: NodeId },
    /// To the neighbors of `node`, with those on its other side.
    Leave { node: NodeId, predecessor: Option<NodeId>, successors: Box<[NodeId]> },
    /// A timer for the answer to a request that was sent `sent` times.
    Timeout { id: u32, sent: u32 },
    /// A timer.
    Round,
}

#[derive(Clone)]
pub enum Question {
    Next { target: u64, avoid: Box<[NodeId]> },
    Links,
    Alive,
}

#[derive(Clone)]
pub enum Answer {
    Next(Option<Hop>),
    Links { predecessor: Option<NodeId>, successors: Box<[NodeId]> },
    Alive,
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Lookup { .. } => "protocols.chord.Lookup",
            Message::Join { .. } => "protocols.chord.Join",
            Message::Ask { .. } => "protocols.chord.Ask",
            Message::Answer { .. } => "protocols.chord.Answer",
            Message::Notify { .. } => "protocols.chord.Notify",
            Message::Successor { .. } => "protocols.chord.Successor",
            Message::Leave { .. } => "protocols.chord.Leave",
            Message::Timeout { .. } => "protocols.chord.Timeout",
            Message::Round => "protocols.chord.Round",
        }
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        match self {
            Message::Lookup { successor: node, .. }
            | Message::Notify { from: node }
            | Message::Successor { node }
            | Message::Answer { answer: Answer::Next(Some(Hop { node, .. })), .. } => visit(*node),
            Message::Join { contacts } => contacts.iter().copied().for_each(visit),
            Message::Ask { from, question, .. } => {
                visit(*from);
                if let Question::Next { avoid, .. } = question {
                    avoid.iter().copied().for_each(visit);
                }
            }
            Message::Answer { answer: Answer::Links { predecessor, successors }, .. } => {
                predecessor.iter().chain(successors).copied().for_each(visit)
            }
            Message::Leave { node, predecessor, successors } => {
                visit(*node);
                predecessor.iter().chain(successors).copied().for_each(visit);
            }
            Message::Answer { answer: Answer::Next(None) | Answer::Alive, .. }
            | Message::Timeout { .. }
            | Message::Round => {}
        }
    }

    fn held_while_down(&self) -> bool {
        matches!(self, Message::Join { .. })
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

impl Chord {
    pub fn new<R: SimRng>(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let name = format!("{prefix}.stabilize");
        let stabilize = match sim.config.contains(&name) {
            true => Some(positive_time(&name, sim)?),
            false => None,
        };
        Ok(Chord {
            successors: int_in(prefix, "successors", 20, 1..=i32::MAX, sim)? as usize,
            fix: if stabilize.is_some() { int_in(prefix, "fix", 1, 0..=i32::MAX, sim)? as usize } else { 0 },
            timeout: positive_time(&format!("{prefix}.timeout"), sim)?,
            retries: int_in(prefix, "retries", 0, 0..=i32::MAX, sim)? as u32,
            stabilize,
            salt: sim.rng.next_long() as u64,
            results: Mutex::default(),
        })
    }

    /// The Chord ID of a node.
    pub fn key(&self, node: NodeId, network: &Network) -> u64 {
        node_key(node, self.salt, network)
    }

    pub fn results(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap()
    }

    fn ask(&self, node: &mut Node, to: NodeId, purpose: Purpose, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let mut request = Request { id: node.next_request, to, sent: 0, purpose };
        node.next_request = node.next_request.wrapping_add(1);
        self.send(&mut request, ctx)?;
        node.requests.push(request);
        Ok(())
    }

    fn send(&self, request: &mut Request, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        request.sent += 1;
        let question = match &mut request.purpose {
            Purpose::Successor { .. } => Question::Links,
            Purpose::Predecessor => Question::Alive,
            Purpose::Lookup(lookup) => {
                lookup.requests += 1;
                match lookup.last {
                    true => Question::Alive,
                    false => Question::Next { target: lookup.target, avoid: lookup.avoid.as_slice().into() },
                }
            }
        };
        let &mut Request { id, to, sent, .. } = request;
        ctx.send(to, Message::Ask { id, from: ctx.node(), question })?;
        ctx.send_self(self.timeout, Message::Timeout { id, sent })
    }

    fn next(&self, node: &Node, target: u64, avoid: &[NodeId], ctx: &impl LocalCtx<Message>) -> Option<Hop> {
        let key = |other| self.key(other, ctx.network());
        node.links.next(ctx.node(), target, avoid, key).filter(|_| node.joined)
    }

    fn look_up(&self, node: &mut Node, target: u64, goal: Goal, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let lookup = Lookup {
            target,
            goal,
            start: ctx.time(),
            path: Vec::new(),
            avoid: Vec::new(),
            last: false,
            again: false,
            hops: 0,
            requests: 0,
            timeouts: 0,
        };
        self.first_hop(node, Box::new(lookup), ctx)
    }

    /// Starts a lookup, or starts it over without the nodes in `avoid`.
    fn first_hop(&self, node: &mut Node, lookup: Box<Lookup>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let hop = match &lookup.goal {
            Goal::Join { contacts } => {
                let contact = contacts.iter().find(|contact| !lookup.avoid.contains(contact));
                contact.map(|&node| Hop { node, last: false })
            }
            _ => self.next(node, lookup.target, &lookup.avoid, ctx),
        };
        match hop {
            Some(hop) => self.follow(node, lookup, hop, ctx.node(), ctx),
            None => self.finish(node, *lookup, None, ctx),
        }
    }

    /// Goes on with what `from` has answered.
    fn follow(
        &self,
        node: &mut Node,
        mut lookup: Box<Lookup>,
        hop: Hop,
        from: NodeId,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        if hop.last && (hop.node == from || hop.node == ctx.node()) {
            return self.finish(node, *lookup, Some(hop.node), ctx);
        }
        lookup.last = hop.last;
        lookup.again = false;
        self.ask(node, hop.node, Purpose::Lookup(lookup), ctx)
    }

    /// Asks the node that led to `failed` for another way.
    fn step_back(
        &self,
        node: &mut Node,
        mut lookup: Box<Lookup>,
        failed: NodeId,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        lookup.avoid.push(failed);
        let Some(previous) = lookup.path.pop() else {
            return self.first_hop(node, lookup, ctx);
        };
        lookup.last = false;
        lookup.again = true;
        self.ask(node, previous, Purpose::Lookup(lookup), ctx)
    }

    fn finish(
        &self,
        node: &mut Node,
        lookup: Lookup,
        found: Option<NodeId>,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        let network = ctx.network();
        match lookup.goal {
            Goal::Measure { successor } => {
                let found = found.map(|found| self.key(found, network));
                // a node that has joined since may be closer
                let farthest = distance(lookup.target, self.key(successor, network));
                let correct = found.is_some_and(|found| distance(lookup.target, found) <= farthest);
                let mut results = self.results();
                if !correct && !network.is_up(successor) {
                    results.given_up += 1;
                    return Ok(());
                }
                results.ended.push(Outcome {
                    key: lookup.target,
                    found,
                    correct,
                    hops: lookup.hops,
                    latency: ctx.time() - lookup.start,
                    requests: lookup.requests,
                    timeouts: lookup.timeouts,
                });
                Ok(())
            }
            Goal::Join { contacts } => match found.filter(|&found| found != ctx.node()) {
                Some(successor) => {
                    node.links.successors = vec![successor];
                    self.enter(node, ctx)
                }
                None => self.join_later(contacts, ctx),
            },
            Goal::Finger(i) => {
                if let Some(found) = found.filter(|&found| found != ctx.node()) {
                    node.links.set_finger(i, found);
                }
                Ok(())
            }
        }
    }

    /// Tries to join through other nodes. If all that are up have come later, nobody may be left in
    /// the ring, and the node starts a new one.
    fn join_later(&self, contacts: Box<[NodeId]>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let size = ctx.network().size();
        let drawn: Vec<_> = contacts.iter().map(|_| ctx.rng().next_int_bound(size as i32) as usize).collect();
        let network = ctx.network();
        let others = drawn.into_iter().map(|i| network.get(i)).filter(|&other| other != ctx.node());
        let others: Box<[_]> = others.collect();
        let older = |&other: &NodeId| network.is_up(other) && network.id(other) < network.id(ctx.node());
        let contacts = match network.nodes().iter().any(older) {
            false => Box::default(),
            true if others.is_empty() => contacts,
            true => others,
        };
        ctx.send_self(self.timeout, Message::Join { contacts })
    }

    /// The node knows its successor, or that there is none.
    fn enter(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.joined = true;
        self.round(node, ctx)
    }

    fn round(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let Some(period) = self.stabilize {
            let half = period / 2;
            let delay = (period - half).saturating_add(ctx.rng().next_long_bound(2 * half + 1));
            node.next_round = ctx.time().saturating_add(delay);
            ctx.send_self(delay, Message::Round)?;
        }
        self.stabilize(node, None, ctx)?;
        if let Some(predecessor) = node.links.predecessor {
            if !node.requests.iter().any(|r| matches!(r.purpose, Purpose::Predecessor)) {
                self.ask(node, predecessor, Purpose::Predecessor, ctx)?;
            }
        }
        self.fix_fingers(node, ctx)
    }

    /// Compares the links with those of the first successor.
    fn stabilize(&self, node: &mut Node, failed: Option<NodeId>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let under_way = node.requests.iter().any(|r| matches!(r.purpose, Purpose::Successor { .. }));
        match node.links.successors.first().or(node.links.lost.as_ref()) {
            Some(&successor) if !under_way => self.ask(node, successor, Purpose::Successor { failed }, ctx),
            _ => Ok(()),
        }
    }

    fn fix_fingers(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Some(&successor) = node.links.successors.first() else {
            return Ok(());
        };
        let own = self.key(ctx.node(), ctx.network());
        let first = Links::first_finger(own, self.key(successor, ctx.network()));
        node.links.fingers.retain(|&(i, _)| i >= first);
        // lookups can take longer than a round
        let finger = |r: &&Request| matches!(&r.purpose, Purpose::Lookup(l) if matches!(l.goal, Goal::Finger(_)));
        let under_way = node.requests.iter().filter(finger).count();
        for _ in under_way..self.fix.min(usize::from(64 - first)) {
            let i = if (first..64).contains(&node.next_finger) { node.next_finger } else { first };
            node.next_finger = i + 1;
            self.look_up(node, own.wrapping_add(1 << i), Goal::Finger(i), ctx)?;
        }
        Ok(())
    }

    fn question(&self, node: &mut Node, question: Question, ctx: &mut impl LocalCtx<Message>) -> SimResult<Answer> {
        Ok(match question {
            Question::Alive => Answer::Alive,
            Question::Links => Answer::Links {
                predecessor: node.links.predecessor,
                successors: node.links.successors.as_slice().into(),
            },
            Question::Next { target, avoid } => {
                let next = self.next(node, target, &avoid, ctx);
                if self.stabilize.is_some() && !avoid.is_empty() {
                    node.links.fingers.retain(|(_, finger)| !avoid.contains(finger));
                    if node.links.successors.first().is_some_and(|successor| avoid.contains(successor)) {
                        self.stabilize(node, None, ctx)?;
                    }
                }
                Answer::Next(next)
            }
        })
    }

    fn answer(&self, node: &mut Node, id: u32, answer: Answer, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Some(i) = node.requests.iter().position(|r| r.id == id) else {
            return Ok(());
        };
        let Request { to: from, purpose, .. } = node.requests.swap_remove(i);
        match (purpose, answer) {
            (Purpose::Successor { failed }, Answer::Links { predecessor, successors }) => {
                if node.links.successors.first().or(node.links.lost.as_ref()) != Some(&from) {
                    return Ok(());
                }
                node.links.lost = None;
                let key = |other| self.key(other, ctx.network());
                let own = key(ctx.node());
                let closer = predecessor
                    .filter(|&other| between(own, key(other), key(from)) && Some(other) != failed);
                let list = closer.into_iter().chain([from]).chain(successors);
                node.links.set_successors(list, self.successors, own, key);
                match closer {
                    Some(_) => self.stabilize(node, None, ctx),
                    None => ctx.send(from, Message::Notify { from: ctx.node() }),
                }
            }
            (Purpose::Lookup(mut lookup), answer) => {
                lookup.hops += u32::from(!lookup.last && !lookup.again);
                match answer {
                    Answer::Next(Some(hop)) => {
                        lookup.path.push(from);
                        self.follow(node, lookup, hop, from, ctx)
                    }
                    Answer::Next(None) if matches!(lookup.goal, Goal::Join { .. }) => {
                        let contact = lookup.path.first().copied().unwrap_or(from);
                        lookup.path.clear();
                        self.step_back(node, lookup, contact, ctx)
                    }
                    Answer::Next(None) => self.finish(node, *lookup, None, ctx),
                    _ => self.finish(node, *lookup, Some(from), ctx),
                }
            }
            _ => Ok(()),
        }
    }

    fn timeout(&self, node: &mut Node, id: u32, sent: u32, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Some(i) = node.requests.iter().position(|r| r.id == id && r.sent == sent) else {
            return Ok(());
        };
        let request = &mut node.requests[i];
        if let Purpose::Lookup(lookup) = &mut request.purpose {
            lookup.timeouts += 1;
        }
        if sent <= self.retries {
            return self.send(request, ctx);
        }
        let Request { to: failed, purpose, .. } = node.requests.swap_remove(i);
        if self.stabilize.is_some() {
            node.links.remove(failed);
        }
        match purpose {
            Purpose::Successor { .. } if !node.links.successors.is_empty() => {
                self.stabilize(node, Some(failed), ctx)
            }
            Purpose::Lookup(lookup) => self.step_back(node, lookup, failed, ctx),
            _ => Ok(()),
        }
    }

    fn notify(&self, node: &mut Node, from: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let key = |other| self.key(other, ctx.network());
        let old = node.links.predecessor;
        if !node.joined || old.is_some_and(|old| !between(key(old), key(from), key(ctx.node()))) {
            return Ok(());
        }
        node.links.predecessor = Some(from);
        if node.links.successors.is_empty() {
            node.links.successors.push(from);
            node.links.lost = None;
        }
        match old {
            Some(old) => ctx.send(old, Message::Successor { node: from }),
            None => Ok(()),
        }
    }

    /// Takes in a node that has joined right after this one.
    fn new_successor(&self, node: &mut Node, other: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let key = |other| self.key(other, ctx.network());
        let own = key(ctx.node());
        match node.links.successors.first() {
            Some(&successor) if between(own, key(other), key(successor)) => {
                node.links.successors.insert(0, other);
                node.links.successors.truncate(self.successors);
                self.stabilize(node, None, ctx)
            }
            _ => Ok(()),
        }
    }

    fn neighbor_leaves(
        &self,
        node: &mut Node,
        other: NodeId,
        predecessor: Option<NodeId>,
        successors: &[NodeId],
        ctx: &impl LocalCtx<Message>,
    ) {
        let links = &mut node.links;
        links.fingers.retain(|&(_, finger)| finger != other);
        if links.predecessor == Some(other) {
            links.predecessor = predecessor.filter(|&predecessor| predecessor != ctx.node());
        }
        if let Some(i) = links.successors.iter().position(|&successor| successor == other) {
            let list = [&links.successors[..i], successors].concat();
            let key = |other| self.key(other, ctx.network());
            links.set_successors(list, self.successors, key(ctx.node()), key);
        }
    }

    fn join(&self, node: &mut Node, contacts: Box<[NodeId]>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.give_up(node);
        *node = Node { next_request: node.next_request, ..Node::default() };
        if contacts.is_empty() {
            return self.enter(node, ctx);
        }
        let own = self.key(ctx.node(), ctx.network());
        self.look_up(node, own, Goal::Join { contacts }, ctx)
    }

    /// Forgets the lookups of a node that leaves or starts over.
    fn give_up(&self, node: &mut Node) {
        let measured =
            |r: &Request| matches!(&r.purpose, Purpose::Lookup(l) if matches!(l.goal, Goal::Measure { .. }));
        self.results().given_up += node.requests.drain(..).filter(measured).count();
    }
}

impl LocalProtocol for Chord {
    type Node = Node;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        "protocols.chord.Chord"
    }

    fn message(&self, node: &mut Node, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        match message {
            Message::Lookup { key, successor } => self.look_up(node, key, Goal::Measure { successor }, ctx),
            Message::Join { contacts } => self.join(node, contacts, ctx),
            Message::Ask { id, from, question } => {
                let answer = self.question(node, question, ctx)?;
                ctx.send(from, Message::Answer { id, answer })
            }
            Message::Answer { id, answer } => self.answer(node, id, answer, ctx),
            Message::Notify { from } => self.notify(node, from, ctx),
            Message::Successor { node: other } => self.new_successor(node, other, ctx),
            Message::Leave { node: other, predecessor, successors } => {
                self.neighbor_leaves(node, other, predecessor, &successors, ctx);
                Ok(())
            }
            Message::Timeout { id, sent } => self.timeout(node, id, sent, ctx),
            Message::Round if node.next_round == ctx.time() => self.round(node, ctx),
            Message::Round => Ok(()),
        }
    }

    fn node_refs(node: &Node, visit: &mut dyn FnMut(NodeId)) {
        node.links.visit(visit);
        for request in &node.requests {
            visit(request.to);
            match &request.purpose {
                Purpose::Successor { failed } => failed.iter().copied().for_each(&mut *visit),
                Purpose::Predecessor => {}
                Purpose::Lookup(lookup) => {
                    lookup.path.iter().chain(&lookup.avoid).copied().for_each(&mut *visit);
                    match &lookup.goal {
                        Goal::Measure { successor } => visit(*successor),
                        Goal::Join { contacts } => contacts.iter().copied().for_each(&mut *visit),
                        Goal::Finger(_) => {}
                    }
                }
            }
        }
    }

    fn on_kill(&self, node: &mut Node) {
        self.give_up(node);
        *node = Node::default();
    }

    fn on_down(&self, node: &mut Node, _: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let is_join =
            |r: &Request| matches!(&r.purpose, Purpose::Lookup(l) if matches!(l.goal, Goal::Join { .. }));
        let join = node.requests.iter().position(is_join).map(|i| node.requests.swap_remove(i));
        self.give_up(node);
        node.requests.extend(join);
        Ok(())
    }

    fn on_up(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let Some(Request { purpose: Purpose::Lookup(lookup), .. }) = node.requests.pop() {
            if let Goal::Join { contacts } = lookup.goal {
                return self.join(node, contacts, ctx);
            }
        }
        if !node.joined || self.stabilize.is_none() {
            return Ok(());
        }
        let links = &node.links;
        if links.predecessor.is_none() && links.successors.is_empty() && links.lost.is_none() {
            // it was alone, and others may have started a ring without it
            let size = ctx.network().size() as i32;
            let drawn: Vec<_> = (0..CONTACTS).map(|_| ctx.rng().next_int_bound(size) as usize).collect();
            let network = ctx.network();
            let others = drawn.into_iter().map(|i| network.get(i));
            let contacts: Box<[_]> = others.filter(|&other| other != ctx.node() && network.is_up(other)).collect();
            return self.join(node, contacts, ctx);
        }
        self.round(node, ctx)
    }
}

/// How many nodes a node asks that comes back and knows no other.
const CONTACTS: usize = 3;
