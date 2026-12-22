//! `peersim.cdsim`: `FullNextCycle`, `NextCycle` and `Shuffle`.

use super::split_whitespace_java;
use crate::error::{SimError, SimResult};
use crate::protocol::{Control, Pid};
use crate::sim::{KernelRng, Sim, SimRng};
use pskernel::{RandPermutation, Scheduler};

/// Runs one cycle of the cycle-driven protocols on every node. Built with
/// [`FullNextCycle::selected`] it is `NextCycle`, which runs a chosen list of protocols.
pub struct FullNextCycle {
    getpair: bool,
    shuffle: bool,
    schedules: Vec<Scheduler>,
    /// The protocols to run on each node, in order.
    pids: Vec<Pid>,
    rperm: RandPermutation,
}

impl FullNextCycle {
    pub fn new<R: SimRng>(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let getpair = sim.config.contains(&format!("{prefix}.getpair"));
        let shuffle = sim.config.contains(&format!("{prefix}.shuffle"));
        let names = sim.config.get_names("protocol")?;
        let mut schedules = Vec::with_capacity(names.len());
        for name in &names {
            schedules.push(sim.scheduler(name, true)?);
        }
        Ok(FullNextCycle {
            getpair,
            shuffle,
            pids: (0..schedules.len()).collect(),
            schedules,
            rperm: RandPermutation::new(),
        })
    }

    /// `new NextCycle(prefix)`.
    pub fn selected<R: SimRng>(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let mut control = Self::new(prefix, sim)?;
        let protocols = sim.config.get_string(&format!("{prefix}.protocol"))?;
        control.pids.clear();
        for name in split_whitespace_java(&protocols) {
            control.pids.push(sim.config.lookup_pid(name)? as Pid);
        }
        Ok(control)
    }
}

impl<R: SimRng> Control<R> for FullNextCycle {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let cycle = i64::from(sim.state.cycle()?);
        if self.shuffle {
            self.rperm.reset(sim.network.size());
        }
        let mut j = 0;
        while j < sim.network.size() {
            let node = if self.getpair {
                let size = sim.network.java_size();
                sim.network.get(sim.rng.next_int_bound(size) as usize)
            } else if self.shuffle {
                let index =
                    self.rperm
                        .next(&mut KernelRng(&mut sim.rng))
                        .ok_or(SimError::Java {
                            class: "java.util.NoSuchElementException",
                            message: None,
                        })?;
                sim.network.get(index)
            } else {
                sim.network.get(j)
            };
            let step = j as i32;
            j += 1;
            if !sim.network.is_up(node) {
                continue;
            }
            sim.state.node = node;
            sim.state.set_cycle_t(step);
            for &pid in &self.pids {
                if !self.schedules[pid].active(cycle) {
                    continue;
                }
                sim.state.pid = pid;
                sim.next_cycle(pid, node)?;
                if !sim.network.is_up(node) {
                    break;
                }
            }
        }
        Ok(false)
    }
}

/// Shuffles the order of the nodes in the network.
pub struct Shuffle;

impl<R: SimRng> Control<R> for Shuffle {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.network.shuffle(&mut sim.rng);
        Ok(false)
    }
}

/// `DaemonProtocol`: runs controls from inside the cycle, every `cstep` node steps.
pub struct DaemonProtocol<R: SimRng>(std::marker::PhantomData<R>);

/// The static fields of `DaemonProtocol`: all its instances run the controls of the one
/// constructed last.
struct DaemonControls<R: SimRng> {
    controls: Vec<Box<dyn Control<R>>>,
    step: i32,
    running: bool,
}

impl<R: SimRng> Default for DaemonControls<R> {
    fn default() -> Self {
        DaemonControls {
            controls: Vec::new(),
            step: 0,
            running: false,
        }
    }
}

impl<R: SimRng> DaemonProtocol<R> {
    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        sim.statics::<DaemonControls<R>>().step =
            sim.config.get_int_or(&format!("{prefix}.cstep"), 1)?;
        let names = sim.config.get_names(&format!("{prefix}.control"))?;
        sim.statics::<DaemonControls<R>>().controls = Vec::new();
        let mut controls = Vec::with_capacity(names.len());
        for name in &names {
            controls.push(sim.new_control(name)?);
        }
        sim.statics::<DaemonControls<R>>().controls = controls;
        eprintln!("{prefix}: loaded controls [{}]", names.join(", "));
        Ok(DaemonProtocol(std::marker::PhantomData))
    }
}

impl<R: SimRng> crate::protocol::Protocol<R> for DaemonProtocol<R> {
    fn java_class(&self) -> &'static str {
        "peersim.cdsim.DaemonProtocol"
    }

    fn clone_node(&mut self, _from: crate::network::NodeId) {}

    fn clone_into(&mut self, _from: crate::network::NodeId, _to: crate::network::NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn crate::protocol::CdProtocol<R>> {
        Some(self)
    }

    fn detached_cycle(
        &self,
    ) -> Option<fn(crate::network::NodeId, Pid, &mut Sim<R>) -> SimResult<()>> {
        Some(Self::cycle)
    }
}

impl<R: SimRng> crate::protocol::CdProtocol<R> for DaemonProtocol<R> {
    fn next_cycle(&mut self, node: crate::network::NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        Self::cycle(node, pid, sim)
    }
}

impl<R: SimRng> DaemonProtocol<R> {
    fn cycle(_: crate::network::NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let cycle_t = sim.state.cycle_t()?;
        let step = sim.statics::<DaemonControls<R>>().step;
        if step == 0 {
            return Err(SimError::java("java.lang.ArithmeticException", "/ by zero"));
        }
        if cycle_t.wrapping_rem(step) != 0 {
            return Ok(());
        }
        let shared = sim.statics::<DaemonControls<R>>();
        if shared.running {
            // a control that runs the cycle of this protocol again never returns
            return Err(SimError::Java {
                class: "java.lang.StackOverflowError",
                message: None,
            });
        }
        shared.running = true;
        let mut controls = std::mem::take(&mut shared.controls);
        for control in &mut controls {
            control.execute(sim)?;
        }
        let shared = sim.statics::<DaemonControls<R>>();
        shared.controls = controls;
        shared.running = false;
        Ok(())
    }
}
