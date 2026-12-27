//! `peersim.cdsim.CDSimulator`.

use super::{ed, run_initializers, windows, ControlOrder, Engine, Schedule};
use crate::cli::Components;
use crate::components::cdsim::FullNextCycle;
use crate::error::{SimError, SimResult};
use crate::protocol::Control;
use crate::sim::{Sim, SimRng, TraceObserver, PHASE_UNKNOWN, POST_SIMULATION};
use crate::Registry;
use peersim_javarand::JavaRandom;
use peersim_config::Config;
use peersim_trace::NullTracer;

pub fn next_experiment<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    windows::requested(sim, Engine::CycleDriven)?;
    ControlOrder::of(sim, Engine::CycleDriven)?;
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
        controls.push(sim.scheduled_control(name, true)?);
    }
    controls.extend(default_cycle);
    eprintln!("CDSimulator: loaded controls [{}]", names.join(", "));

    if sim.is_recovering() {
        return Ok(());
    }
    eprintln!("CDSimulator: starting simulation");
    'cycles: for cycle in 0..cycles {
        sim.state.set_cycle(cycle);
        for (control, schedule) in &mut controls {
            if !schedule.active(i64::from(cycle)) {
                continue;
            }
            if control.execute(sim)? {
                break 'cycles;
            }
            schedule.advance()?;
        }
        sim.free_slots(|_| {});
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

/// Builds one experiment without running it. Initializers run, because some errors
/// show up only then. By default no control runs, the output of components is discarded, also
/// that to [`Sim::create_file`], every error is reported in `config`'s format and the result says whether there was none. In
/// compatibility mode `FINAL` controls run too, the error that stopped the check is returned
/// instead, and those reported before it do not count.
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
    let stdout: Box<dyn std::io::Write> = if config.properties().compat_1_0_5 {
        Box::new(std::io::stdout())
    } else {
        Box::new(std::io::sink())
    };
    let mut sim = Sim::new(config, registry, rng, stdout, 0);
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
            error @ (peersim_config::ConfigError::Illegal { name, .. }
            | peersim_config::ConfigError::Missing { name, .. }),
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
