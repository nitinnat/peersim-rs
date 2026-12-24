use peersim_core::*;

/// Prints how many nodes hold the largest value, and stops the run once all of them do.
pub struct Agreement {
    prefix: String,
    pid: Pid,
}

impl Agreement {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Agreement {
            prefix: prefix.to_string(),
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for Agreement {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let protocol = sim.protocols.single_value(self.pid)?;
        let values = || sim.network.nodes().iter().map(|&node| protocol.value(node));
        let max = values().fold(f64::NEG_INFINITY, f64::max);
        let holders = values().filter(|&value| value == max).count();
        sim.println(format_args!("{}: {} {holders}", self.prefix, sim.time()));
        sim.report(&self.prefix, [("holders", holders.into()), ("max", max.into())]);
        Ok(holders == sim.network.size())
    }
}
