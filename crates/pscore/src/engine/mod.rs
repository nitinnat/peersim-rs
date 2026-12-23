//! `peersim.Simulator` and the two engines.

pub mod cd;
pub mod ed;
pub(crate) mod windows;

use crate::components::wave3_graph::overlay::Overlay;
use crate::error::{catch, SimError, SimResult};
use crate::protocol::Control;
use crate::sim::{Sim, SimRng};
use pskernel::Scheduler;
use pstrace::Tracer;
use std::time::Instant;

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
    // ConfigContainer.debug reads stack[pos - 1] with pos == 0 on the first lookup.
    if sim.config.properties().get("debug.config") == Some("context") {
        return Err(SimError::index_out_of_bounds(-1, if sim.rng.tracer().enabled() { 6 } else { 5 }));
    }
    sim.redirect_stdout().map_err(|error| match error {
        SimError::Config(error) => SimError::uncaught_config(error),
        error => error,
    })?;
    let experiments = sim
        .config
        .get_int_or("simulation.experiments", 1)
        .map_err(SimError::uncaught_config)?;
    let Some(engine) = Engine::of(|name| sim.config.contains(name)) else {
        eprintln!("Simulator: unable to determine simulation engine type");
        return Ok(None);
    };
    for k in 0..experiments {
        if k > 0 {
            let seed = sim.rng.next_long();
            sim.rng.set_seed(seed);
        }
        eprintln!(
            "Simulator: starting experiment {k} invoking {}",
            match engine {
                Engine::CycleDriven => "peersim.cdsim.CDSimulator",
                Engine::EventDriven => "peersim.edsim.EDSimulator",
            }
        );
        // the first use of `CommonState`
        sim.init_common_state()?;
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
        network_test(sim)?;
    }
    Ok(Some(engine))
}

enum Times {
    Configured(Scheduler),
    Own {
        name: String,
        times: Box<dyn Iterator<Item = i64>>,
    },
}

pub(crate) struct Schedule {
    times: Times,
    /// Negative if there is none.
    next: i64,
    fin: bool,
}

impl Schedule {
    pub(crate) fn new<R: SimRng>(
        name: &str,
        control: &mut dyn Control<R>,
        use_default: bool,
        sim: &Sim<R>,
    ) -> SimResult<Self> {
        let mut schedule = match control.schedule() {
            Some(times) => Schedule {
                times: Times::Own {
                    name: name.to_string(),
                    times,
                },
                next: -1,
                fin: sim.config.contains(&format!("{name}.FINAL")),
            },
            None => Self::configured(sim.scheduler(name, use_default)?),
        };
        schedule.advance()?;
        Ok(schedule)
    }

    pub(crate) fn configured(scheduler: Scheduler) -> Self {
        Schedule {
            fin: scheduler.fin,
            times: Times::Configured(scheduler),
            next: -1,
        }
    }

    fn active(&self, time: i64) -> bool {
        match &self.times {
            Times::Configured(scheduler) => scheduler.active(time),
            Times::Own { .. } => self.next == time,
        }
    }

    fn advance(&mut self) -> SimResult<()> {
        let previous = self.next;
        self.next = match &mut self.times {
            Times::Configured(scheduler) => scheduler.get_next(),
            Times::Own { name, times } => match times.next() {
                Some(time) if time <= previous => {
                    return Err(SimError::illegal_argument(if time < 0 {
                        format!("{name}: schedule has negative time {time}")
                    } else {
                        format!("{name}: schedule has time {time} after {previous}")
                    }));
                }
                time => time.unwrap_or(-1),
            },
        };
        Ok(())
    }
}

/// `Network.test`: everything it prints goes to stderr, which leaves what it throws.
fn network_test<R: SimRng>(sim: &Sim<R>) -> SimResult<()> {
    if sim.protocols.prototype_size().unwrap_or(0) == 0 && sim.network.slots() == 0 {
        return Err(SimError::null_pointer(
            "Cannot read the array length because \"peersim.core.Network.node\" is null",
        ));
    }
    for pid in 0..sim.protocols.len() {
        if sim.protocols.get(pid)?.linkable().is_some() {
            catch(|| psgraph::write_ucinet_dl(&Overlay::new(sim, pid), &mut std::io::sink()))?
                .map_err(|e| SimError::runtime(e.to_string()))?;
        }
    }
    Ok(())
}

/// `runInitializers` of both engines: all are constructed before the first one runs. Outside
/// compatibility mode, a configuration check only constructs them.
fn run_initializers<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let names = sim.config.get_names("init")?;
    let mut inits = Vec::with_capacity(names.len());
    for name in &names {
        inits.push(sim.new_control_uncast(name)?);
    }
    if sim.config.is_checking() {
        sim.config.get_names("init")?;
    }
    for (name, init) in names.iter().zip(inits) {
        if !sim.config.is_checking() {
            eprintln!("- Running initializer {name}: class {}", sim.class_name(name)?);
        }
        let result = match init {
            Ok(_) if sim.is_recovering() => Ok(false),
            init => init.and_then(|mut init| init.execute(sim)),
        };
        if let Err(error) = result {
            sim.recover(error)?;
        }
    }
    Ok(())
}
