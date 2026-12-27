//! The HyParView membership protocol, event-driven, with broadcast by flooding or by Plumtree.
//!
//! It follows J. Leitão, J. Pereira and L. Rodrigues, "HyParView: a membership protocol for
//! reliable gossip-based broadcast" (DSN 2007, technical report DI-FCUL TR-07-13) and, for
//! Plumtree, "Epidemic Broadcast Trees" by the same authors (SRDS 2007, DI-FCUL TR-07-14). A
//! node has a small active view, whose links go both ways and carry the broadcasts, and a larger
//! passive view with spare nodes. When a neighbor fails, a node of the passive view takes its
//! place. Cycles of shuffles keep the passive view fresh.
//!
//! ```text
//! peersim crates/peersim-protocols/configs/hyparview.txt
//! peersim crates/peersim-protocols/configs/hyparview_churn.txt
//! ```
//!
//! # `HyParView`
//!
//! The protocol. Times are in the unit of the transport. The defaults are the values of the
//! paper for 10,000 nodes.
//!
//! | Parameter | Meaning | Default |
//! | --- | --- | --- |
//! | `transport` | Any transport | |
//! | `timeout` | How long a node waits for an answer, and until it notices that the node it sends to is down. More than a round trip | |
//! | `step`, `from`, `until` | When the cycles run. A `CDScheduler` has to start them | |
//! | `active` | Size of the active view | 5 |
//! | `passive` | Size of the passive view | 30 |
//! | `arwl` | Steps of the random walks that a join starts | 6 |
//! | `prwl` | Steps left when such a walk adds the new node to a passive view | 3 |
//! | `ka`, `kp` | Nodes of the active and the passive view in a shuffle | 3, 4 |
//! | `shuffle_ttl` | Steps of the random walk of a shuffle. The paper gives no value | `arwl` |
//! | `broadcast` | `flood`, or `plumtree` for broadcast trees | `flood` |
//! | `missing` | Plumtree: how long a node waits for a broadcast after its first announcement. More than the longest way through the tree takes, or nodes ask for what is still coming | |
//! | `optimize` | Plumtree: a node changes to a neighbor that announced a broadcast at least this many hops nearer to the sender. The paper has 3 for one sender and 7 for many | never |
//! | `history` | How many of the latest broadcasts a node can tell apart, rounded up to a multiple of 64. The run ends with an error if a node gets an older one, because it cannot tell whether it had it. More than are ever under way at a time is enough | 1024 |
//!
//! It is a [`LocalProtocol`], so it also runs in time windows (`simulation.threads=1`).
//!
//! The active view is a [`Linkable`]. Gossip protocols can use it with `linkable`, though not in
//! time windows, and graph observers such as `GraphStats` and `ConnectivityObserver` with
//! `protocol`. `HyParView` chooses its neighbors itself, so controls that add links, such as
//! `WireKOut` and `RandNI`, fail.
//!
//! # Failures
//!
//! The paper has a TCP connection for every link, which also detects failures. Here a node that
//! sends to a neighbor that is down removes it `timeout` later. A connection that nobody sends
//! over stays, unless there is a `HyParViewKeepalive`. In each run of this control all nodes check
//! their connections. This matters after massive failures: a node that loses all neighbors gets no
//! broadcast to forward, so without the control it can remain cut off until its next shuffle. The
//! results of the paper need it from about 50% failures on.
//!
//! A message that an `UnreliableTransport` drops is lost and not taken for a failure. If that
//! leaves a link that only one end knows, the other end adds it, or refuses it if its view is
//! full, when the next message comes over it.
//!
//! A node that goes down (not removed) loses its connections. When it is back up, it moves its old
//! neighbors to the passive view and looks for new ones there. This needs a control that uses
//! [`Sim::set_up`], such as `RandomOutages` or `MassCrash`. [`Network::set_up`] does not tell the
//! node. The node also loses its cycles, as in PeerSim, unless the scheduler has
//! `nextcycle.persistschedule`.
//!
//! # Running it
//!
//! | Component | Used as | Parameters |
//! | --- | --- | --- |
//! | `HyParViewJoin` | initializer | `protocol`, `within`, `contacts`, `single`. The nodes join one after the other during the time `within`, evenly spaced. |
//! | `HyParViewJoin` | node initializer, as in `control.churn.init.0` of `DynamicNetwork` | `protocol`, `contacts`, `single`. The new node joins at once. |
//! | `HyParViewKeepalive` | control | `protocol`. See above. |
//! | `HyParViewBroadcasts` | control | `protocol`, `count` (default 1), `single`. Each run starts `count` broadcasts from random nodes. With `single` it is always the same node, as long as it is up. |
//!
//! A node joins through one of `contacts` random nodes (default 3) that are in the network, and
//! tries the next one if there is no answer. With `single` all join through the first node of the
//! network, as in the paper.
//!
//! The first nodes should join one after the other. If joins overlap, nodes push each other out of
//! the few views there are, and a small group can stay cut off with full views. With 1,000 nodes
//! and message delays of 20 to 100, this happened in 17 of 2,000 runs with joins 10 apart, in 1
//! with 100 and in none with 300. With `single` and 10,000 nodes, joins 10 apart also make a
//! clustered overlay with paths of 12 instead of 6.4 hops.
//!
//! With many senders and `optimize`, leave enough time between two broadcasts for the first one to
//! end. Nodes that rearrange the shared tree for several broadcasts at once cut it, and then wait
//! `missing` for each cut.
//!
//! # Measuring
//!
//! `HyParViewObserver` reports the broadcasts that have started since those of its last report,
//! and at least `settle` before now. Its parameters are `protocol` and `settle`. It prints its
//! name, the time and these values, separated by spaces. The names are those of the columns in a
//! table written with `--results`. `NaN` means that there was nothing to measure.
//!
//! | Column | Value |
//! | --- | --- |
//! | `broadcasts` | How many |
//! | `reliability` | Mean share of the nodes that were up at the start that got the broadcast. Nodes that go down before they get it count as not reached |
//! | `worst` | The smallest share |
//! | `complete` | The share of broadcasts that reached all nodes |
//! | `last_hop` | Mean of the most hops to a node, the last delivery hop of the Plumtree paper |
//! | `latency` | Mean time until the last node got it |
//! | `redundancy` | Mean relative message redundancy: copies that arrived per node that got the broadcast, without the sender, less one. Only nodes that were up at the start count |
//! | `control_messages` | Mean number of `IHAVE`, `GRAFT` and `PRUNE` messages that arrived for a broadcast |
//!
//! `HyParViewOverlay` does the same for the views of the nodes that are up. Its parameter is
//! `protocol`.
//!
//! | Column | Value |
//! | --- | --- |
//! | `nodes` | Nodes that are up |
//! | `active` | Mean size of the active view, which is the in-degree too if all links are mutual |
//! | `full` | The share of nodes with a full active view |
//! | `isolated` | Nodes without a neighbor that is up |
//! | `live` | The share of neighbors that are up |
//! | `mutual` | The share of links to nodes that are up that both ends have |
//! | `passive` | Mean size of the passive view |
//! | `passive_live` | The share of nodes in passive views that are up |
//!
//! # Differences from the papers
//!
//! - A node asks every node of its passive view once for a place, one at a time. If all refuse, it
//!   goes on in its next cycle, or when it loses another neighbor. The paper repeats without end.
//! - It does so after a `DISCONNECT` too, not only after a failure.
//! - The node at the end of a join walk tells the new node, which adds it if it has room. The
//!   paper leaves open how the new node learns of the link.
//! - A node with two empty views stays alone, as in the paper. It would have to join again.
//! - Slow nodes are not expelled, and connections to the passive view are not opened in advance.
//! - Plumtree sends every announcement at once and in a message of its own, as in the evaluation
//!   of the paper. It keeps one tree for all senders.
//! - A broadcast has no content, only a number.

