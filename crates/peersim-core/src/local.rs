//! Protocols whose handlers change only their own node.

use crate::engine::windows::{Lane, Limits, NodeLane};
use crate::error::{SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::protocol::{CdProtocol, EdProtocol, Event, Linkable, Pid, Protocol, SingleValue};
use crate::sim::{Sim, SimRng, State};
use crate::timer::{Timer, TimersOfNode};
use peersim_javarand::RandomSource;
use peersim_kernel::prefetch::prefetch;
use std::any::Any;

/// A protocol whose handlers read and change one node and reach others only by message.
/// Wrapped in [`Local`] it runs in every engine, including event-driven runs in time windows
/// (`simulation.threads`), which are not open to other protocols.
///
/// Here every node counts the messages it gets, and sends one per cycle:
///
/// ```
/// use peersim_core::*;
///
/// struct Count;
///
/// struct Hello;
///
/// impl Event for Hello {
///     fn java_class(&self) -> &'static str {
///         "user.Hello"
///     }
/// }
///
/// impl LocalProtocol for Count {
///     type Node = u64;
///     type Message = Hello;
///     const CYCLES: bool = true;
///
///     fn java_class(&self) -> &'static str {
///         "user.Count"
///     }
///
///     fn cycle(&self, _: &mut u64, ctx: &mut impl LocalCtx<Hello>) -> SimResult<()> {
///         match ctx.random_neighbor()? {
///             Some(peer) => ctx.send(peer, Hello),
///             None => Ok(()),
///         }
///     }
///
///     fn message(&self, count: &mut u64, _: Hello, _: &mut impl LocalCtx<Hello>) -> SimResult<()> {
///         *count += 1;
///         Ok(())
///     }
/// }
///
/// fn register<R: SimRng>(registry: &mut Registry<R>) {
///     registry.protocol("user.Count", |_, _| Ok(Box::new(Local::new(Count, 0))));
/// }
/// ```
pub trait LocalProtocol: Send + Sync + 'static {
    /// The state of one node.
    type Node: Clone + Send + Sync;
    type Message: Event + Send;

    /// Whether the protocol has cycles, like Java's `CDProtocol`. Has no default, because the
    /// cycle-driven engine silently skips a protocol without them.
    const CYCLES: bool;

    fn java_class(&self) -> &'static str;

    fn cycle(&self, _: &mut Self::Node, _: &mut impl LocalCtx<Self::Message>) -> SimResult<()> {
        Ok(())
    }

    fn message(
        &self,
        node: &mut Self::Node,
        message: Self::Message,
        ctx: &mut impl LocalCtx<Self::Message>,
    ) -> SimResult<()>;

    /// The value that controls see, like Java's `SingleValue`. `None` if there is none.
    fn value(_: &Self::Node) -> Option<f64> {
        None
    }

    /// Only called if [`value`](Self::value) gives one.
    fn set_value(_: &mut Self::Node, _: f64) {}

    /// The neighbors of a protocol that builds an overlay. Graph observers and other protocols
    /// see them as a [`Linkable`], which they cannot change. `None` if there is no overlay.
    /// In time windows the protocol cannot be the linkable of another one.
    fn neighbors(_: &Self::Node) -> Option<&[NodeId]> {
        None
    }

    /// See [`Protocol::node_refs`].
    fn node_refs(_: &Self::Node, _visit: &mut dyn FnMut(NodeId)) {}

    /// See [`Protocol::on_kill`]. A protocol that refers to other nodes should clear the state
    /// here, or dead nodes keep each other in memory.
    fn on_kill(&self, _: &mut Self::Node) {}

    /// See [`Protocol::on_down`]. In time windows this and the next two run between two windows,
    /// and random numbers come from the generator of the simulation.
    fn on_down(&self, _: &mut Self::Node, _: &mut impl LocalCtx<Self::Message>) -> SimResult<()> {
        Ok(())
    }

    /// See [`Protocol::on_up`].
    fn on_up(&self, _: &mut Self::Node, _: &mut impl LocalCtx<Self::Message>) -> SimResult<()> {
        Ok(())
    }

    /// See [`Protocol::on_death`].
    fn on_death(&self, _: &mut Self::Node, _: &mut impl LocalCtx<Self::Message>) -> SimResult<()> {
        Ok(())
    }
}

/// What a handler of a [`LocalProtocol`] can use besides its own node.
pub trait LocalCtx<M> {
    type Rng: RandomSource;

