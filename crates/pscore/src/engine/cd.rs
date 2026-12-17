//! `peersim.cdsim.CDSimulator`.

use super::run_initializers;
use crate::components::cdsim::FullNextCycle;
use crate::error::{SimError, SimResult};
use crate::protocol::Control;
use crate::sim::{Sim, SimRng, PHASE_UNKNOWN, POST_SIMULATION};

pub fn next_experiment<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let cycles = sim.config.get_int("simulation.cycles")?;
    if sim.state.clock.end_time() < 0 {
        sim.state
            .clock
            .set_end_time(cycles.into())
            .map_err(|e| SimError::runtime(e.to_string()))?;
    }
    sim.state.set_cycle(0);
    sim.state.phase = PHASE_UNKNOWN;
    eprintln!("CDSimulator: resetting");
    sim.reset_network()?;
    eprintln!("CDSimulator: running initializers");
    run_initializers(sim)?;

    // the default cycle is built first and runs last
    let default_cycle = if sim.config.contains("simulation.nodefaultcycle") {
        None
    } else {
        let control: Box<dyn Control<R>> = Box::new(FullNextCycle::new(" ", sim)?);
        Some((control, sim.scheduler(" ", true)?))
    };
    let names = sim.config.get_names("control")?;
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