mod broadcast;
mod controls;
mod views;

use crate::kademlia::{int_in, positive_time};
use broadcast::{Announcement, Seen};
use peersim_core::*;
use std::sync::{Mutex, MutexGuard};

pub use controls::{Broadcasts, Join, Keepalive, Observer, Overlay};

pub(crate) fn register<R: SimRng>(registry: &mut Registry<R>) {
    registry.protocol("protocols.hyparview.HyParView", |prefix, sim| {
        Ok(Box::new(Local::new(HyParView::new(prefix, sim)?, Node::default())))
    });
    registry.control("protocols.hyparview.HyParViewJoin", |prefix, sim| {
        Ok(Box::new(Join::all(prefix, sim)?))
    });
    registry.node_initializer("protocols.hyparview.HyParViewJoin", |prefix, sim| {
        Ok(Box::new(Join::one(prefix, sim)?))
    });
    registry.control("protocols.hyparview.HyParViewKeepalive", |prefix, sim| {
        Ok(Box::new(Keepalive::new(prefix, sim)?))
    });
    registry.control("protocols.hyparview.HyParViewBroadcasts", |prefix, sim| {
        Ok(Box::new(Broadcasts::new(prefix, sim)?))
    });
    registry.control("protocols.hyparview.HyParViewObserver", |prefix, sim| {
        Ok(Box::new(Observer::new(prefix, sim)?))
    });
    registry.control("protocols.hyparview.HyParViewOverlay", |prefix, sim| {
        Ok(Box::new(Overlay::new(prefix, sim)?))
    });
}