    fn time(&self) -> i64;

    /// The node that the handler runs for.
    fn node(&self) -> NodeId;

    /// Fail states and IDs. In time windows they only change between two windows.
    fn network(&self) -> &Network;

    fn rng(&mut self) -> &mut Self::Rng;

    /// The number of neighbors in the linkable of the protocol.
    fn degree(&self) -> SimResult<usize>;

    fn neighbor(&self, i: usize) -> SimResult<NodeId>;

    /// `None`, with nothing drawn, if there are no neighbors.
    fn random_neighbor(&mut self) -> SimResult<Option<NodeId>>;

    /// Sends through the transport of the protocol.
    fn send(&mut self, to: NodeId, message: M) -> SimResult<()>;

    /// Delivers `message` to this node after `delay`, which can be 0. For timers.
    fn send_self(&mut self, delay: i64, message: M) -> SimResult<()>;

    /// Whether this node takes `peer` for down, see [`Sim::suspects`].
    fn suspects(&self, peer: NodeId) -> SimResult<bool> {
        Ok(!self.network().is_up(peer))
    }

    /// Like [`send_self`](Self::send_self), for a timer that may have to be cancelled. Keep the
    /// result in the state of the node.
    ///
    /// Both engines have timers. The default is for contexts written for tests, and fails.
    fn set_timer(&mut self, _delay: i64, _message: M) -> SimResult<Timer> {
        Err(SimError::Unsupported("timers in this LocalCtx".to_string()))
    }

    /// Cancels a timer of this node, as [`Sim::cancel`] does. False if its message has been
    /// delivered, discarded or cancelled before, or if the timer belongs to another node, for
    /// example because this node started as a copy of that one.
    fn cancel(&mut self, _timer: Timer) -> bool {
        false
    }
}

/// A message in a box that is used again for later ones.
pub(crate) struct Envelope<M>(Option<M>);

impl<M: Event> Event for Envelope<M> {
    fn java_class(&self) -> &'static str {
        self.0.as_ref().map_or("", M::java_class)
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        if let Some(message) = &self.0 {
            message.node_refs(visit);
        }
    }

    fn held_while_down(&self) -> bool {
        self.0.as_ref().is_some_and(M::held_while_down)
    }

    fn size(&self) -> u64 {
        self.0.as_ref().map_or(0, M::size)
    }

    /// Without an envelope.
    fn clone_event(&self) -> Option<Box<dyn Event>> {
        self.0.as_ref()?.clone_event()
    }

    fn message(&self) -> Option<&dyn Event> {
        self.0.as_ref().map(|message| message as &dyn Event)
    }
}

/// The message in an event, which a control may have sent without an envelope.
#[inline(always)]
pub(crate) fn take_message<M: Event>(
    event: Box<dyn Event>,
    spare: &mut Vec<Box<Envelope<M>>>,
) -> SimResult<Option<M>> {
    // checks one type in the usual case, and so cannot name the class of a wrong event
    match (event as Box<dyn Any>).downcast::<Envelope<M>>() {
        Ok(mut envelope) => {
            let message = envelope.0.take();
            spare.push(envelope);
            Ok(message)
        }
        Err(event) => match event.downcast() {
            Ok(message) => Ok(Some(*message)),
            Err(_) => Err(SimError::class_cast("java.lang.Object", std::any::type_name::<M>())),
        },
    }
}

/// The [`Protocol`] made of a [`LocalProtocol`] and the state of all nodes.
pub struct Local<P: LocalProtocol> {
    pub(crate) protocol: P,
    /// By [`NodeId::slot`].
    pub(crate) nodes: Vec<P::Node>,
    /// At most as many as were once under way together.
    spare: Vec<Box<Envelope<P::Message>>>,
    /// By [`NodeId::slot`] in time windows, or else empty, because the event queue has the timers.
    pub(crate) timers: Vec<TimersOfNode<P::Message>>,
}

impl<P: LocalProtocol> Local<P> {
    /// `prototype` is the state that new nodes start with.
    pub fn new(protocol: P, prototype: P::Node) -> Self {
        Local {
            protocol,
            nodes: vec![prototype],
            spare: Vec::new(),
            timers: Vec::new(),
        }
    }

    pub fn protocol(&self) -> &P {
        &self.protocol
    }

