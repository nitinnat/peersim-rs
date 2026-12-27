//! GossipSub, the publish/subscribe protocol of libp2p, event-driven, and flooding to compare it
//! with.
//!
//! It follows the libp2p specifications [gossipsub v1.0] and [v1.1], and D. Vyzovitis, Y. Napora,
//! D. McCormick, D. Dias and Y. Psaras, "GossipSub: Attack-Resilient Message Propagation in the
//! Filecoin and ETH2.0 Networks" ([arXiv:2007.02754]). Every node that subscribes to the topic
//! keeps mesh links to about `d` of its connections and forwards each new message on them. In
//! every heartbeat it also tells some other connections the IDs of recent messages (`IHAVE`), and
//! they ask for those that they miss (`IWANT`).
//!
//! ```text
//! peersim crates/peersim-protocols/configs/gossipsub.txt
//! peersim crates/peersim-protocols/configs/gossipsub.txt protocol.pubsub=FloodSub
//! peersim crates/peersim-protocols/configs/gossipsub_churn.txt
//! ```
//!
//! # `GossipSub`
//!
//! The protocol, with one topic. Several topics are several protocols. Times are in the unit of
//! the transport.
//!
//! | Parameter | Meaning | Default |
//! | --- | --- | --- |
//! | `linkable` | The nodes that a node connects to when it joins. Connections have no direction | |
//! | `transport` | Any transport | |
//! | `heartbeat` | Time between heartbeats, 1 second in libp2p | |
//! | `d` | Mesh links that a node wants | 6 |
//! | `d_low`, `d_high` | A node adds links up to `d` if it has fewer than `d_low`, and removes links down to `d` if it has more than `d_high` | 2/3 `d`, 2 `d` |
//! | `d_lazy` | Fewest nodes to send an `IHAVE` to per heartbeat | `d` |
//! | `gossip_factor` | v1.1: the share of the connections outside the mesh that get an `IHAVE`, if that is more than `d_lazy` | 0.25 |
//! | `mcache_len` | Heartbeats for which a node can answer an `IWANT` for a message | 5 |
//! | `mcache_gossip` | Heartbeats in which it announces the message | 3 |
//! | `seen_ttl` | How long it remembers that it had a message. There is no limit to their number | 120 heartbeats |
//! | `flood_publish` | v1.1: a node sends its own messages to all connections, not only to the mesh or fanout | true |
//! | `fanout_ttl` | Without `flood_publish`: how long a node that is not subscribed keeps the `d` nodes it publishes to | 60 heartbeats |
//! | `backoff` | v1.1: how long two nodes stay without a mesh link after a `PRUNE` | 60 heartbeats |
//! | `px` | v1.1: connections to name in a `PRUNE` for peer exchange | 0 |
//! | `detect` | How long a node keeps a connection to a node that is down. It notices in a heartbeat | 0 |
//! | `deadline` | Observers count messages that arrive within this time | 10 heartbeats |
//!
//! `gossip_factor 0`, `flood_publish false` and `backoff 0` give v1.0.
//!
//! `FloodSub` sends every new message to all connections with subscribers. It uses only
//! `linkable`, `transport`, `heartbeat`, `seen_ttl`, `detect` and `deadline`, and works with the
//! same controls.
//!
//! Both are a [`LocalProtocol`], so they also run in time windows (`simulation.threads=1`).
//!
//! # Building the network
//!
//! | Component | Used as | Parameters |
//! | --- | --- | --- |
//! | `GossipSubJoin` | initializer | `protocol`, `within`, `subscribers`. The nodes join one after the other during the time `within` (default 0), evenly spaced. |
//! | `GossipSubJoin` | node initializer, as in `control.churn.init.1` of `DynamicNetwork` | `protocol`, `subscribers`. The new node joins at once. |
//! | `GossipSubSwitch` | control | `protocol`, `count` (default 1). In each run, `count` random nodes subscribe, or unsubscribe if they were subscribed. |
//!
//! The initializers of the `linkable` come first. Every joining node is subscribed with the
//! probability `subscribers` (default 1). The others can still publish.
//!
//! A node connects by a message and its answer, and tries again in every heartbeat until the
//! other one answers. Its first heartbeat is at a random time within one period, and this is when
//! it builds its mesh.
//!
//! A node that was down (not removed) joins again with an empty state as soon as it is back up, and
//! is subscribed if it was before. This needs a control that uses [`Sim::set_up`], such as
//! `RandomOutages` or `MassCrash`. [`Network::set_up`] does not tell the node, which then joins at
//! the first message that it gets after it has missed a heartbeat, if there is one.
//!
//! # Measuring
//!
//! | Component | Parameters and output |
//! | --- | --- |
//! | `GossipSubPublish` | `protocol`, `count` (default 1), `publishers` (default all). In each run, `count` random nodes among the first `publishers` of the network publish a message each. |
//! | `GossipSubObserver` | `protocol`. The messages whose deadline has passed since its last run, and the control messages since then. |
//! | `GossipSubMesh` | `protocol`. The state of the mesh. |
//!
//! A message should reach all nodes that are subscribed when it is published, except those that
//! leave or unsubscribe before the deadline without having got it. Nodes that miss it and are down
//! when a `GossipSubPublish` or `GossipSubObserver` first runs after the deadline do not count
//! either. If the publisher goes down or leaves at the very time of publishing, nobody gets the
//! message.
//!
//! `GossipSubObserver` prints its name, the time and these values, separated by spaces. The names
//! are those of the columns in a table written with `--results`.
//!
//! | Column | Value |
//! | --- | --- |
//! | `messages` | Messages whose deadline has passed |
//! | `delivery` | The share of the nodes they should reach that got them |
//! | `complete` | The share of messages that reached all of these nodes |
//! | `hops`, `max_hops` | Mean and most hops of a delivery. An answer to an `IWANT` is one hop |
//! | `latency` | Mean time from publishing to a delivery |
//! | `latency_median`, `latency_p99`, `max_latency` | Its median, 99th percentile and maximum |
//! | `duplicates` | Copies that came to nodes that had the message, per delivery |
//! | `pulled` | The share of deliveries by `IWANT` |
//! | `grafts`, `prunes`, `ihaves`, `iwants` | Control messages of each kind that a node sends per heartbeat |
//!
//! `NaN` means that there was nothing to measure.
//!
//! `GossipSubMesh` does the same with:
//!
//! | Column | Value |
//! | --- | --- |
//! | `subscribers` | Nodes that are up and subscribed. The other columns are about them |
//! | `connections` | Mean connections per node |
//! | `degree`, `min_degree`, `max_degree` | Mesh links per node |
//! | `mutual` | The share of mesh links that the other end has too |
//!
//! # Left out, and differences
//!
//! - Peer scoring, and with it opportunistic grafting, the thresholds for gossip and publishing,
//!   outbound quotas (`D_out`) and the limits against spam. They defend against attackers, and
//!   there are none here. Explicit peering agreements are missing too.
//! - Messages have no size, and nodes no bandwidth and no time for validation. Control messages
//!   are sent on their own, not piggybacked.
//! - A message does not carry its publisher, so a node that got it from another one can send it
//!   back to the publisher.
//! - libp2p uses reliable connections. With a transport that loses messages, control messages are
//!   lost too. A lost `GRAFT` or `PRUNE`, or a node that was down, leaves mesh links in one
//!   direction, which nothing in the specification repairs. `mutual` shows how many there are.
//! - There is no peer discovery besides `linkable` and peer exchange. A pruned node connects to
//!   the nodes that a `PRUNE` names only until it has `d` connections that it may graft, so that
//!   connections do not pile up.
//!
//! [gossipsub v1.0]: https://github.com/libp2p/specs/blob/master/pubsub/gossipsub/gossipsub-v1.0.md
//! [v1.1]: https://github.com/libp2p/specs/blob/master/pubsub/gossipsub/gossipsub-v1.1.md
//! [arXiv:2007.02754]: https://arxiv.org/abs/2007.02754

