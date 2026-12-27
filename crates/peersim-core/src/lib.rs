//! The PeerSim 1.0.5 simulator: core model, both engines and the stock components.
//!
//! To use your own protocols and controls, build a program that adds them to the stock ones
//! and runs a configuration file. It needs this crate, and `peersim-range` if it should also run
//! parameter sweeps and check configurations:
//!
//! ```toml
//! [dependencies]
//! peersim-core = { git = "https://github.com/nitinnat/peersim-rs" }
//! peersim-range = { git = "https://github.com/nitinnat/peersim-rs" }
//! ```
//!
//! # An event-driven protocol with a timer
//!
//! A timer is an event that a node sends to itself. Here every node prints the time once per
//! 10 time units, and a control sets the first timers.
//!
//! ```
//! use peersim_core::cli::{self, Components};
//! use peersim_core::*;
//!
//! struct Timer;
//!
//! impl Event for Timer {
//!     fn java_class(&self) -> &'static str {
//!         "user.Timer"
//!     }
//! }
//!
//! /// One value holds the state of all nodes. `ticks` has an entry per node.
//! struct Clock {
//!     ticks: Vec<u32>,
//! }
//!
//! impl<R: SimRng> Protocol<R> for Clock {
//!     fn java_class(&self) -> &'static str {
//!         "user.Clock"
//!     }
//!
//!     fn clone_node(&mut self, from: NodeId) {
//!         self.ticks.push(self.ticks[from.slot()]);
//!     }
//!
//!     // Not cycle-driven. A `CdProtocol` returns `Some(self)`.
//!     fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
//!         None
//!     }
//!
//!     fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
//!         Some(self)
//!     }
//! }
//!
//! impl<R: SimRng> EdProtocol<R> for Clock {
//!     fn process_event(
//!         &mut self,
//!         node: NodeId,
//!         pid: Pid,
//!         event: Box<dyn Event>,
//!         sim: &mut Sim<R>,
//!     ) -> SimResult<()> {
//!         if event.is::<Timer>() {
//!             self.ticks[node.slot()] += 1;
//!             let ticks = self.ticks[node.slot()];
//!             sim.println(format_args!("{}: node {} tick {ticks}", sim.time(), sim.network.id(node)));
//!             sim.add_event(10, Box::new(Timer), node, pid)?;
//!         }
//!         Ok(())
//!     }
//! }
//!
//! struct Start {
//!     pid: Pid,
//! }
//!
//! impl<R: SimRng> Control<R> for Start {
//!     fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
//!         for i in 0..sim.network.size() {
//!             sim.add_event(10, Box::new(Timer), sim.network.get(i), self.pid)?;
//!         }
//!         Ok(false) // `true` stops the run
//!     }
//! }
//!
//! struct Mine;
//!
//! impl Components for Mine {
//!     fn register<R: SimRng>(registry: &mut Registry<R>) {
//!         // The vector starts with the entry of the prototype, which the nodes are cloned from.
//!         registry.protocol("user.Clock", |_, _| Ok(Box::new(Clock { ticks: vec![0] })));
//!         registry.control("user.Start", |prefix, sim| {
//!             let pid = sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid;
//!             Ok(Box::new(Start { pid }))
//!         });
//!     }
//! }
//!
//! // A real program passes `std::env::args().skip(1).collect()`: a configuration file, then
//! // any `key=value` overrides.
//! let args = [
//!     "random.seed=1",
//!     "simulation.endtime=50",
//!     "network.size=3",
//!     "protocol.clock=user.Clock",
//!     "init.start=user.Start",
//!     "init.start.protocol=clock",
//! ];
//! let status = cli::run::<Mine>(args.map(String::from).to_vec());
//! assert_eq!(status, 0);
//! ```
//!
//! `peersim_range::sweep::run` and `peersim_range::check::run` take the same `Mine`. The `own-components`
//! crate under `examples/` in the repository uses all three, with a cycle-driven protocol,
//! an event-driven one that sends messages through a transport, and configuration files.
//!
//! # Protocols that change only their own node
//!
//! If the handlers read and change one node and reach others only by message, write the
//! protocol as a [`LocalProtocol`]. It takes less code, and event-driven runs can then use time
//! windows (`simulation.threads`), which are faster.
//!
//! # Lost messages and traffic
//!
//! `UnreliableTransport` and [`FaultyTransport`](components::faults::FaultyTransport), which also
//! has loss per link, bursts and duplicates, count what they send and lose.
//! [`sim.traffic(transport_pid)`](Sim::traffic) gives the numbers, and
//! [`sim.on_loss(...)`](Sim::on_loss) calls a function with every lost message. Messages have a
//! size if their type implements [`Event::size`].
//!
//! # Coming from Java
//!
//! The main difference: a Java protocol is one object per node, and a [`Protocol`] here is
//! one value for all nodes. It keeps each field in a `Vec` indexed by [`NodeId::slot`], so
//! another node's state of the same protocol is `self.value[peer.slot()]`.
//!
//! | Java | Rust |
//! | --- | --- |
//! | Class on the classpath | [`Registry::protocol`] or [`Registry::control`] in [`cli::Components`] |
//! | Constructor `MyProtocol(String prefix)` | The closure `\|prefix, sim\|` passed to `Registry` |
//! | `java peersim.Simulator config.txt` | Your own program, calling [`cli::run`] |
//! | `implements CDProtocol`, `EDProtocol`, `Linkable` | Implement [`CdProtocol`], [`EdProtocol`], [`Linkable`], and return `Some(self)` from `cd`, `ed`, or `linkable` and `linkable_mut` |
//! | `clone()` | [`Protocol::clone_node`], which adds one entry to each `Vec` |
//! | `(Node) node.clone()` | [`sim.clone_node(node)?`](Sim::clone_node), or [`sim.clone_node_with(node, pid, self)?`](Sim::clone_node_with) inside a protocol |
//! | `Node` | [`NodeId`], a number you can copy |
//! | `node.getID()`, `getIndex()`, `isUp()` | `sim.network.id(node)`, `index(node)`, `is_up(node)` |
//! | `Network.size()`, `Network.get(i)` | `sim.network.size()`, `sim.network.get(i)` |
//! | `peer.getProtocol(pid)` for the protocol that is running | `self`, with `peer.slot()` as the index |
//! | `(Other) node.getProtocol(otherPid)` | [`sim.protocols.column::<Other>(other_pid)?`](Protocols::column), or `column_mut` to change it |
//! | The same, to call a method that uses the simulation | [`sim.with_column::<Other, _>(...)`](Sim::with_column) |
//! | `FastConfig.getLinkable(pid)`, `getTransport(pid)` | `sim.linkable_pid(pid)?`, `sim.transport_pid(pid)?` |
//! | `Configuration.getInt(name, 5)` | `sim.config.get_int_or(name, 5)?` |
//! | `Configuration.getPid(name)` | `sim.config.get_pid(name)? as Pid` |
//! | `CommonState.r.nextInt(n)` | `sim.rng.next_int_bound(n)` |
//! | `CommonState.getTime()` | `sim.time()` |
//! | `EDSimulator.add(delay, event, node, pid)` | `sim.add_event(delay, Box::new(event), node, pid)?` |
//! | A control that implements `SchedulerI` (PeerSim trunk, after 1.0.5) | [`Control::schedule`] |
//! | `transport.send(src, dest, msg, pid)` | `sim.send(transport_pid, src, dest, Box::new(msg), pid)?` |
//! | Any object as an event | A type that implements [`Event`] |
//! | `event instanceof Ping`, `(Ping) event` | `event.is::<Ping>()`, `event.downcast_ref::<Ping>()` |
//! | Very many small messages | To save an allocation per message, change the box from `event.downcast::<Ping>()?` and send it again, or keep it in the protocol for a later message |
//! | `System.out.println(x)` | `sim.println(x)`, which also reaches traces and sweeps |
//! | Printed numbers that a script reads again | [`sim.report(&self.prefix, [("holders", holders.into())])`](Sim::report) next to `println`, for `--results` and [`results::run`] |
//! | Static fields | [`sim.statics::<T>()`](Sim::statics) |
//! | `new FileOutputStream(path)` | [`sim.create_file(path)`](Sim::create_file), which keeps files correct in parallel sweeps |
//! | `throw` | `return Err(...)` with a [`SimError`]. A `?` after a call passes its error on |

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

