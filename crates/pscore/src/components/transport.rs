//! `peersim.transport`: `UniformRandomTransport` and `UnreliableTransport`.

use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Event, Pid, Protocol, Transport};
use crate::sim::{Sim, SimRng};

/// Reliable delivery after a uniform random delay.
pub struct UniformRandomTransport {
    min: i64,
    range: i64,
}

impl UniformRandomTransport {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let min = sim.config.get_long(&format!("{prefix}.mindelay"))?;
        let maxdelay = format!("{prefix}.maxdelay");
        let max = sim.config.get_long_or(&maxdelay, min)?;
        if max < min {
            return Err(SimError::illegal_parameter(
                maxdelay,
                "The maximum latency cannot be smaller than the minimum latency",
            ));
        }
        Ok(UniformRandomTransport {
            min,
            range: max.wrapping_sub(min).wrapping_add(1),
        })
    }

    fn delay<R: SimRng>(&self, sim: &mut Sim<R>) -> i64 {
        if self.range == 1 {
            self.min
        } else {
            self.min + sim.rng.next_long_bound(self.range)
        }
    }
}

impl<R: SimRng> Protocol<R> for UniformRandomTransport {
    fn java_class(&self) -> &'static str {
        "peersim.transport.UniformRandomTransport"
    }

    fn clone_node(&mut self, _from: NodeId) {}

    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        Some(self)
    }
}

impl<R: SimRng> Transport<R> for UniformRandomTransport {
    fn send(
        &mut self,
        _src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        let delay = self.delay(sim);
        sim.add_event(delay, msg, dest, pid)
    }

    fn latency(&mut self, _src: NodeId, _dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        Ok(self.delay(sim))
    }
}

/// Drops messages with a fixed probability and hands the rest to another transport.
pub struct UnreliableTransport {
    transport: Pid,
    loss: f32,
    name: String,
}

impl UnreliableTransport {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let transport = sim.config.get_pid(&format!("{prefix}.transport"))? as Pid;
        Ok(UnreliableTransport {
            transport,
            loss: sim.config.get_double(&format!("{prefix}.drop"))? as f32,
            name: sim
                .config
                .lookup_pid_name(transport as i32)
                .unwrap_or_default()
                .to_string(),
        })
    }
}

impl<R: SimRng> Protocol<R> for UnreliableTransport {
    fn java_class(&self) -> &'static str {
        "peersim.transport.UnreliableTransport"
    }

    fn clone_node(&mut self, _from: NodeId) {}

    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        Some(self)
    }
}

impl<R: SimRng> Transport<R> for UnreliableTransport {
    fn send(
        &mut self,
        src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        if sim.rng.next_float() >= self.loss {
            sim.send(self.transport, src, dest, msg, pid)
                .map_err(|e| match e {
                    SimError::Java {
                        class: "java.lang.ClassCastException",
                        ..
                    } => SimError::illegal_argument(format!(
                        "Protocol {} does not implement Transport",
                        self.name
                    )),
                    e => e,
                })?;
        }
        Ok(())
    }

    fn latency(&mut self, src: NodeId, dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        sim.latency(self.transport, src, dest)
    }
}
