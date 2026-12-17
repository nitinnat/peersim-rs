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
    /// By pid: whether the protocol is a `CdProtocol`.
    is_cd: Vec<bool>,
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
        let mut is_cd = Vec::with_capacity(sim.protocols.len());
        for pid in 0..sim.protocols.len() {
            is_cd.push(sim.protocols.get_mut(pid)?.cd().is_some());
        }
        Ok(FullNextCycle {
            getpair,
            shuffle,
            schedules,
            pids: (0..is_cd.len()).collect(),
            is_cd,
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
        let cycle = i64::from(sim.state.cycle());
        if self.shuffle {
            self.rperm.reset(sim.network.size());
        }
        let mut j = 0;
        while j < sim.network.size() {
            let node = if self.getpair {
                let size = sim.network.size() as i32;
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
                if !self.is_cd[pid] {
                    continue;
                }
                sim.with_protocol(pid, |column, sim| match column.cd() {
                    Some(cd) => cd.next_cycle(node, pid, sim),
                    None => Ok(()),
                })?;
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
pub struct DaemonProtocol<R: SimRng> {
    controls: Vec<Box<dyn Control<R>>>,
    step: i32,
}

impl<R: SimRng> DaemonProtocol<R> {
    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let step = sim.config.get_int_or(&format!("{prefix}.cstep"), 1)?;
        let names = sim.config.get_names(&format!("{prefix}.control"))?;
        let mut controls = Vec::with_capacity(names.len());
        for name in &names {
            controls.push(sim.new_control(name)?);
        }
        eprintln!("{prefix}: loaded controls [{}]", names.join(", "));
        Ok(DaemonProtocol { controls, step })
    }
}

impl<R: SimRng> crate::protocol::Protocol<R> for DaemonProtocol<R> {
    fn java_class(&self) -> &'static str {
        "peersim.cdsim.DaemonProtocol"
    }

    fn clone_node(&mut self, _from: crate::network::NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn crate::protocol::CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> crate::protocol::CdProtocol<R> for DaemonProtocol<R> {
    fn next_cycle(&mut self, _: crate::network::NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        if self.step == 0 {
            return Err(SimError::java("java.lang.ArithmeticException", "/ by zero"));
        }
        if sim.state.cycle_t() % self.step != 0 {
            return Ok(());
        }
        for control in &mut self.controls {
            control.execute(sim)?;
        }
        Ok(())
    }
}
