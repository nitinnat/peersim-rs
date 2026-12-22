//! `peersim.cdsim.CDSimulator`.

use super::{ed, run_initializers, Engine};
use crate::cli::Components;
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

    let names = sim.config.get_names("control")?;
    // the default cycle is built first and runs last
    let default_cycle = if sim.config.contains("simulation.nodefaultcycle") {
        None
    } else {
        let control: Box<dyn Control<R>> = Box::new(FullNextCycle::new(" ", sim)?);
        Some((control, sim.scheduler(" ", true)?))
    };
    let mut controls = Vec::with_capacity(names.len() + 1);
    for name in &names {
        controls.push((sim.new_control(name)?, sim.scheduler(name, true)?));
    }
    controls.extend(default_cycle);
    eprintln!("CDSimulator: loaded controls [{}]", names.join(", "));

    eprintln!("CDSimulator: starting simulation");
    'cycles: for cycle in 0..cycles {
        sim.state.set_cycle(cycle);
        let scheduled = controls
            .iter_mut()
            .filter(|(_, schedule)| schedule.active(i64::from(cycle)));
        for (control, _) in scheduled {
            if control.execute(sim)? {
                break 'cycles;
            }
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

pub fn check_config<C: Components>(mut config: Config, engine: Engine) -> SimResult<()> {
    let duration = match engine {
        Engine::CycleDriven => "simulation.cycles",
        Engine::EventDriven => "simulation.endtime",
    };
    config.set_property(duration, "0");
    let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
    let mut registry = Registry::new();
    C::register(&mut registry);
    let mut sim = Sim::new(config, registry, rng, Box::new(std::io::stdout()), 0);
    sim.compat_1_0_5 = crate::cli::compat_from_env().map_err(SimError::runtime)?;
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
