//! `peersim.Simulator` and the two engines.

pub mod cd;
pub mod ed;

use crate::error::{SimError, SimResult};
use crate::sim::{Sim, SimRng};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    CycleDriven,
    EventDriven,
}

impl Engine {
    /// `Simulator.getSimID`: `simulation.cycles` wins over `simulation.endtime`.
    pub fn of(has: impl Fn(&str) -> bool) -> Option<Engine> {
        if has("simulation.cycles") {
            Some(Engine::CycleDriven)
        } else if has("simulation.endtime") {
            Some(Engine::EventDriven)
        } else {
            None
        }
    }
}

/// `Simulator.main` from after the configuration is loaded. Returns the engine that ran,
/// `None` if the configuration selects none.
pub fn run<R: SimRng>(sim: &mut Sim<R>) -> SimResult<Option<Engine>> {
    let started = Instant::now();
    if sim.config.contains("simulation.stdout") {
        return Err(SimError::Unsupported("simulation.stdout".into()));
    }
    let experiments = sim.config.get_int_or("simulation.experiments", 1)?;
    let Some(engine) = Engine::of(|name| sim.config.contains(name)) else {
        eprintln!("Simulator: unable to determine simulation engine type");
        return Ok(None);
    };
    for k in 0..experiments {
        let seed = if k > 0 {
            sim.rng.next_long()
        } else {
            initial_seed(sim)?
        };
        sim.rng.set_seed(seed);
        eprintln!(
            "Simulator: starting experiment {k} invoking {}",
            match engine {
                Engine::CycleDriven => "peersim.cdsim.CDSimulator",
                Engine::EventDriven => "peersim.edsim.EDSimulator",
            }
        );
        eprintln!("Random seed: {}", sim.rng.last_seed());
        sim.println("\n\n");
        match engine {
            Engine::CycleDriven => cd::next_experiment(sim)?,
            Engine::EventDriven => ed::next_experiment(sim)?,
        }
    }
    if sim.config.contains("__t") {
        sim.println(started.elapsed().as_millis());
    }
    if sim.config.contains("__x") {
        return Err(SimError::Unsupported("__x (Network.test)".into()));
    }
    Ok(Some(engine))
}

/// The static initializer of `CommonState`.
fn initial_seed<R: SimRng>(sim: &Sim<R>) -> SimResult<i64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let seed = sim.config.get_long_or("random.seed", now)?;
    if sim.config.contains("random") {
        let class = sim.class_name("random")?;
        if class != "peersim.util.ExtendedRandom" && class != "trace.TracingRandom" {
            return Err(SimError::Unsupported(format!("random generator {class}")));
        }
    }
    Ok(seed)
}

/// `runInitializers` of both engines: all are constructed before the first one runs.
fn run_initializers<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let names = sim.config.get_names("init")?;
    let mut inits = Vec::with_capacity(names.len());
    for name in &names {
        inits.push(sim.new_control(name)?);
    }
    for (name, init) in names.iter().zip(&mut inits) {
        eprintln!(
            "- Running initializer {name}: class {}",
            sim.class_name(name)?
        );
        init.execute(sim)?;
    }
    Ok(())
}