/// The protocol, in a [`Local`]. See the [module](self).
pub struct HyParView {
    active: usize,
    passive: usize,
    arwl: u32,
    prwl: u32,
    ka: usize,
    kp: usize,
    shuffle_ttl: u32,
    timeout: i64,
    /// The name of the parameter, and its value.
    history: (String, u32),
    /// `None` floods.
    plumtree: Option<Plumtree>,
    broadcasts: Mutex<Vec<Broadcast>>,
}

struct Plumtree {
    missing: i64,
    optimize: Option<u32>,
}

/// What became of a broadcast of [`Broadcasts`].
#[derive(Clone, Copy, Debug)]
pub struct Broadcast {
    pub start: i64,
    /// Nodes that were up at the start.
    pub nodes: usize,
    /// How many of them have it, the sender included.
    pub reached: usize,
    /// The most hops to one of them.
    pub last_hop: u32,
    /// When the last of them got it.
    pub end: i64,
    /// Copies of the broadcast that arrived at nodes that were up at the start.
    pub payload: u64,
    /// `IHAVE`, `GRAFT` and `PRUNE` messages about it that arrived.
    pub control: u64,
}

/// The state of a node.
#[derive(Clone, Default)]
pub struct Node {
    /// Broadcasts from before this time do not count it: it joined then, or was down at the start
    /// of an earlier one.
    since: i64,
    /// Whether a node has answered its request to join. A neighbor is not enough, as that can be
    /// another new node that has joined through this one.
    joined: bool,
    active: Vec<NodeId>,
    passive: Vec<NodeId>,
    /// The node that was asked to be a neighbor, and until when it can answer.
    asking: Option<(NodeId, i64)>,
    /// Nodes that have been asked since the last cycle or loss of a neighbor.
    tried: Vec<NodeId>,
    /// From the passive view, in the last shuffle.
    sent: Vec<NodeId>,
    seen: Seen,
    /// The neighbors that get announcements only.
    lazy: Vec<NodeId>,
    announced: Vec<Announcement>,
    /// Announced broadcasts with the time of their timer.
    waiting: Vec<(u32, i64)>,
}

impl Node {
    pub fn active(&self) -> &[NodeId] {
        &self.active
    }

    pub fn passive(&self) -> &[NodeId] {
        &self.passive
    }
}

