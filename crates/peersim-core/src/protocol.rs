//! What a protocol author implements.
//!
//! A Java protocol is one object per node. Here a protocol is one value per protocol id that
//! holds the state of every node (a column, indexed by [`NodeId::slot`]) and whose methods
//! take the node they act for. Reaching into another node's state of the same protocol is
//! therefore plain indexing; other protocols are reached through `Sim::protocols`.

use crate::engine::windows::{Lane, Limits};
use crate::error::{throw, SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::reflect::Method;
use crate::sim::{Sim, SimRng, State};
use peersim_javarand::RandomSource;
use std::any::Any;

/// A protocol id: the position of the protocol in the configuration's protocol order.
pub type Pid = usize;

/// `peersim.core.Protocol` for all nodes at once. The capability methods stand in for
/// Java's `instanceof`: return `Some(self)` from each one the type implements. Only `cd` has
/// no default, because the cycle-driven engine silently skips a protocol without it.
pub trait Protocol<R: SimRng>: Any {
    /// Fully-qualified name of the Java class this stands for.
    fn java_class(&self) -> &'static str;

    /// Java `clone()`: appends the state of a new node, copied from `from`. The new node's
    /// slot is the column's current length. A freshly constructed column holds one node, the
    /// prototype.
    ///
    /// This runs once per node when the network is built. For large states see "Nodes with much
    /// state" in the [crate documentation](crate).
    fn clone_node(&mut self, from: NodeId);

    /// Java `clone()` for a node that gets the slot of a dead one: overwrites the state of
    /// `to` with a copy of `from`'s. Only called under `Sim::reuse_slots`.
    fn clone_into(&mut self, _from: NodeId, _to: NodeId) {
        throw(SimError::Unsupported(format!(
            "slot reuse with {}, which has no clone_into",
            self.java_class()
        )))
    }

    /// Visits every node that the state of `node` refers to, so that `Sim::reuse_slots`
    /// leaves their slots alone.
    fn node_refs(&self, _node: NodeId, _visit: &mut dyn FnMut(NodeId)) {}

    /// Starts loading the state of `node`, which the next event is for, with
    /// [`prefetch`](crate::prefetch): `prefetch(&self.value, node.slot())`. Optional, and
    /// only called in event-driven runs of large networks. If the event is a cycle, the
    /// linkables of its protocol are called too, whether the cycle uses them or not. It must
    /// not change anything, nor panic for any node, such as one that is down or dead or that
    /// never gets an event of this protocol.
    fn prefetch(&self, _node: NodeId) {}

    /// `Cleanable.onKill`, to free what the state of a dead node holds. [`on_death`](Self::on_death)
    /// comes before it and gets the simulation.
    fn on_kill(&mut self, _node: NodeId) {}

    /// `node` has just gone down, by [`Sim::set_up`]. Until it is up again, the engines drop its
    /// events, except those that are [held](Event::held_while_down).
    ///
    /// For this method and the next two, the column is checked out as in
    /// [`CdProtocol::next_cycle`]. If the handler that changes the node belongs to this protocol,
    /// they run after it returns. If a hook changes a node, the hooks for that run after all
    /// protocols have been told of the first change.
    fn on_down(&mut self, _node: NodeId, _pid: Pid, _sim: &mut Sim<R>) -> SimResult<()> {
        Ok(())
    }

    /// `node` is up again, by [`Sim::set_up`]. The place to start its timers again: those that
    /// were due while it was down are gone, unless they are [held](Event::held_while_down). Held
    /// ones and those that are not due yet still come, so cancel them first with
    /// [`Sim::cancel`] or [`LocalCtx::cancel`](crate::LocalCtx::cancel). This does nothing to a
    /// timer that is gone. Events that cannot be cancelled have to be told from new ones, for
    /// example by the time the protocol expects.
    fn on_up(&mut self, _node: NodeId, _pid: Pid, _sim: &mut Sim<R>) -> SimResult<()> {
        Ok(())
    }

    /// `node` has just left for good, whether it was up or down. Runs before the
    /// [`on_kill`](Self::on_kill) of any protocol, so the node's state and its neighbors are
    /// still there. The exception is a protocol whose own handler removes the node: it is told
    /// after the handler returns, when the others have forgotten the node. Not called for the nodes that are left when an experiment ends.
    fn on_death(&mut self, _node: NodeId, _pid: Pid, _sim: &mut Sim<R>) -> SimResult<()> {
        Ok(())
    }

    fn linkable(&self) -> Option<&dyn Linkable> {
        None
    }
    fn linkable_mut(&mut self) -> Option<&mut dyn Linkable> {
        None
    }
    fn single_value(&self) -> Option<&dyn SingleValue> {
        None
    }
    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        None
    }
    /// `Some(self)` for a [`CdProtocol`], `None` for any other protocol.
    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>>;
    fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
        None
    }
    /// For a `CdProtocol` that keeps nothing in its column: its cycle as a function that
    /// runs with the column left in place. What it calls can then reach every protocol,
    /// this one included, and add or remove nodes. `DaemonProtocol` needs that for the
    /// controls it runs.
    fn detached_cycle(&self) -> Option<fn(NodeId, Pid, &mut Sim<R>) -> SimResult<()>> {
        None
    }
    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        None
    }
    /// For a `Transport` that keeps nothing per node: a copy to send through while the
    /// column stays in place, so that the transport can be reached again from inside its
    /// own `send`. An `UnreliableTransport` layered over itself needs that.
    fn detached_transport(&self) -> Option<Box<dyn Transport<R>>> {
        None
    }

    /// The column as the neighbor lists of a [`LocalProtocol`](crate::LocalProtocol) in time
    /// windows (`simulation.threads`). `None` means that it cannot be used there.
    fn shared_linkable(&self) -> Option<&(dyn Linkable + Sync)> {
        None
    }

    /// What this transport does with a message, for time windows. It must not change during a
    /// run. `None` means that it cannot be used there.
    fn delivery(&self) -> Option<Delivery> {
        None
    }

    /// Whether this is a transport that counts its messages with [`Sim::count_sent`] and
    /// [`Sim::count_lost`], for [`Sim::traffic`].
    fn counts_traffic(&self) -> bool {
        false
    }

    /// Cancels a timer that this protocol keeps itself, as only [`Local`](crate::Local) does.
    #[doc(hidden)]
    fn cancel_timer(&mut self, _: NodeId, _: u64) -> bool {
        false
    }

    /// Only [`Local`](crate::Local) has one.
    #[doc(hidden)]
    fn lane(&self, _: Pid, _: &Sim<R>, _: Limits) -> SimResult<Option<Box<dyn Lane<R>>>> {
        Ok(None)
    }

    /// The public methods of the Java class, for configurations that name one (`getter`,
    /// `setter`, `method`). A class with methods of its own adds them to the inherited ones:
    /// `Method::getter("getLoad", |p: &Self, node| p.load[node.slot()])`.
    fn methods(&self) -> Vec<Method<R>> {
        Method::inherited(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
}

impl Num {
    /// `Number.doubleValue`.
    pub fn double_value(self) -> f64 {
        match self {
            Num::Int(v) => v as f64,
            Num::Long(v) => v as f64,
            Num::Float(v) => v as f64,
            Num::Double(v) => v,
        }
    }

    /// `Number.longValue`.
    pub fn long_value(self) -> i64 {
        match self {
            Num::Int(v) => v as i64,
            Num::Long(v) => v,
            Num::Float(v) => v as i64,
            Num::Double(v) => v as i64,
        }
    }
}

/// Java's string conversion of the boxed number.
impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Num::Int(v) => write!(f, "{v}"),
            Num::Long(v) => write!(f, "{v}"),
            Num::Float(v) => write!(f, "{}", peersim_javafmt::JavaFloat(v)),
            Num::Double(v) => write!(f, "{}", peersim_javafmt::JavaDouble(v)),
        }
    }
}