mod controls;
mod results;

use crate::kademlia::{int_in, positive_time};
use peersim_core::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

pub use controls::{Join, Mesh, Observer, Publish, Switch};
pub use results::{Results, Totals};

pub(crate) fn register<R: SimRng>(registry: &mut Registry<R>) {
    registry.protocol("protocols.gossipsub.GossipSub", |prefix, sim| {
        Ok(Box::new(Local::new(GossipSub::new(prefix, false, sim)?, Node::default())))
    });
    registry.protocol("protocols.gossipsub.FloodSub", |prefix, sim| {
        Ok(Box::new(Local::new(GossipSub::new(prefix, true, sim)?, Node::default())))
    });
    registry.control("protocols.gossipsub.GossipSubJoin", |prefix, sim| {
        Ok(Box::new(Join::all(prefix, sim)?))
    });
    registry.node_initializer("protocols.gossipsub.GossipSubJoin", |prefix, sim| {
        Ok(Box::new(Join::one(prefix, sim)?))
    });
    registry.control("protocols.gossipsub.GossipSubPublish", |prefix, sim| {
        Ok(Box::new(Publish::new(prefix, sim)?))
    });
    registry.control("protocols.gossipsub.GossipSubSwitch", |prefix, sim| {
        Ok(Box::new(Switch::new(prefix, sim)?))
    });
    registry.control("protocols.gossipsub.GossipSubObserver", |prefix, sim| {
        Ok(Box::new(Observer::new(prefix, sim)?))
    });
    registry.control("protocols.gossipsub.GossipSubMesh", |prefix, sim| {
        Ok(Box::new(Mesh::new(prefix, sim)?))
    });
}