    pub fn node(&self, node: NodeId) -> &P::Node {
        &self.nodes[node.slot()]
    }

    pub fn node_mut(&mut self, node: NodeId) -> &mut P::Node {
        &mut self.nodes[node.slot()]
    }

    /// Forgets the events that wait for a node, which will not come back.
    fn discard_held(&mut self, node: NodeId) {
        if let Some(Some(timers)) = self.timers.get_mut(node.slot()) {
            timers.discard_held();
        }
    }

    fn has_value(&self) -> bool {
        P::value(&self.nodes[0]).is_some()
    }

    fn neighbors(&self, node: NodeId) -> &[NodeId] {
        P::neighbors(&self.nodes[node.slot()]).unwrap_or_default()
    }

    fn has_neighbors(&self) -> bool {
        P::neighbors(&self.nodes[0]).is_some()
    }
}

impl<R: SimRng, P: LocalProtocol> Protocol<R> for Local<P> {
    fn java_class(&self) -> &'static str {
        self.protocol.java_class()
    }

    fn clone_node(&mut self, from: NodeId) {
        self.nodes.push(self.nodes[from.slot()].clone());
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.nodes[to.slot()] = self.nodes[from.slot()].clone();
    }

    fn node_refs(&self, node: NodeId, visit: &mut dyn FnMut(NodeId)) {
        P::node_refs(&self.nodes[node.slot()], visit);
        if let Some(Some(timers)) = self.timers.get(node.slot()) {
            timers.messages().for_each(|message| message.node_refs(visit));
        }
    }

    fn prefetch(&self, node: NodeId) {
        prefetch(&self.nodes, node.slot());
    }

    fn on_kill(&mut self, node: NodeId) {
        self.protocol.on_kill(&mut self.nodes[node.slot()]);
    }

    fn on_down(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let (spare, timers) = (&mut self.spare, &mut self.timers);
        self.protocol
            .on_down(&mut self.nodes[node.slot()], &mut SimCtx { sim, node, pid, spare, timers })
    }

    fn on_up(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let (spare, timers) = (&mut self.spare, &mut self.timers);
        self.protocol
            .on_up(&mut self.nodes[node.slot()], &mut SimCtx { sim, node, pid, spare, timers })
    }

    fn on_death(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        self.discard_held(node);
        let (spare, timers) = (&mut self.spare, &mut self.timers);
        self.protocol
            .on_death(&mut self.nodes[node.slot()], &mut SimCtx { sim, node, pid, spare, timers })
    }

    fn linkable(&self) -> Option<&dyn Linkable> {
        self.has_neighbors().then_some(self)
    }

    fn linkable_mut(&mut self) -> Option<&mut dyn Linkable> {
        self.has_neighbors().then_some(self)
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        self.has_value().then_some(self)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        self.has_value().then_some(self)
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        P::CYCLES.then_some(self)
    }

    fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
        Some(self)
    }

    fn cancel_timer(&mut self, node: NodeId, id: u64) -> bool {
        cancel_timer(&mut self.timers, node, id)
    }

    fn lane(&self, pid: Pid, sim: &Sim<R>, limits: Limits) -> SimResult<Option<Box<dyn Lane<R>>>> {
        Ok(Some(Box::new(NodeLane::<P>::new(pid, sim, limits)?)))
    }
}

fn cancel_timer<M>(timers: &mut [TimersOfNode<M>], node: NodeId, id: u64) -> bool {
    match timers.get_mut(node.slot()) {
        Some(Some(timers)) => timers.take(id).is_some(),
        _ => false,
    }
}

impl<P: LocalProtocol> SingleValue for Local<P> {
    fn value(&self, node: NodeId) -> f64 {
        P::value(&self.nodes[node.slot()]).unwrap_or(f64::NAN)
    }

    fn set_value(&mut self, node: NodeId, value: f64) {
        P::set_value(&mut self.nodes[node.slot()], value);
    }
}

impl<P: LocalProtocol> Linkable for Local<P> {
    fn degree(&self, node: NodeId, _: &Network) -> usize {
        self.neighbors(node).len()
    }

    fn neighbor(&self, node: NodeId, i: usize, _: &Network) -> NodeId {
        self.neighbors(node)[i]
    }

    fn add_neighbor(&mut self, _: NodeId, _: NodeId, _: &Network, _: &State) -> SimResult<bool> {
        let class = self.protocol.java_class();
        Err(SimError::java(
            "java.lang.UnsupportedOperationException",
            format!("{class} chooses its own neighbors"),
        ))
    }