/// `peersim.core.Linkable`, per node of the column. The methods get the global state a
/// Java implementation may read from statics: the network (`OracleIdleProtocol` links
/// every node to all of it) and, when adding, the clock (`SimpleNewscast` timestamps links).
pub trait Linkable {
    fn degree(&self, node: NodeId, network: &Network) -> usize;
    fn neighbor(&self, node: NodeId, i: usize, network: &Network) -> NodeId;
    /// False if `neighbor` was already there.
    fn add_neighbor(
        &mut self,
        node: NodeId,
        neighbor: NodeId,
        network: &Network,
        state: &State,
    ) -> SimResult<bool>;
    fn contains(&self, node: NodeId, neighbor: NodeId, network: &Network) -> bool;
    fn pack(&mut self, node: NodeId);
}

/// `peersim.vector.SingleValue`, per node of the column.
pub trait SingleValue {
    fn value(&self, node: NodeId) -> f64;
    fn set_value(&mut self, node: NodeId, value: f64);
}

/// `peersim.cdsim.CDProtocol`. The engines find it through [`Protocol::cd`], which must return
/// `Some(self)`. Leaving `cd` out does not compile:
///
/// ```compile_fail,E0046
/// use peersim_core::*;
///
/// struct Gossip;
///
/// impl<R: SimRng> Protocol<R> for Gossip {
///     fn java_class(&self) -> &'static str {
///         "user.Gossip"
///     }
///     fn clone_node(&mut self, _: NodeId) {}
/// }
///
/// impl<R: SimRng> CdProtocol<R> for Gossip {
///     fn next_cycle(&mut self, _: NodeId, _: Pid, _: &mut Sim<R>) -> SimResult<()> {
///         Ok(())
///     }
/// }
/// ```
pub trait CdProtocol<R: SimRng> {
    /// While this runs the column is checked out of `sim.protocols`: reach its own state
    /// through `self`, and create nodes with `sim.clone_node_with(from, pid, self)`.
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()>;
}

