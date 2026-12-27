//! The `example.aggregation` and `example.edaggregation` packages.

use super::stats_string;
use super::vector::{value_stats, SingleValueHolder};
use crate::error::SimResult;
use crate::local::{LocalCtx, LocalProtocol};
use crate::network::NodeId;
use crate::protocol::{CdProtocol, Control, Event, Pid, Protocol, SingleValue};
use crate::results::stats_columns;
use crate::sim::{Sim, SimRng};

/// Averaging by pairwise exchange: a node and a random neighbour both take their mean.
pub struct AverageFunction {
    holder: SingleValueHolder,
}

impl AverageFunction {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        AverageFunction {
            holder: SingleValueHolder::new("example.aggregation.AverageFunction"),
        }
    }
}

impl<R: SimRng> Protocol<R> for AverageFunction {
    fn java_class(&self) -> &'static str {
        "example.aggregation.AverageFunction"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.holder.clone_node(from);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.holder.clone_into(from, to);
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(&self.holder)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        Some(&mut self.holder)
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for AverageFunction {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let linkable = sim.protocols.linkable(sim.linkable_pid(pid)?)?;
        let degree = linkable.degree(node, &sim.network);
        if degree > 0 {
            let r = sim.rng.next_int_bound(degree as i32) as usize;
            let peer = linkable.neighbor(node, r, &sim.network);
            if !sim.network.is_up(peer) {
                return Ok(());
            }
            let value = &mut self.holder.value;
            let mean = (value[node.slot()] + value[peer.slot()]) / 2.0;
            value[node.slot()] = mean;
            value[peer.slot()] = mean;
        }
        Ok(())
    }
}

/// Prints statistics of the values and stops the run once they are close enough.
pub struct AverageObserver {
    name: String,
    accuracy: f64,
    pid: Pid,
}

impl AverageObserver {
    pub fn new<R: SimRng>(name: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(AverageObserver {
            name: name.to_string(),
            accuracy: sim
                .config
                .get_double_or(&format!("{name}.accuracy"), -1.0)?,
            pid: sim.config.get_pid(&format!("{name}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for AverageObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let stats = value_stats(sim, self.pid)?;
        sim.println(format_args!(
            "{}: {} {}",
            self.name,
            sim.time(),
            stats_string(&stats.to_fields())
        ));
        sim.report(&self.name, stats_columns(&stats));
        Ok(stats.std() <= self.accuracy)
    }
}

/// Sets every value to zero except the first node's.
pub struct PeakDistributionInitializer {
    value: f64,
    pid: Pid,
}

impl PeakDistributionInitializer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(PeakDistributionInitializer {
            value: sim.config.get_double(&format!("{prefix}.value"))?,
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for PeakDistributionInitializer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let values = sim.protocols.single_value_mut(self.pid)?;
        for &node in sim.network.nodes() {
            values.set_value(node, 0.0);
        }
        values.set_value(sim.network.at(0)?, self.value);
        Ok(false)
    }
}

/// The event-driven averaging protocol: each cycle a node sends its value to a random
/// neighbour, which answers with its own; both then move half way.
pub struct AverageED;

#[derive(Clone)]
pub struct AverageMessage {
    value: f64,
    /// `None` in the answer, which must not be answered again.
    sender: Option<NodeId>,
}

impl Event for AverageMessage {
    fn java_class(&self) -> &'static str {
        "example.edaggregation.AverageMessage"
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        self.sender.into_iter().for_each(visit);
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

impl LocalProtocol for AverageED {
    type Node = f64;
    type Message = AverageMessage;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "example.edaggregation.AverageED"
    }

    fn cycle(&self, value: &mut f64, ctx: &mut impl LocalCtx<AverageMessage>) -> SimResult<()> {
        if let Some(peer) = ctx.random_neighbor()? {
            if ctx.network().is_up(peer) {
                let sender = Some(ctx.node());
                ctx.send(peer, AverageMessage { value: *value, sender })?;
            }
        }
        Ok(())
    }

    fn message(
        &self,
        value: &mut f64,
        message: AverageMessage,
        ctx: &mut impl LocalCtx<AverageMessage>,
    ) -> SimResult<()> {
        if let Some(sender) = message.sender {
            ctx.send(sender, AverageMessage { value: *value, sender: None })?;
        }
        *value = (*value + message.value) / 2.0;
        Ok(())
    }

    fn value(value: &f64) -> Option<f64> {
        Some(*value)
    }

    fn set_value(node: &mut f64, value: f64) {
        *node = value;
    }
}
