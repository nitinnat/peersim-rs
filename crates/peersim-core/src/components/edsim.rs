//! `peersim.edsim`: `CDScheduler` and the `NextCycleEvent` family.

use super::split_whitespace_java;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Cadence, Control, NextCycleEvent, NodeInitializer, Pid};
use crate::results::Value;
use crate::sim::{Queued, Sim, SimRng, WhileDown};

/// Schedules the first cycle of cycle-driven protocols under the event-driven engine.
pub struct CDScheduler<R: SimRng> {
    events: Vec<Box<dyn NextCycleEvent<R>>>,
    pids: Vec<Pid>,
    randstart: bool,
    while_down: WhileDown,
}

impl<R: SimRng> CDScheduler<R> {
    /// The static initializer of the Java class: runs once, and its failure is an `Error`.
    pub fn init_schedules(sim: &mut Sim<R>) -> SimResult<()> {
        if sim.cd_schedules.is_some() {
            return Ok(());
        }
        let names = sim
            .config
            .get_names("protocol")
            .map_err(|_| SimError::initializer())?;
        let mut schedules = Vec::with_capacity(names.len());
        for (pid, name) in names.iter().enumerate() {
            let is_cd = sim
                .protocols
                .get_mut(pid)
                .map_err(|_| SimError::initializer())?
                .cd()
                .is_some();
            schedules.push(if is_cd {
                Some(
                    sim.scheduler(name, false)
                        .map_err(|_| SimError::initializer())?,
                )
            } else {
                None
            });
        }
        sim.cd_schedules = Some(schedules);
        Ok(())
    }

    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let parameter = format!("{prefix}.protocol");
        let protocols = sim.config.get_string(&parameter)?;
        let nextcycle = format!("{prefix}.nextcycle");
        let mut pids = Vec::new();
        let mut events = Vec::new();
        for name in split_whitespace_java(&protocols) {
            let pid = sim.config.lookup_pid(name)? as Pid;
            if sim.protocols.get_mut(pid)?.cd().is_none() {
                return Err(SimError::illegal_parameter(
                    parameter,
                    "Only CDProtocols are accepted here",
                ));
            }
            pids.push(pid);
            events.push(if sim.config.contains(&nextcycle) {
                sim.new_next_cycle(&nextcycle)?
            } else {
                Box::new(FixedNextCycle)
            });
        }
        Ok(CDScheduler {
            events,
            pids,
            randstart: sim.config.contains(&format!("{prefix}.randstart")),
            while_down: if sim.compat_1_0_5 {
                WhileDown::default()
            } else {
                WhileDown {
                    reschedule: sim.config.contains(&format!("{nextcycle}.persistschedule")),
                    execute: sim.config.contains(&format!("{nextcycle}.persistexec")),
                }
            },
        })
    }
}

impl<R: SimRng> Control<R> for CDScheduler<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut i = 0;
        while i < sim.network.size() {
            self.initialize(sim.network.get(i), sim)?;
            i += 1;
        }
        Ok(false)
    }
}

impl<R: SimRng> NodeInitializer<R> for CDScheduler<R> {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        let time = sim.time();
        for (event, &pid) in self.events.iter().zip(&self.pids) {
            let schedule = sim
                .cd_schedules
                .as_ref()
                .and_then(|all| all.get(pid)?.as_ref());
            let Some((step, from, until)) = schedule.map(|s| (s.step, s.from, s.until)) else {
                return Err(SimError::Java {
                    class: "java.lang.NullPointerException",
                    message: None,
                });
            };
            let event = event.clone_event();
            let delay = if self.randstart {
                sim.rng.next_long_bound(step)
            } else {
                0
            };
            let next = time.max(from).wrapping_add(delay);
            if next < until {
                let queued = Queued::NextCycle {
                    event,
                    node,
                    pid: pid as u8,
                    while_down: self.while_down,
                };
                sim.schedule(next.wrapping_sub(time), queued, pid)?;
            }
        }
        Ok(())
    }
}

/// Prints how many events the protocols have processed so far: the total, then the number of each
/// protocol that has messages or cycles, in the order of the configuration. PeerSim has no such
/// observer. The result columns are `events` and `events_NAME` for `protocol.NAME`. See
/// [`Sim::events_processed`] for what counts.
pub struct EventCounter {
    prefix: String,
}