    fn contains(&self, node: NodeId, neighbor: NodeId, _: &Network) -> bool {
        self.neighbors(node).contains(&neighbor)
    }

    fn pack(&mut self, _: NodeId) {}
}

impl<R: SimRng, P: LocalProtocol> CdProtocol<R> for Local<P> {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let (spare, timers) = (&mut self.spare, &mut self.timers);
        self.protocol
            .cycle(&mut self.nodes[node.slot()], &mut SimCtx { sim, node, pid, spare, timers })
    }
}

impl<R: SimRng, P: LocalProtocol> EdProtocol<R> for Local<P> {
    fn process_event(
        &mut self,
        node: NodeId,
        pid: Pid,
        event: Box<dyn Event>,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        let Some(message) = take_message(event, &mut self.spare)? else {
            return Ok(());
        };
        let (spare, timers) = (&mut self.spare, &mut self.timers);
        self.protocol
            .message(&mut self.nodes[node.slot()], message, &mut SimCtx { sim, node, pid, spare, timers })
    }
}

/// The context in the engines that run one event at a time. Calls that are not inlined take 4%
/// of the time of small networks.
struct SimCtx<'a, R: SimRng, M> {
    sim: &'a mut Sim<R>,
    node: NodeId,
    pid: Pid,
    spare: &'a mut Vec<Box<Envelope<M>>>,
    /// Those of the time windows, if a control runs a cycle there.
    timers: &'a mut Vec<TimersOfNode<M>>,
}

impl<R: SimRng, M: Event> SimCtx<'_, R, M> {
    #[inline(always)]
    fn envelope(&mut self, message: M) -> Box<dyn Event> {
        match self.spare.pop() {
            Some(mut envelope) => {
                envelope.0 = Some(message);
                envelope
            }
            None => Box::new(Envelope(Some(message))),
        }
    }
}

impl<R: SimRng, M: Event> LocalCtx<M> for SimCtx<'_, R, M> {
    type Rng = R;

    fn time(&self) -> i64 {
        self.sim.time()
    }

    fn node(&self) -> NodeId {
        self.node
    }

    #[inline]
    fn network(&self) -> &Network {
        &self.sim.network
    }

    fn rng(&mut self) -> &mut R {
        &mut self.sim.rng
    }

    fn degree(&self) -> SimResult<usize> {
        let linkable = self.sim.protocols.linkable(self.sim.linkable_pid(self.pid)?)?;
        Ok(linkable.degree(self.node, &self.sim.network))
    }

    fn neighbor(&self, i: usize) -> SimResult<NodeId> {
        let linkable = self.sim.protocols.linkable(self.sim.linkable_pid(self.pid)?)?;
        Ok(linkable.neighbor(self.node, i, &self.sim.network))
    }

    #[inline(always)]
    fn random_neighbor(&mut self) -> SimResult<Option<NodeId>> {
        let sim = &mut *self.sim;
        let linkable = sim.protocols.linkable(sim.linkable_pid(self.pid)?)?;
        let degree = linkable.degree(self.node, &sim.network);
        if degree == 0 {
            return Ok(None);
        }
        let i = sim.rng.next_int_bound(degree as i32) as usize;
        Ok(Some(linkable.neighbor(self.node, i, &sim.network)))
    }

    #[inline(always)]
    fn send(&mut self, to: NodeId, message: M) -> SimResult<()> {
        let message = self.envelope(message);
        self.sim
            .send(self.sim.transport_pid(self.pid)?, self.node, to, message, self.pid)
    }

    fn send_self(&mut self, delay: i64, message: M) -> SimResult<()> {
        let message = self.envelope(message);
        self.sim.add_event(delay, message, self.node, self.pid)
    }

    fn suspects(&self, peer: NodeId) -> SimResult<bool> {
        self.sim.suspects(self.pid, self.node, peer)
    }

    fn set_timer(&mut self, delay: i64, message: M) -> SimResult<Timer> {
        let message = self.envelope(message);
        self.sim.add_timer(delay, message, self.node, self.pid)
    }

    fn cancel(&mut self, timer: Timer) -> bool {
        (timer.node, Pid::from(timer.pid)) == (self.node, self.pid)
            && (self.sim.cancel(timer) || cancel_timer(self.timers, timer.node, timer.id))
    }
}
