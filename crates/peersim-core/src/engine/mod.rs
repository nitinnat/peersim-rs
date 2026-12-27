//! `peersim.Simulator` and the two engines.

pub mod cd;
pub mod ed;
mod team;
pub(crate) mod windows;

pub use windows::{automatic_threads, AUTO};

use crate::components::wave3_graph::overlay::Overlay;
use crate::error::{catch, SimError, SimResult};
use crate::protocol::Control;
use crate::sim::{Sim, SimRng};
use peersim_kernel::Scheduler;
use peersim_trace::Tracer;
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
        sim.experiment = k + 1;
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

const PAR_ORDER: &str = "simulation.control-order";

/// When the controls of a time run in an event-driven simulation, relative to the events of the
/// same time (`simulation.control-order`). The controls themselves run in the order of the
/// configuration.
///
/// Without this option, the normal engine does what PeerSim does. Among the events of a time it
/// draws the order at random: each has a priority from 0 to 255 (with the usual 8 bits,
/// `simulation.eventqueue.pbits`). The first control has priority 0, the second 1 and so on. So the
/// first control runs before almost all events of its time, except that 1 in 256 has the same
/// priority and may come first, and the `k`th after about `k - 1` in 256 of them. In time windows
/// (`simulation.threads`) all controls run first, also without the option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlOrder {
    /// `first`: before all events of the time. Events that a control schedules without delay run
    /// after all controls.
    First,
    /// `last`: each control runs when no events of the time are left. That includes events that
    /// other events or the controls before it have scheduled without delay. Only what the last
    /// control schedules without delay comes later.
    Last,
}

impl ControlOrder {
    fn of<R: SimRng>(sim: &Sim<R>, engine: Engine) -> SimResult<Option<Self>> {
        // not through `Config`, whose lookups can be logged
        if sim.config.properties().get(PAR_ORDER).is_none() {
            return Ok(None);
        }
        let refuse = |reason: &str| Err(SimError::illegal_parameter(PAR_ORDER, reason));
        if sim.compat_1_0_5 {
            return refuse("PeerSim 1.0.5 has no such option, so it cannot be used with PEERSIM_COMPAT=1.0.5");
        }
        if engine == Engine::CycleDriven {
            return refuse("Only event-driven runs have events at the time of a control");
        }
        match sim.config.get_string(PAR_ORDER)?.trim() {
            "first" => Ok(Some(ControlOrder::First)),
            "last" => Ok(Some(ControlOrder::Last)),
            _ => refuse("Possible values: first, last"),
        }
    }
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
        sim: &mut Sim<R>,
    ) -> SimResult<Self> {
        let mut schedule = match control.schedule(sim) {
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
            catch(|| peersim_graph::write_ucinet_dl(&Overlay::new(sim, pid), &mut std::io::sink()))?
                .map_err(|e| SimError::runtime(e.to_string()))?;
        }
    }
    Ok(())
}

/// `runInitializers` of both engines: all are constructed before the first one runs.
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
        if let Err(error) = init.and_then(|mut init| init.execute(sim)) {
            sim.recover(error)?;
        }
    }
    Ok(())
}