impl EventCounter {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        if sim.state.is_cd() {
            return Err(SimError::illegal_parameter(prefix, "Only event-driven runs have events"));
        }
        Ok(EventCounter { prefix: prefix.to_string() })
    }
}

impl<R: SimRng> Control<R> for EventCounter {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut columns = vec![("events".to_string(), sim.events_processed())];
        for pid in 0..sim.protocols.len() {
            let column = sim.protocols.get_mut(pid)?;
            if column.cd().is_some() || column.ed().is_some() {
                let name = sim.protocols.name(pid);
                let name = name.strip_prefix("protocol.").unwrap_or(name);
                columns.push((format!("events_{name}"), sim.events_processed_by(pid)));
            }
        }
        let counts: Vec<_> = columns.iter().map(|(_, count)| count.to_string()).collect();
        sim.println(format_args!("{}: {}", self.prefix, counts.join(" ")));
        sim.report(&self.prefix, columns.iter().map(|(name, count)| (name.as_str(), Value::from(*count))));
        Ok(false)
    }
}

/// `NextCycleEvent`: the next cycle starts exactly one step later.
#[derive(Clone)]
pub struct FixedNextCycle;

impl<R: SimRng> NextCycleEvent<R> for FixedNextCycle {
    fn java_class(&self) -> &'static str {
        "peersim.edsim.NextCycleEvent"
    }

    fn clone_event(&self) -> Box<dyn NextCycleEvent<R>> {
        Box::new(self.clone())
    }

    fn next_delay(&mut self, step: i64, _sim: &mut Sim<R>) -> i64 {
        step
    }

    fn cadence(&self) -> Option<Cadence> {
        Some(Cadence::Fixed)
    }
}

/// The next cycle starts after a uniform random delay of 1 to twice the step, less one.
#[derive(Clone)]
pub struct RandNextCycle;

impl<R: SimRng> NextCycleEvent<R> for RandNextCycle {
    fn java_class(&self) -> &'static str {
        "peersim.edsim.RandNextCycle"
    }

    fn clone_event(&self) -> Box<dyn NextCycleEvent<R>> {
        Box::new(self.clone())
    }

    fn next_delay(&mut self, step: i64, sim: &mut Sim<R>) -> i64 {
        Cadence::Random.next_delay(step, sim.time(), &mut sim.rng)
    }

    fn cadence(&self) -> Option<Cadence> {
        Some(Cadence::Random)
    }
}

/// One cycle start at a random point of every interval of one step.
#[derive(Clone)]
pub struct RegRandNextCycle(Cadence);

impl Default for RegRandNextCycle {
    fn default() -> Self {
        RegRandNextCycle(Cadence::Regular(None))
    }
}

impl<R: SimRng> NextCycleEvent<R> for RegRandNextCycle {
    fn java_class(&self) -> &'static str {
        "peersim.edsim.RegRandNextCycle"
    }

    fn clone_event(&self) -> Box<dyn NextCycleEvent<R>> {
        Box::new(self.clone())
    }

    fn next_delay(&mut self, step: i64, sim: &mut Sim<R>) -> i64 {
        self.0.next_delay(step, sim.time(), &mut sim.rng)
    }

    fn cadence(&self) -> Option<Cadence> {
        Some(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registry, TraceObserver};
    use peersim_javarand::{JavaRandom, RandomSource};
    use peersim_config::{Config, Properties};
    use peersim_trace::NullTracer;

    #[test]
    fn regular_random_windows_keep_their_phase_after_skipped_cycles() {
        let rng = JavaRandom::with_observer(608, TraceObserver(NullTracer));
        let mut expected_rng = JavaRandom::new(608);
        let config = Config::new(Properties::new()).unwrap();
        let mut sim = Sim::new(config, Registry::new(), rng, Box::new(std::io::sink()), 0);
        let mut event = RegRandNextCycle::default();

        for (now, window) in [(7, 17), (23, 27), (57, 67), (102, 107)] {
            sim.state.clock.set_time(now);
            let draw = expected_rng.next_long_bound(10);
            assert_eq!(now + event.next_delay(10, &mut sim), window + 9 - draw);
        }
        assert_eq!(sim.rng.next_long(), expected_rng.next_long());
    }
}
