//! `peersim.dynamics.OscillatingNetwork`.

use crate::error::SimResult;
use crate::network::NodeId;
use crate::protocol::{Control, NodeInitializer};
use crate::sim::{Sim, SimRng};
use std::f64::consts::PI;

/// Makes the network size follow a sine wave between `minsize` and `maxsize`.
pub struct OscillatingNetwork<R: SimRng> {
    period: i32,
    minsize: i32,
    maxsize: i32,
    inits: Vec<Box<dyn NodeInitializer<R>>>,
}

impl<R: SimRng> OscillatingNetwork<R> {
    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let period = sim.config.get_int(&format!("{prefix}.period"))?;
        let maxsize = sim
            .config
            .get_int_or(&format!("{prefix}.maxsize"), i32::MAX)?;
        let minsize = sim.config.get_int_or(&format!("{prefix}.minsize"), 0)?;
        let mut inits = Vec::new();
        for name in sim.config.get_names(&format!("{prefix}.init"))? {
            inits.push(sim.new_node_initializer(&name)?);
        }
        Ok(OscillatingNetwork {
            period,
            minsize,
            maxsize,
            inits,
        })
    }
}

impl<R: SimRng> Control<R> for OscillatingNetwork<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let amplitude = self.maxsize.wrapping_sub(self.minsize) / 2;
        let phase = sim.time() as f64 / f64::from(self.period) * PI;
        let newsize = (self.maxsize.wrapping_add(self.minsize) / 2)
            .wrapping_add((javamath::sin(phase) * f64::from(amplitude)) as i32);
        let diff = newsize.wrapping_sub(sim.network.size() as i32);
        if diff < 0 {
            for _ in 0..diff.wrapping_neg() {
                let victim = sim.rng.next_int_bound(sim.network.size() as i32) as usize;
                sim.remove_node(victim)?;
            }
        } else {
            for _ in 0..diff {
                let node = sim.clone_node(NodeId::PROTOTYPE)?;
                for init in &mut self.inits {
                    init.initialize(node, sim)?;
                }
                sim.network.add(node);
            }
        }
        Ok(false)
    }
}
