//! What a protocol author implements.
//!
//! A Java protocol is one object per node. Here a protocol is one value per protocol id that
//! holds the state of every node (a column, indexed by [`NodeId::slot`]) and whose methods
//! take the node they act for. Reaching into another node's state of the same protocol is
//! therefore plain indexing; other protocols are reached through `Sim::protocols`.

use crate::error::{SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::sim::{Sim, SimRng, State};
use std::any::Any;

/// A protocol id: the position of the protocol in the configuration's protocol order.
pub type Pid = usize;

/// `peersim.core.Protocol` for all nodes at once. The capability methods stand in for
/// Java's `instanceof`: return `Some(self)` from each one the type implements.
pub trait Protocol<R: SimRng>: Any {
    /// Fully-qualified name of the Java class this stands for.
    fn java_class(&self) -> &'static str;

    /// Java `clone()`: appends the state of a new node, copied from `from`. Called once per
    /// new node in slot order, so the new node's slot is the column's current length. A
    /// freshly constructed column holds one node, the prototype.
    fn clone_node(&mut self, from: NodeId);

    /// `Cleanable.onKill`.
    fn on_kill(&mut self, _node: NodeId) {}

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
    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }
    fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
        None
    }
    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        None
    }

    /// The numeric getters the vector package may call by name (`getter` parameters).
    /// `Err` carries the message of Java's `NoSuchMethodException`.
    fn find_getter(&self, name: &str) -> Result<(MethodId, NumType), String> {
        if name == "getValue" && self.single_value().is_some() {
            return Ok((0, NumType::Double));
        }
        Err(format!(
            "No getter method for method {name} in class {}",
            self.java_class()
        ))
    }

    fn call_getter(&self, _method: MethodId, node: NodeId) -> Num {
        Num::Double(self.single_value().map_or(f64::NAN, |v| v.value(node)))
    }

    /// The numeric setters the vector package may call by name (`setter` parameters).
    fn find_setter(&self, name: &str) -> Result<(MethodId, NumType), String> {
        if name == "setValue" && self.single_value().is_some() {
            return Ok((0, NumType::Double));
        }
        Err(format!(
            "No setter method for method {name} in class {}",
            self.java_class()
        ))
    }

    /// `value` has the type `find_setter` reported.
    fn call_setter(&mut self, _method: MethodId, node: NodeId, value: Num) {
        if let (Some(v), Num::Double(value)) = (self.single_value_mut(), value) {
            v.set_value(node, value);
        }
    }
}

/// Chosen by a protocol to tell its getters and setters apart.
pub type MethodId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumType {
    Int,
    Long,
    Float,
    Double,
    Boolean,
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
            Num::Float(v) => write!(f, "{}", javafmt::JavaFloat(v)),
            Num::Double(v) => write!(f, "{}", javafmt::JavaDouble(v)),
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

/// `peersim.cdsim.CDProtocol`.
pub trait CdProtocol<R: SimRng> {
    /// While this runs the column is checked out of `sim.protocols`: reach its own state
    /// through `self`.
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()>;
}

/// `peersim.edsim.EDProtocol`.
pub trait EdProtocol<R: SimRng> {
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

/// An object travelling through the event queue.
pub trait Event: Any {
    /// Fully-qualified name of the Java class this stands for; traces record it.
    fn java_class(&self) -> &'static str;
}

impl dyn Event {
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
}