macro_rules! eprintln {
    ($($line:tt)*) => {
        peersim_config::log::line(format_args!($($line)*))
    };
}

macro_rules! progress {
    ($($line:tt)*) => {
        peersim_config::log::progress(format_args!($($line)*))
    };
}

pub mod cli;
pub mod components;
pub mod engine;
mod error;
mod local;
mod network;
mod protocol;
mod reflect;
mod registry;
pub mod results;
mod sim;
mod stream;
mod traffic;

pub use error::{catch, throw, SimError, SimResult};
pub use local::{Local, LocalCtx, LocalProtocol};
pub use network::{FailState, Network, NodeId};
pub use protocol::{
    Cadence, CdProtocol, Control, Delivery, EdProtocol, Event, Linkable, NextCycleEvent, NodeInitializer,
    Num, Pid, Protocol, SingleValue, Transport,
};
pub use reflect::{find_action, find_getter, find_setter, JavaNum, JavaType, JavaValue, Method};
pub use registry::{ClassEntry, Ctor, Registry};
pub use results::{stats_columns, Row, Value};
pub use sim::{
    KernelRng, Protocols, Sim, SimRng, State, TraceObserver, UntracedRng, PHASE_UNKNOWN,
    POST_SIMULATION,
};
pub use traffic::{Count, Loss, Traffic};

pub use peersim_javarand::{JavaRandom, RandomSource};
pub use peersim_config::{Config, ConfigError, LoadError, Properties};
pub use peersim_kernel::prefetch::prefetch;
pub use peersim_kernel::IncrementalStats;
pub use peersim_trace::NullTracer;