/// The protocol, in a [`Local`]. See the [module](self).
pub struct GossipSub {
    /// `FloodSub`.
    flood: bool,
    heartbeat: i64,
    d: usize,
    d_low: usize,
    d_high: usize,
    d_lazy: usize,
    gossip_factor: f64,
    mcache_len: usize,
    mcache_gossip: usize,
    seen_ttl: i64,
    flood_publish: bool,
    fanout_ttl: i64,
    backoff: i64,
    px: usize,
    detect: i64,
    deadline: i64,
    results: Mutex<Results>,
}

/// The state of a node.
#[derive(Clone, Default)]
pub struct Node {
    joined: bool,
    subscribed: bool,
    slot: usize,
    /// Any other timer is one from before the node joined again.
    next_heartbeat: i64,
    peers: Vec<Peer>,
    /// When the fanout ends unless the node publishes again.
    fanout_until: i64,
    seen: Seen,
    /// The messages of each heartbeat, the latest first.
    mcache: VecDeque<Vec<Cached>>,
}

#[derive(Clone)]
struct Peer {
    node: NodeId,
    /// False until the other end has answered.
    connected: bool,
    subscribed: bool,
    link: Link,
    /// No `GRAFT` before this time.
    backoff: i64,
    /// The heartbeat that found it down.
    down_since: Option<i64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Link {
    None,
    Mesh,
    Fanout,
}

#[derive(Clone)]
struct Cached {
    id: u32,
    /// From the publisher to this node.
    hops: u32,
}

impl Peer {
    fn new(node: NodeId) -> Self {
        Peer {
            node,
            connected: false,
            subscribed: false,
            link: Link::None,
            backoff: i64::MIN,
            down_since: None,
        }
    }