/// `peersim.edsim.EDProtocol`.
pub trait EdProtocol<R: SimRng> {
    /// The column is checked out as in [`CdProtocol::next_cycle`].
    fn process_event(
        &mut self,
        node: NodeId,
        pid: Pid,
        event: Box<dyn Event>,
        sim: &mut Sim<R>,
    ) -> SimResult<()>;
}

/// `peersim.transport.Transport`.
pub trait Transport<R: SimRng> {
    fn send(
        &mut self,
        src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()>;

    fn latency(&mut self, src: NodeId, dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64>;
}

/// See [`Protocol::delivery`].
#[derive(Clone, Copy, Debug)]
pub enum Delivery {
    /// After a uniform random delay, both ends included.
    Uniform { min: i64, max: i64 },
    /// Lost with the probability `loss`, and otherwise what the transport `over` does.
    Lossy { loss: f32, over: Pid },
}

/// An object travelling through the event queue.
pub trait Event: Any {
    /// Fully-qualified name of the Java class this stands for; traces record it.
    fn java_class(&self) -> &'static str;

    /// Visits every node the event refers to, as [`Protocol::node_refs`] does. The node it
    /// is sent to is known without it.
    fn node_refs(&self, _visit: &mut dyn FnMut(NodeId)) {}

    /// Whether the event waits if it is due while its node is down, for timers that should
    /// outlive an outage. It is then delivered when [`Sim::set_up`] brings the node back, at that
    /// time. Until then a [timer](Sim::add_timer) can be cancelled. If the node is killed, the
    /// events that wait for it are gone.
    /// Otherwise it is dropped, as in PeerSim. Cycles have `nextcycle.persistschedule` of the
    /// `CDScheduler` for that.
    fn held_while_down(&self) -> bool {
        false
    }

    /// The size of the message, in any unit. Transports that count add it up in
    /// [`Traffic`](crate::Traffic).
    fn size(&self) -> u64 {
        0
    }

    /// A copy, for transports that duplicate messages:
    /// `Some(Box::new(self.clone()))`. `None` means that it cannot be duplicated.
    fn clone_event(&self) -> Option<Box<dyn Event>> {
        None
    }

    /// The message of a [`LocalProtocol`](crate::LocalProtocol) in this event.
    #[doc(hidden)]
    fn message(&self) -> Option<&dyn Event> {
        None
    }
}

impl dyn Event {
    /// [`clone_event`](Event::clone_event), or an error if there is none.
    pub fn duplicate(&self) -> SimResult<Box<dyn Event>> {
        self.clone_event().ok_or_else(|| {
            SimError::illegal_argument(format!(
                "{} cannot be duplicated, because it does not implement Event::clone_event",
                self.java_class()
            ))
        })
    }

    /// `event instanceof T`.
    pub fn is<T: Event>(&self) -> bool {
        (self as &dyn Any).is::<T>()
    }

    /// The event as a `T` if it is one. Unlike `downcast` this keeps the
    /// event, so a chain of `if let` can try one type after another.
    pub fn downcast_ref<T: Event>(&self) -> Option<&T> {
        (self as &dyn Any).downcast_ref()
    }

    /// The Java cast `(T) event`.
    pub fn downcast<T: Event>(self: Box<Self>) -> SimResult<Box<T>> {
        let class = self.java_class();
        (self as Box<dyn Any>)
            .downcast()
            .map_err(|_| SimError::class_cast(class, std::any::type_name::<T>()))
    }
}

/// `peersim.core.Control`.
pub trait Control<R: SimRng> {
    /// True asks the engine to stop.
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool>;

    /// The times to run at, for a schedule that `at`, `step`, `from` and `until` cannot
    /// express, such as churn replayed from a trace. `None` uses those parameters.
    ///
    /// Both engines call this once per experiment, after the initializers have run and the control
    /// is built, so `sim` has the configuration and the network at the start of the run. They
    /// take the next time after each run that does not stop the simulation. In the cycle-driven
    /// engine a time is a cycle number. Times must not be negative and each must be later than
    /// the one before, or the run fails.
    /// The four parameters are not read, but `FINAL` still adds a run after the simulation.
    /// Initializers run once and never call this.
    ///
    /// ```
    /// use peersim_core::*;
    ///
    /// struct Leave {
    ///     times: Vec<i64>,
    /// }
    ///
    /// impl<R: SimRng> Control<R> for Leave {
    ///     fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
    ///         sim.remove_last_node()?;
    ///         Ok(false)
    ///     }
    ///
    ///     fn schedule(&mut self, _: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
    ///         Some(Box::new(std::mem::take(&mut self.times).into_iter()))
    ///     }
    /// }
    /// ```
    fn schedule(&mut self, _sim: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
        None
    }
}

/// `peersim.dynamics.NodeInitializer`.
pub trait NodeInitializer<R: SimRng> {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()>;
}

/// `peersim.edsim.NextCycleEvent` and its subclasses: the event that runs a cycle of a
/// `CdProtocol` under the event-driven engine and reschedules itself.
pub trait NextCycleEvent<R: SimRng> {
    fn java_class(&self) -> &'static str;
    fn clone_event(&self) -> Box<dyn NextCycleEvent<R>>;
    fn next_delay(&mut self, step: i64, sim: &mut Sim<R>) -> i64;

    /// The same without the simulation, for time windows (`simulation.threads`). `None` means
    /// that it cannot be used there.
    fn cadence(&self) -> Option<Cadence> {
        None
    }
}

/// When the next cycle of a node starts.
#[derive(Clone, Copy, Debug)]
pub enum Cadence {
    /// One step later.
    Fixed,
    /// After 1 to twice the step, less one.
    Random,
    /// At a random point of every interval of one step. Holds the start of the last interval.
    Regular(Option<i64>),
}

impl Cadence {
    pub fn next_delay(&mut self, step: i64, now: i64, rng: &mut impl RandomSource) -> i64 {
        match self {
            Cadence::Fixed => step,
            Cadence::Random => 1 + rng.next_long_bound((step << 1) - 1),
            Cadence::Regular(window_start) => {
                let earliest = window_start.unwrap_or(now) + step;
                let start = if earliest > now {
                    earliest
                } else {
                    now - (now - earliest) % step + step
                };
                *window_start = Some(start);
                let offset = step - 1 - rng.next_long_bound(step);
                start - now + offset
            }
        }
    }
}