#[derive(Clone)]
pub enum Message {
    /// From [`Join`], and later a timer: join through one of `contacts`.
    Start { contacts: Box<[NodeId]>, tries: u32 },
    /// From [`Broadcasts`].
    Broadcast { id: u32 },
    Join { from: NodeId },
    ForwardJoin { from: NodeId, new: NodeId, ttl: u32 },
    Neighbor { from: NodeId, high: bool },
    /// `from` has the receiver in its active view.
    Connected { from: NodeId },
    Rejected { from: NodeId },
    Disconnect { from: NodeId },
    Shuffle { from: NodeId, origin: NodeId, ttl: u32, nodes: Box<[NodeId]> },
    ShuffleReply { nodes: Box<[NodeId]> },
    Gossip { from: NodeId, id: u32, hop: u32 },
    IHave { from: NodeId, id: u32, hop: u32 },
    /// `resend` asks for the broadcast too.
    Graft { from: NodeId, id: u32, hop: u32, resend: bool },
    Prune { from: NodeId, id: u32 },
    /// A timer: the connection to a node that is down breaks.
    Broken { peer: NodeId },
    /// A timer for the answer to `Neighbor`.
    Unanswered { peer: NodeId },
    /// A timer for an announced broadcast.
    Missing { id: u32 },
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Start { .. } => "protocols.hyparview.Start",
            Message::Broadcast { .. } => "protocols.hyparview.Broadcast",
            Message::Join { .. } => "protocols.hyparview.Join",
            Message::ForwardJoin { .. } => "protocols.hyparview.ForwardJoin",
            Message::Neighbor { .. } => "protocols.hyparview.Neighbor",
            Message::Connected { .. } => "protocols.hyparview.Connected",
            Message::Rejected { .. } => "protocols.hyparview.Rejected",
            Message::Disconnect { .. } => "protocols.hyparview.Disconnect",
            Message::Shuffle { .. } => "protocols.hyparview.Shuffle",
            Message::ShuffleReply { .. } => "protocols.hyparview.ShuffleReply",
            Message::Gossip { .. } => "protocols.hyparview.Gossip",
            Message::IHave { .. } => "protocols.hyparview.IHave",
            Message::Graft { .. } => "protocols.hyparview.Graft",
            Message::Prune { .. } => "protocols.hyparview.Prune",
            Message::Broken { .. } => "protocols.hyparview.Broken",
            Message::Unanswered { .. } => "protocols.hyparview.Unanswered",
            Message::Missing { .. } => "protocols.hyparview.Missing",
        }
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        match self {
            Message::Start { contacts: nodes, .. } | Message::ShuffleReply { nodes } => {
                nodes.iter().copied().for_each(visit)
            }
            Message::Shuffle { from, origin, nodes, .. } => {
                visit(*from);
                visit(*origin);
                nodes.iter().copied().for_each(visit);
            }
            Message::ForwardJoin { from, new, .. } => {
                visit(*from);
                visit(*new);
            }
            Message::Join { from: node }
            | Message::Neighbor { from: node, .. }
            | Message::Connected { from: node }
            | Message::Rejected { from: node }
            | Message::Disconnect { from: node }
            | Message::Gossip { from: node, .. }
            | Message::IHave { from: node, .. }
            | Message::Graft { from: node, .. }
            | Message::Prune { from: node, .. }
            | Message::Broken { peer: node }
            | Message::Unanswered { peer: node } => visit(*node),
            Message::Broadcast { .. } | Message::Missing { .. } => {}
        }
    }

    fn held_while_down(&self) -> bool {
        matches!(self, Message::Start { .. })
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

impl HyParView {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let int = |name, default, min| int_in(prefix, name, default, min..=i32::MAX, sim);
        let name = format!("{prefix}.broadcast");
        let plumtree = match sim.config.get_string_or(&name, "flood").as_str() {
            "flood" => None,
            "plumtree" => Some(Plumtree {
                missing: positive_time(&format!("{prefix}.missing"), sim)?,
                optimize: match sim.config.contains(&format!("{prefix}.optimize")) {
                    true => Some(int("optimize", 0, 1)? as u32),
                    false => None,
                },
            }),
            _ => return Err(SimError::illegal_parameter(name, "must be flood or plumtree")),
        };
        let arwl = int("arwl", 6, 0)?;
        Ok(HyParView {
            active: int("active", 5, 1)? as usize,
            passive: int("passive", 30, 1)? as usize,
            arwl: arwl as u32,
            prwl: int("prwl", 3, 0)? as u32,
            ka: int("ka", 3, 0)? as usize,
            kp: int("kp", 4, 0)? as usize,
            shuffle_ttl: int("shuffle_ttl", arwl.max(1), 1)? as u32,
            timeout: positive_time(&format!("{prefix}.timeout"), sim)?,
            history: (format!("{prefix}.history"), int("history", 1024, 1)? as u32),
            plumtree,
            broadcasts: Mutex::default(),
        })
    }

    /// All broadcasts so far, by their number.
    pub fn broadcasts(&self) -> MutexGuard<'_, Vec<Broadcast>> {
        self.broadcasts.lock().unwrap()
    }
}

