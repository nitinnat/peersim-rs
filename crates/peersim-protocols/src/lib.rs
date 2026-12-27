//! Well-known protocols that PeerSim 1.0.5 does not have. The `peersim`, `rangesim` and
//! `checkconfig` commands offer them next to the stock components.
//!
//! | Module | Protocol | Example |
//! | --- | --- | --- |
//! | [`kademlia`] | The Kademlia distributed hash table | [`configs/kademlia.txt`](https://github.com/nitinnat/peersim-rs/blob/main/crates/peersim-protocols/configs/kademlia.txt) |
//! | [`chord`] | The Chord distributed hash table | [`configs/chord.txt`](https://github.com/nitinnat/peersim-rs/blob/main/crates/peersim-protocols/configs/chord.txt) |
//! | [`hyparview`] | The HyParView membership protocol, with broadcast by flooding or by Plumtree | [`configs/hyparview.txt`](https://github.com/nitinnat/peersim-rs/blob/main/crates/peersim-protocols/configs/hyparview.txt) |
//! | [`gossipsub`] | GossipSub, the publish/subscribe protocol of libp2p, and flooding | [`configs/gossipsub.txt`](https://github.com/nitinnat/peersim-rs/blob/main/crates/peersim-protocols/configs/gossipsub.txt) |
//! | [`raft`] | The Raft consensus algorithm, for many small clusters | [`configs/raft.txt`](https://github.com/nitinnat/peersim-rs/blob/main/crates/peersim-protocols/configs/raft.txt) |
//!
//! All of them also run in time windows (`simulation.threads`).
//!
//! A program with components of its own adds these with
//! [`Library::register`](peersim_core::cli::Components::register):
//!
//! ```
//! use peersim_core::cli::Components;
//! use peersim_core::{Registry, SimRng};
//!
//! struct Mine;
//!
//! impl Components for Mine {
//!     fn register<R: SimRng>(registry: &mut Registry<R>) {
//!         peersim_protocols::Library::register(registry);
//!         // then its own
//!     }
//! }
//! ```
//!
//! # Adding a protocol
//!
//! - One module per protocol, with a `register` function that [`Library`] calls. Its
//!   documentation lists the components with their parameters, says what an observer prints
//!   and names the publications that it follows and where it departs from them.
//! - Classes are called `protocols.<module>.<Class>`. Configurations usually give only the last
//!   part, so it has to be unlike all others: the class of the protocol has its name, and those
//!   of its controls and observers start with it, such as `Kademlia` and `KademliaObserver`.
//! - An observer prints its name, the time and its values, and reports the same values with
//!   column names for `--results`. No column is called `experiment`, `time`, `control` or
//!   `final`, which every table has.
//! - A component that belongs to a protocol gets it with `pid_of`, which names the parameter if it
//!   is another protocol.
//! - A parameter that has no effect because of another one is not read, so that the commands warn
//!   about it.
//! - Random numbers come from `sim.rng` or the context of the handler only, so that the seed
//!   fixes a run.
//! - [`Library`] keeps the reuse of memory under churn switched on, so all components have to
//!   meet the conditions of [`Sim::reuse_slots`](peersim_core::Sim::reuse_slots).
//! - A protocol whose handlers change only their own node is a
//!   [`LocalProtocol`](peersim_core::LocalProtocol) and also runs in time windows
//!   (`simulation.threads=1`). For one that does not, the table above and its documentation say so.
//! - `configs/<module>*.txt` are examples that run as they are, in seconds. `tests/<module>.rs`
//!   runs them and compares measurements with published results, with fixed seeds and with
//!   limits that have room for another random stream.

pub mod chord;
pub mod hyparview;
pub mod gossipsub;
pub mod kademlia;
pub mod raft;

use peersim_core::cli::Components;
use peersim_core::{Local, LocalProtocol, Pid, Registry, Sim, SimError, SimResult, SimRng, Value};
use std::any::Any;

/// All protocols of this crate.
pub struct Library;

impl Components for Library {
    const REUSE_PROCESS: bool = true;

    fn register<R: SimRng>(registry: &mut Registry<R>) {
        let reuse_slots = registry.reuse_slots;
        hyparview::register(registry);
        gossipsub::register(registry);
        kademlia::register(registry);
        chord::register(registry);
        raft::register(registry);
        registry.reuse_slots = reuse_slots;
    }
}

/// The protocol that the parameter `protocol` names. It has to be a `P`, which is called `class`.
fn pid_of<P: LocalProtocol, R: SimRng>(prefix: &str, class: &str, sim: &Sim<R>) -> SimResult<Pid> {
    let name = format!("{prefix}.protocol");
    let pid = sim.config.get_pid(&name)? as Pid;
    let protocol = sim.protocols.get(pid)?;
    if (protocol as &dyn Any).is::<Local<P>>() {
        return Ok(pid);
    }
    let protocol = protocol.java_class().rsplit('.').next().unwrap_or_default();
    let value = sim.config.get_string(&name)?;
    Err(SimError::illegal_parameter(name, format!("{value} is of class {protocol}, not {class}")))
}

/// Prints a line of an observer, and reports it with the names of the columns.
fn observe<R: SimRng, const N: usize>(sim: &mut Sim<R>, name: &str, columns: [(&'static str, Value); N]) {
    let mut line = format!("{name}: {}", sim.time());
    for (_, value) in &columns {
        line += &format!(" {value}");
    }
    sim.println(line);
    sim.report(name, columns);
}
