//! The PeerSim 1.0.5 simulator: core model, both engines and the stock components.
//!
//! A protocol is written against [`Protocol`] and the capability traits next to it, a
//! control against [`Control`]; both are made known to a run through a [`Registry`] under
//! the Java class name configurations use for them.

pub mod cli;
pub mod components;
pub mod engine;
mod error;
mod network;
mod protocol;
mod reflect;
mod registry;
mod sim;

pub use error::{catch, throw, SimError, SimResult};
pub use network::{FailState, Network, NodeId};
pub use protocol::{
    CdProtocol, Control, EdProtocol, Event, Linkable, NextCycleEvent, NodeInitializer,
    Num, Pid, Protocol, SingleValue, Transport,
};
pub use reflect::{find_action, find_getter, find_setter, JavaNum, JavaType, JavaValue, Method};
pub use registry::{ClassEntry, Ctor, Registry};
pub use sim::{
    KernelRng, Protocols, Sim, SimRng, State, TraceObserver, UntracedRng, PHASE_UNKNOWN,
    POST_SIMULATION,
};

pub use javarand::{JavaRandom, RandomSource};
pub use psconfig::{Config, ConfigError, LoadError, Properties};
pub use pskernel::IncrementalStats;
pub use pstrace::NullTracer;