impl LocalProtocol for HyParView {
    type Node = Node;
    type Message = Message;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "protocols.hyparview.HyParView"
    }

    fn cycle(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.forget_lost_timers(node, ctx.time());
        node.tried.clear();
        self.repair(node, ctx)?;
        self.shuffle(node, ctx)
    }

    fn message(&self, node: &mut Node, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        // these come only from nodes that have this one in their active view
        if let Message::ForwardJoin { from, .. }
        | Message::Shuffle { from, .. }
        | Message::Gossip { from, .. }
        | Message::IHave { from, .. }
        | Message::Graft { from, .. }
        | Message::Prune { from, .. } = message
        {
            self.check_link(node, from, ctx)?;
        }
        match message {
            Message::Start { contacts, tries } => self.start(node, contacts, tries, ctx),
            Message::Join { from } => self.join(node, from, ctx),
            Message::ForwardJoin { from, new, ttl } => self.forward_join(node, from, new, ttl, ctx),
            Message::Neighbor { from, high } => self.neighbor(node, from, high, ctx),
            Message::Connected { from } => self.connected(node, from, ctx),
            Message::Rejected { from } => self.rejected(node, from, ctx),
            Message::Disconnect { from } => self.disconnected(node, from, ctx),
            Message::Broken { peer } => self.broken(node, peer, ctx),
            Message::Unanswered { peer } => self.unanswered(node, peer, ctx),
            Message::Shuffle { from, origin, ttl, nodes } => self.shuffled(node, from, origin, ttl, nodes, ctx),
            Message::ShuffleReply { nodes } => {
                let sent = std::mem::take(&mut node.sent);
                self.integrate(node, &nodes, sent, ctx);
                Ok(())
            }
            Message::Broadcast { id } => self.broadcast(node, id, ctx),
            Message::Gossip { from, id, hop } => self.gossip(node, from, id, hop, ctx),
            Message::IHave { from, id, hop } => self.announced(node, from, id, hop, ctx),
            Message::Missing { id } => self.missing(node, id, ctx),
            Message::Graft { from, id, hop, resend } => self.graft(node, from, id, hop, resend, ctx),
            Message::Prune { from, id } => {
                self.broadcasts()[id as usize].control += 1;
                node.set_lazy(from, true);
                Ok(())
            }
        }
    }

    fn neighbors(node: &Node) -> Option<&[NodeId]> {
        Some(&node.active)
    }

    fn node_refs(node: &Node, visit: &mut dyn FnMut(NodeId)) {
        for nodes in [&node.active, &node.passive, &node.tried, &node.sent] {
            nodes.iter().copied().for_each(&mut *visit);
        }
        node.asking.iter().for_each(|&(peer, _)| visit(peer));
        node.announced.iter().for_each(|announcement| visit(announcement.from));
    }

    fn on_kill(&self, node: &mut Node) {
        *node = Node::default();
    }

    fn on_up(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.reconnect(node, ctx)
    }
}
