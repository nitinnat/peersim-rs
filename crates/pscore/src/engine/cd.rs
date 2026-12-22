//! `peersim.cdsim.CDSimulator`.

use super::{ed, run_initializers, Engine, Schedule};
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
            .set_end_time(cycles.into(), sim.compat_1_0_5)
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
        Some((control, Schedule::configured(sim.scheduler(" ", true)?)))
    };
    let mut controls = Vec::with_capacity(names.len() + 1);
    for name in &names {
        let (control, mut schedule) = sim.scheduled_control(name, true)?;
        schedule.advance()?;
        controls.push((control, schedule));
    }
    controls.extend(default_cycle);
    eprintln!("CDSimulator: loaded controls [{}]", names.join(", "));

    eprintln!("CDSimulator: starting simulation");
    let cycles = if sim.is_recovering() { 0 } else { cycles };
    'cycles: for cycle in 0..cycles {
        sim.state.set_cycle(cycle);
        for (control, schedule) in &mut controls {
            if !schedule.active(i64::from(cycle)) {
                continue;
            }
            let stop = control.execute(sim)?;
            schedule.advance()?;
            if stop {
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

/// Builds one experiment without running it. By default every error is reported in `config`'s
/// format and the result says whether there was none. In compatibility mode the error that
/// stopped the check is returned instead, and those reported before it do not count.
pub fn check_config<C: Components>(mut config: Config, engine: Engine) -> SimResult<bool> {
    let duration = match engine {
        Engine::CycleDriven => "simulation.cycles",
        Engine::EventDriven => "simulation.endtime",
    };
    if config.properties().compat_1_0_5 {
        config.set_property(duration, "0");
    }
    let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
    let mut registry = Registry::new();
    C::register(&mut registry);
    let mut sim = Sim::new(config, registry, rng, Box::new(std::io::stdout()), 0);
    let result = crate::catch(|| match engine {
        Engine::CycleDriven => next_experiment(&mut sim),
        Engine::EventDriven => ed::next_experiment(&mut sim),
    })
    .and_then(|result| result);
    let finished = sim
        .finish()
        .map_err(|error| SimError::runtime(error.to_string()));
    let result = result.and(finished);
    if sim.compat_1_0_5 {
        return result.map(|()| true);
    }
    if let Err(error) = result {
        sim.config.report_error(error.message());
    }
    Ok(!sim.config.has_reported_error())
}

pub(super) fn reset_network<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let result = sim.reset_network();
    // components cannot be built without the protocols, but their classes can be looked up
    if result.is_err() && sim.is_recovering() {
        for section in ["init", "control"] {
            for name in sim.config.get_names(section)? {
                if let Err(error) = sim.class_name(&name) {
                    sim.recover(error)?;
                }
            }
        }
    }
    if sim.config.is_checking() && sim.compat_1_0_5 {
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