    fn on_topic(&self) -> bool {
        self.connected && self.subscribed
    }
}

/// The IDs of messages that a node had. They are consecutive numbers, so a bit each is enough.
#[derive(Clone, Default)]
struct Seen {
    /// The first ID in `words`, divided by 64.
    start: u32,
    /// When an ID was last added, and the 64 IDs.
    words: VecDeque<(i64, u64)>,
}

impl Seen {
    fn contains(&self, id: u32) -> bool {
        let word = (id / 64).checked_sub(self.start).and_then(|i| self.words.get(i as usize));
        word.is_some_and(|(_, bits)| bits >> (id % 64) & 1 == 1)
    }

    /// Whether it was new.
    fn insert(&mut self, id: u32, now: i64) -> bool {
        if self.contains(id) {
            return false;
        }
        let word = id / 64;
        if self.words.is_empty() {
            self.start = word;
        }
        while word < self.start {
            self.words.push_front((now, 0));
            self.start -= 1;
        }
        let i = (word - self.start) as usize;
        while self.words.len() <= i {
            self.words.push_back((now, 0));
        }
        self.words[i].0 = now;
        self.words[i].1 |= 1 << (id % 64);
        true
    }

    /// Forgets IDs that were all added before `time`.
    fn expire(&mut self, time: i64) {
        while self.words.front().is_some_and(|&(added, _)| added < time) {
            self.words.pop_front();
            self.start += 1;
        }
    }
}

#[derive(Clone)]
pub enum Message {
    /// From [`Join`].
    Join { subscribe: bool },
    /// From [`Publish`].
    Publish { id: u32 },
    /// From [`Switch`].
    Switch,
    /// A timer.
    Heartbeat,
    /// Opens a connection, answers that, or announces a change.
    Hello { from: NodeId, subscribed: bool, answer: bool },
    /// The full message.
    Data { from: NodeId, id: u32, hops: u32, pulled: bool },
    Graft { from: NodeId },
    Prune { from: NodeId, peers: Box<[NodeId]> },
    IHave { from: NodeId, ids: Arc<[u32]> },
    IWant { from: NodeId, ids: Box<[u32]> },
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Join { .. } => "protocols.gossipsub.Join",
            Message::Publish { .. } => "protocols.gossipsub.Publish",
            Message::Switch => "protocols.gossipsub.Switch",
            Message::Heartbeat => "protocols.gossipsub.Heartbeat",
            Message::Hello { .. } => "protocols.gossipsub.Hello",
            Message::Data { .. } => "protocols.gossipsub.Data",
            Message::Graft { .. } => "protocols.gossipsub.Graft",
            Message::Prune { .. } => "protocols.gossipsub.Prune",
            Message::IHave { .. } => "protocols.gossipsub.IHave",
            Message::IWant { .. } => "protocols.gossipsub.IWant",
        }
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        match self {
            Message::Join { .. } | Message::Publish { .. } | Message::Switch | Message::Heartbeat => {}
            Message::Prune { from, peers } => {
                visit(*from);
                peers.iter().copied().for_each(visit);
            }
            Message::Hello { from, .. }
            | Message::Data { from, .. }
            | Message::Graft { from }
            | Message::IHave { from, .. }
            | Message::IWant { from, .. } => visit(*from),
        }
    }

    fn held_while_down(&self) -> bool {
        matches!(self, Message::Join { .. })
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

/// A parameter from 0 to 1.
fn share<R: SimRng>(prefix: &str, name: &str, default: f64, sim: &Sim<R>) -> SimResult<f64> {
    let name = format!("{prefix}.{name}");
    match sim.config.get_double_or(&name, default)? {
        value if (0.0..=1.0).contains(&value) => Ok(value),
        _ => Err(SimError::illegal_parameter(name, "must be from 0 to 1")),
    }
}

/// Up to `count` random peers that `usable` accepts, as positions in `peers`.
fn pick(peers: &[Peer], count: usize, rng: &mut impl RandomSource, usable: impl Fn(&Peer) -> bool) -> Vec<usize> {
    let mut found: Vec<_> = (0..peers.len()).filter(|&i| usable(&peers[i])).collect();
    let count = count.min(found.len());
    for i in 0..count {
        let j = i + rng.next_int_bound((found.len() - i) as i32) as usize;
        found.swap(i, j);
    }
    found.truncate(count);
    found
}

impl Node {
    /// The connection to `node`, which is new if the other end knows it and this one does not.
    fn peer(&mut self, node: NodeId) -> &mut Peer {
        let i = self.peers.iter().position(|peer| peer.node == node).unwrap_or_else(|| {
            self.peers.push(Peer::new(node));
            self.peers.len() - 1
        });
        let peer = &mut self.peers[i];
        peer.connected = true;
        peer
    }

    fn count(&self, link: Link) -> usize {
        self.peers.iter().filter(|peer| peer.link == link).count()
    }

    fn cache(&mut self, id: u32, hops: u32) {
        if let Some(latest) = self.mcache.front_mut() {
            latest.push(Cached { id, hops });
        }
    }
}

impl GossipSub {
    pub fn new<R: SimRng>(prefix: &str, flood: bool, sim: &Sim<R>) -> SimResult<Self> {
        let heartbeat = positive_time(&format!("{prefix}.heartbeat"), sim)?;
        let count = |name, default: usize, min| {
            if flood {
                return Ok(default);
            }
            let default = default.min(i32::MAX as usize) as i32;
            Ok::<_, SimError>(int_in(prefix, name, default, min..=i32::MAX, sim)? as usize)
        };
        let time = |name, heartbeats: i64, min: i64| {
            let name = format!("{prefix}.{name}");
            match sim.config.get_long_or(&name, heartbeat.saturating_mul(heartbeats))? {
                time if time >= min => Ok(time),
                _ => Err(SimError::illegal_parameter(name, format!("must be at least {min}"))),
            }
        };
        let d = count("d", 6, 1)?;
        let d_low = count("d_low", (2 * d).div_ceil(3), 0)?;
        let d_high = count("d_high", 2 * d, 1)?;
        if d_low > d {
            return Err(SimError::illegal_parameter(format!("{prefix}.d_low"), "must not be larger than d"));
        }
        if d_high < d {
            return Err(SimError::illegal_parameter(format!("{prefix}.d_high"), "must not be smaller than d"));
        }
        let mcache_len = count("mcache_len", 5, 1)?;
        let mcache_gossip = count("mcache_gossip", 3.min(mcache_len), 0)?;
        if mcache_gossip > mcache_len {
            let name = format!("{prefix}.mcache_gossip");
            return Err(SimError::illegal_parameter(name, "must not be larger than mcache_len"));
        }
        let flood_publish = flood || sim.config.get_boolean_or(&format!("{prefix}.flood_publish"), true)?;
        Ok(GossipSub {
            flood,
            heartbeat,
            d,
            d_low,
            d_high,
            d_lazy: count("d_lazy", d, 0)?,
            gossip_factor: if flood { 0.0 } else { share(prefix, "gossip_factor", 0.25, sim)? },
            mcache_len,
            mcache_gossip,
            // a node must not ask for a message again that it can still announce itself
            seen_ttl: time("seen_ttl", 120.max(mcache_len as i64), heartbeat.saturating_mul(mcache_len as i64))?,
            flood_publish,
            fanout_ttl: if flood_publish { 0 } else { time("fanout_ttl", 60, 1)? },
            backoff: if flood { 0 } else { time("backoff", 60, 0)? },
            px: count("px", 0, 0)?,
            detect: time("detect", 0, 0)?,
            deadline: time("deadline", 10, 1)?,
            results: Mutex::default(),
        })
    }

    pub fn results(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap()
    }

    fn join(&self, node: &mut Node, subscribe: bool, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.on_kill(node);
        node.joined = true;
        node.subscribed = subscribe;
        node.slot = ctx.node().slot();
        node.mcache.push_front(Vec::new());
        for i in 0..ctx.degree()? {
            self.connect(node, ctx.neighbor(i)?, ctx)?;
        }
        let delay = 1 + ctx.rng().next_long_bound(self.heartbeat);
        self.schedule_heartbeat(node, delay, ctx)
    }

    fn schedule_heartbeat(&self, node: &mut Node, delay: i64, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.next_heartbeat = ctx.time().saturating_add(delay);
        ctx.send_self(delay, Message::Heartbeat)
    }

    fn hello(&self, node: &Node, to: NodeId, answer: bool, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        ctx.send(to, Message::Hello { from: ctx.node(), subscribed: node.subscribed, answer })
    }

    fn connect(&self, node: &mut Node, to: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let known = to == ctx.node() || node.peers.iter().any(|peer| peer.node == to);
        if known || !ctx.network().is_up(to) {
            return Ok(());
        }
        node.peers.push(Peer::new(to));
        self.hello(node, to, true, ctx)
    }

    /// Whether this node may ask for a mesh link. The heartbeat on top of the backoff is for the
    /// time that the `PRUNE` took.
    fn can_graft(&self, peer: &Peer, now: i64) -> bool {
        let slack = if self.backoff > 0 { self.heartbeat } else { 0 };
        peer.on_topic() && peer.link != Link::Mesh && now >= peer.backoff.saturating_add(slack)
    }

    fn graft(&self, node: &mut Node, i: usize, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.peers[i].link = Link::Mesh;
        self.results().totals.grafts += 1;
        ctx.send(node.peers[i].node, Message::Graft { from: ctx.node() })
    }

    /// Adds mesh links until there are `d`.
    fn fill_mesh(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let missing = self.d.saturating_sub(node.count(Link::Mesh));
        let now = ctx.time();
        let chosen = pick(&node.peers, missing, ctx.rng(), |peer| self.can_graft(peer, now));
        chosen.into_iter().try_for_each(|i| self.graft(node, i, ctx))
    }

    /// Adds nodes to publish to until there are `d`.
    fn fill_fanout(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) {
        let missing = self.d.saturating_sub(node.count(Link::Fanout));
        for i in pick(&node.peers, missing, ctx.rng(), |peer| peer.on_topic() && peer.link == Link::None) {
            node.peers[i].link = Link::Fanout;
        }
    }

    /// Sends a `PRUNE` with up to `px` other nodes.
    fn prune(&self, node: &mut Node, i: usize, px: usize, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let to = node.peers[i].node;
        node.peers[i].link = Link::None;
        node.peers[i].backoff = ctx.time().saturating_add(self.backoff);
        let others = pick(&node.peers, px, ctx.rng(), |peer| {
            peer.on_topic() && peer.node != to && peer.down_since.is_none()
        });
        let peers = others.into_iter().map(|i| node.peers[i].node).collect();
        self.results().totals.prunes += 1;
        ctx.send(to, Message::Prune { from: ctx.node(), peers })
    }

    fn switch(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.subscribed = !node.subscribed;
        if !node.subscribed {
            self.results().leave(node.slot, self.deadline);
            for i in 0..node.peers.len() {
                if node.peers[i].link == Link::Mesh {
                    self.prune(node, i, 0, ctx)?;
                }
            }
        }
        for peer in node.peers.iter().filter(|peer| peer.connected) {
            self.hello(node, peer.node, false, ctx)?;
        }
        if node.subscribed && !self.flood {
            let now = ctx.time();
            for i in 0..node.peers.len() {
                if node.peers[i].link == Link::Fanout {
                    node.peers[i].link = Link::None;
                    if self.can_graft(&node.peers[i], now) {
                        self.graft(node, i, ctx)?;
                    }
                }
            }
            self.fill_mesh(node, ctx)?;
        }
        Ok(())
    }

    fn publish(&self, node: &mut Node, id: u32, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.seen.insert(id, ctx.time());
        if !self.flood {
            node.cache(id, 0);
        }
        let link = if node.subscribed { Link::Mesh } else { Link::Fanout };
        if !self.flood_publish && !node.subscribed {
            node.fanout_until = ctx.time().saturating_add(self.fanout_ttl);
            if node.count(Link::Fanout) == 0 {
                self.fill_fanout(node, ctx);
            }
        }
        let to = node.peers.iter().filter(|peer| (self.flood_publish && peer.on_topic()) || peer.link == link);
        for peer in to {
            ctx.send(peer.node, Message::Data { from: ctx.node(), id, hops: 1, pulled: false })?;
        }
        Ok(())
    }

    fn data(
        &self,
        node: &mut Node,
        (from, id, hops, pulled): (NodeId, u32, u32, bool),
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        let now = ctx.time();
        if !node.seen.insert(id, now) {
            self.results().duplicate(id, now, self.deadline);
            return Ok(());
        }
        if !node.subscribed {
            return Ok(());
        }
        self.results().delivered(id, node.slot, hops, pulled, now, self.deadline);
        if !self.flood {
            node.cache(id, hops);
        }
        let to = node.peers.iter().filter(|peer| {
            peer.node != from && (peer.link == Link::Mesh || (self.flood && peer.on_topic()))
        });
        for peer in to {
            ctx.send(peer.node, Message::Data { from: ctx.node(), id, hops: hops + 1, pulled: false })?;
        }
        Ok(())
    }

    fn heartbeat(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.schedule_heartbeat(node, self.heartbeat, ctx)?;
        let now = ctx.time();
        self.results().heartbeat(now);
        node.seen.expire(now.saturating_sub(self.seen_ttl));
        node.peers.retain_mut(|peer| {
            if ctx.network().is_up(peer.node) {
                peer.down_since = None;
                return true;
            }
            now - *peer.down_since.get_or_insert(now) < self.detect
        });
        for peer in node.peers.iter().filter(|peer| !peer.connected) {
            self.hello(node, peer.node, true, ctx)?;
        }
        if self.flood {
            return Ok(());
        }
        if node.subscribed {
            let degree = node.count(Link::Mesh);
            if degree < self.d_low {
                self.fill_mesh(node, ctx)?;
            } else if degree > self.d_high {
                for i in pick(&node.peers, degree - self.d, ctx.rng(), |peer| peer.link == Link::Mesh) {
                    self.prune(node, i, self.px, ctx)?;
                }
            }
        } else if node.count(Link::Fanout) > 0 {
            if now > node.fanout_until {
                node.peers.iter_mut().for_each(|peer| peer.link = Link::None);
            } else {
                self.fill_fanout(node, ctx);
            }
        }
        self.gossip(node, ctx)?;
        node.mcache.push_front(Vec::new());
        node.mcache.truncate(self.mcache_len);
        Ok(())
    }

    /// Announces the recent messages. A node that only publishes does so to help its fanout, so
    /// it does not if it floods.
    fn gossip(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let recent = node.mcache.iter().take(self.mcache_gossip).flatten();
        let ids: Arc<[u32]> = recent.map(|cached| cached.id).collect();
        if ids.is_empty() || (!node.subscribed && node.count(Link::Fanout) == 0) {
            return Ok(());
        }
        let usable = |peer: &Peer| peer.on_topic() && peer.link == Link::None;
        let share = self.gossip_factor * node.peers.iter().filter(|peer| usable(peer)).count() as f64;
        let chosen = pick(&node.peers, self.d_lazy.max(share as usize), ctx.rng(), usable);
        self.results().totals.ihaves += chosen.len() as u64;
        for i in chosen {
            ctx.send(node.peers[i].node, Message::IHave { from: ctx.node(), ids: ids.clone() })?;
        }
        Ok(())
    }
}

impl LocalProtocol for GossipSub {
    type Node = Node;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        match self.flood {
            true => "protocols.gossipsub.FloodSub",
            false => "protocols.gossipsub.GossipSub",
        }
    }

    fn message(&self, node: &mut Node, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let Message::Join { subscribe } = message {
            return self.join(node, subscribe, ctx);
        }
        if !node.joined {
            return Ok(());
        }
        if ctx.time() > node.next_heartbeat {
            self.join(node, node.subscribed, ctx)?;
        }
        match message {
            Message::Join { .. } => Ok(()),
            Message::Publish { id } => self.publish(node, id, ctx),
            Message::Switch => self.switch(node, ctx),
            Message::Heartbeat if node.next_heartbeat == ctx.time() => self.heartbeat(node, ctx),
            Message::Heartbeat => Ok(()),
            Message::Hello { from, subscribed, answer } => {
                let peer = node.peer(from);
                peer.subscribed = subscribed;
                if !subscribed {
                    peer.link = Link::None;
                }
                if answer {
                    self.hello(node, from, false, ctx)?;
                }
                Ok(())
            }
            Message::Data { from, id, hops, pulled } => self.data(node, (from, id, hops, pulled), ctx),
            Message::Graft { from } => {
                let accept = node.subscribed && !self.flood;
                let peer = node.peer(from);
                peer.subscribed = true;
                if accept && ctx.time() >= peer.backoff {
                    peer.link = Link::Mesh;
                    return Ok(());
                }
                match node.peers.iter().position(|peer| peer.node == from) {
                    Some(i) => self.prune(node, i, 0, ctx),
                    None => Ok(()),
                }
            }
            Message::Prune { from, peers } => {
                let now = ctx.time();
                let peer = node.peer(from);
                peer.link = Link::None;
                peer.backoff = now.saturating_add(self.backoff);
                let usable = |peer: &&Peer| peer.link == Link::Mesh || self.can_graft(peer, now);
                let missing = self.d.saturating_sub(node.peers.iter().filter(usable).count());
                peers.iter().take(missing).try_for_each(|&peer| self.connect(node, peer, ctx))
            }
            Message::IHave { from, ids } => {
                let wanted: Box<[u32]> = ids.iter().copied().filter(|&id| !node.seen.contains(id)).collect();
                if !node.subscribed || wanted.is_empty() {
                    return Ok(());
                }
                self.results().totals.iwants += 1;
                ctx.send(from, Message::IWant { from: ctx.node(), ids: wanted })
            }
            Message::IWant { from, ids } => {
                let held = node.mcache.iter().flatten().filter(|cached| ids.contains(&cached.id));
                for &Cached { id, hops } in held {
                    ctx.send(from, Message::Data { from: ctx.node(), id, hops: hops + 1, pulled: true })?;
                }
                Ok(())
            }
        }
    }

    fn node_refs(node: &Node, visit: &mut dyn FnMut(NodeId)) {
        node.peers.iter().for_each(|peer| visit(peer.node));
    }

    fn on_kill(&self, node: &mut Node) {
        if node.joined {
            self.results().leave(node.slot, self.deadline);
        }
        *node = Node::default();
    }

    fn on_up(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        match node.joined {
            true => self.join(node, node.subscribed, ctx),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_remembered_until_they_expire() {
        let mut seen = Seen::default();
        for (time, id) in [(1, 200), (2, 700), (3, 10), (4, 201)] {
            assert!(!seen.contains(id) && seen.insert(id, time));
            assert!(seen.contains(id) && !seen.insert(id, time));
        }
        assert!(!seen.contains(11) && !seen.contains(199) && !seen.contains(100_000));
        seen.expire(4);
        assert!(!seen.contains(10) && seen.contains(200) && seen.contains(700));
        seen.expire(5);
        assert!(!seen.contains(200) && !seen.contains(700));
        assert!(seen.words.is_empty() && seen.insert(5, 6) && seen.contains(5));
    }
}
