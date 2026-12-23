//! A simulator with its own components: a cycle-driven protocol, an event-driven protocol
//! with a timer, and the controls that start and observe them.
//!
//! ```sh
//! cargo run -p own-components -- run examples/own-components/cycle.txt
//! cargo run -p own-components -- run examples/own-components/event.txt
//! cargo run -p own-components -- run examples/own-components/event.txt simulation.threads=1
//! cargo run -p own-components -- sweep examples/own-components/cycle.txt 'range.k=init.rnd.k;2,4,8'
//! cargo run -p own-components -- check examples/own-components/event.txt
//! ```

mod agreement;
mod max_gossip;
mod max_push;

use agreement::Agreement;
use max_gossip::MaxGossip;
use max_push::{MaxPush, StartTimers};
use peersim_core::cli::{self, Components};
use peersim_core::{Local, Registry, SimRng};

struct Mine;

impl Components for Mine {
    const REUSE_PROCESS: bool = true;

    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.protocol("user.MaxGossip", |_, _| Ok(Box::new(MaxGossip::new())));
        registry.protocol("user.MaxPush", |prefix, sim| {
            Ok(Box::new(Local::new(MaxPush::new(prefix, sim)?, 0.0)))
        });
        registry.control("user.StartTimers", |prefix, sim| {
            Ok(Box::new(StartTimers::new(prefix, sim)?))
        });
        registry.control("user.Agreement", |prefix, sim| {
            Ok(Box::new(Agreement::new(prefix, sim)?))
        });
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let args = args.collect();
    std::process::exit(match command.as_deref() {
        Some("run") => cli::run::<Mine>(args),
        Some("sweep") => peersim_range::sweep::run::<Mine>(args),
        Some("check") => peersim_range::check::run::<Mine>(args),
        _ => {
            eprintln!("usage: own-components run|sweep|check <config> [key=value ...]");
            2
        }
    });
}
