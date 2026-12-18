//! `peersim.cdsim.CDSimulator`.

use super::{ed, run_initializers, Engine};
use crate::components::cdsim::FullNextCycle;
use crate::error::{SimError, SimResult};
use crate::protocol::Control;
use crate::sim::{Sim, SimRng, TraceObserver, PHASE_UNKNOWN, POST_SIMULATION};
use crate::Registry;
use javarand::JavaRandom;
use psconfig::Config;
use pstrace::NullTracer;

pub fn next_experiment<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let cycles = sim.config.get_int("simulation.cycles")?;
    sim.init_common_state()?;
    if sim.state.clock.end_time() < 0 {
        sim.state
            .clock
            .set_end_time(cycles.into())
            .map_err(|e| SimError::runtime(e.to_string()))?;
    }
    sim.state.set_cycle(0);
    sim.state.phase = PHASE_UNKNOWN;
    eprintln!("CDSimulator: resetting");
    reset_network(sim)?;
    eprintln!("CDSimulator: running initializers");
    run_initializers(sim)?;

    let check_names = sim
        .config
        .is_checking()
        .then(|| sim.config.get_names("control"))
        .transpose()?;
    // the default cycle is built first and runs last
    let default_cycle = if sim.config.contains("simulation.nodefaultcycle") {
        None
    } else {
        let control: Box<dyn Control<R>> = Box::new(FullNextCycle::new(" ", sim)?);
        Some((control, sim.scheduler(" ", true)?))
    };
    let names = match check_names {
        Some(names) => names,
        None => sim.config.get_names("control")?,
    };
    let mut controls = Vec::with_capacity(names.len() + 1);
    for name in &names {
        controls.push((sim.new_control(name)?, sim.scheduler(name, true)?));
    }
    controls.extend(default_cycle);
    eprintln!("CDSimulator: loaded controls [{}]", names.join(", "));

    eprintln!("CDSimulator: starting simulation");
    for cycle in 0..cycles {
        sim.state.set_cycle(cycle);
        let mut stop = false;
        for (control, schedule) in &mut controls {
            if schedule.active(cycle.into()) {
                stop = stop || control.execute(sim)?;
            }
        }
        if stop {
            break;
        }
        eprintln!("CDSimulator: cycle {cycle} done");
    }
    sim.state.phase = POST_SIMULATION;
    for (control, schedule) in &mut controls {
        if schedule.fin {
            control.execute(sim)?;
        }
    }
    Ok(())
}

pub fn check_config(mut config: Config, engine: Engine) -> SimResult<()> {
    let duration = match engine {
        Engine::CycleDriven => "simulation.cycles",
        Engine::EventDriven => "simulation.endtime",
    };
    config.set_property(duration, "0");
    let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
    let mut sim = Sim::new(config, Registry::new(), rng, Box::new(std::io::stdout()), 0);
    let result = crate::catch(|| match engine {
        Engine::CycleDriven => next_experiment(&mut sim),
        Engine::EventDriven => ed::next_experiment(&mut sim),
    })
    .and_then(|result| result);
    let finished = sim
        .finish()
        .map_err(|error| SimError::runtime(error.to_string()));
    result.and(finished)
}

pub(super) fn reset_network<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let result = sim.reset_network();
    if sim.config.is_checking() {
        if let Err(SimError::Config(
            error @ (psconfig::ConfigError::Illegal { name, .. }
            | psconfig::ConfigError::Missing { name, .. }),
        )) = &result
        {
            if name == "network.node" || name.starts_with("protocol.") {
                sim.config.check_result(Err(error.clone()), ())?;
                return Err(SimError::null_pointer("Node or protocol is null"));
            }
        }
    }
    result
}
