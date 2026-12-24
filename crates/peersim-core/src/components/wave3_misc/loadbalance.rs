//! The `example.loadbalance` package.

use crate::components::stats_string;
use crate::components::vector::SingleValueHolder;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{CdProtocol, Control, Pid, Protocol, SingleValue};
use crate::reflect::{JavaType, Method};
use crate::results::stats_columns;
use crate::sim::{Protocols, Sim, SimRng};
use peersim_javafmt::JavaDouble;
use peersim_kernel::IncrementalStats;
use std::fmt::Write as _;

const BASIC: &str = "example.loadbalance.BasicBalance";
const AVG: &str = "example.loadbalance.AvgBalance";

/// `BasicBalance` and its subclass `AvgBalance`: a node moves load to or from the neighbour
/// whose load differs most, limited by a per-cycle quota on both sides.
pub struct BasicBalance {
    holder: SingleValueHolder,
    quota_value: f64,
    quota: Vec<f64>,
    avg: bool,
    average: Option<f64>,
}

/// The static fields of `AvgBalance`. Nothing resets them, so in 1.0.5 only the first
/// instance to run in the first experiment computes the average.
#[derive(Default)]
struct Average(Option<f64>);

impl BasicBalance {
    fn with_class<R: SimRng>(prefix: &str, sim: &Sim<R>, avg: bool) -> SimResult<Self> {
        let quota_value = f64::from(sim.config.get_int_or(&format!("{prefix}.quota"), 1)?);
        Ok(BasicBalance {
            holder: SingleValueHolder::new(if avg { AVG } else { BASIC }),
            quota_value,
            quota: vec![quota_value],
            avg,
            average: None,
        })
    }

    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Self::with_class(prefix, sim, false)
    }

    /// `new AvgBalance(prefix)`.
    pub fn new_avg<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Self::with_class(prefix, sim, true)
    }

    /// `doTransfer`.
    fn transfer(&mut self, node: NodeId, neighbor: NodeId) {
        let (node, neighbor) = (node.slot(), neighbor.slot());
        let value = &mut self.holder.value;
        let (mut a1, mut a2) = (value[node], value[neighbor]);
        let trans = peersim_javamath::min(
            peersim_javamath::min(((a1 - a2) / 2.0).abs(), self.quota[node]),
            self.quota[neighbor],
        );
        if a1 <= a2 {
            a1 += trans;
            a2 -= trans;
        } else {
            a1 -= trans;
            a2 += trans;
        }
        value[node] = a1;
        self.quota[node] -= trans;
        value[neighbor] = a2;
        self.quota[neighbor] -= trans;
    }

    fn basic_cycle<R: SimRng>(&mut self, node: NodeId, pid: Pid, sim: &Sim<R>) -> SimResult<()> {
        let linkable = sim.protocols.linkable(sim.linkable_pid(pid)?)?;
        if self.quota[node.slot()] == 0.0 {
            return Ok(());
        }
        let value = &self.holder.value;
        let mut neighbor = None;
        let mut maxdiff = 0.0;
        for i in 0..linkable.degree(node, &sim.network) {
            let peer = linkable.neighbor(node, i, &sim.network);
            if !sim.network.is_up(peer) || self.quota[peer.slot()] == 0.0 {
                continue;
            }
            let d = (value[node.slot()] - value[peer.slot()]).abs();
            if d > maxdiff {
                neighbor = Some(peer);
                maxdiff = d;
            }
        }
        if let Some(neighbor) = neighbor {
            self.transfer(node, neighbor);
        }
        Ok(())
    }

    /// `AvgBalance.getOverloadedPeer` and `getUnderloadedPeer`, which differ in one comparison.
    fn peer_across_average<R: SimRng>(
        &self,
        node: NodeId,
        pid: Pid,
        sim: &Sim<R>,
        average: f64,
        overloaded: bool,
    ) -> SimResult<Option<NodeId>> {
        let linkable = sim.protocols.linkable(sim.linkable_pid(pid)?)?;
        let value = self.holder.value[node.slot()];
        let mut found = None;
        let mut maxdiff = 0.0;
        for i in 0..linkable.degree(node, &sim.network) {
            let peer = linkable.neighbor(node, i, &sim.network);
            if !sim.network.is_up(peer) || self.quota[peer.slot()] == 0.0 {
                continue;
            }
            let other = self.holder.value[peer.slot()];
            if (value >= average && other >= average) || (value <= average && other <= average) {
                continue;
            }
            let d = (value - other).abs();
            // the original's underloaded search tests `d < maxdiff` with maxdiff starting at
            // 0, so it never finds anyone
            let farther = if overloaded || !sim.compat_1_0_5 {
                d > maxdiff
            } else {
                d < maxdiff
            };
            if farther {
                found = Some(peer);
                maxdiff = d;
            }
        }
        Ok(found)
    }

    fn avg_cycle<R: SimRng>(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let compat = sim.compat_1_0_5;
        let known = if compat {
            sim.statics::<Average>().0
        } else {
            self.average
        };
        let average = known.unwrap_or_else(|| {
            let mut sum = 0.0;
            for n in sim.network.nodes() {
                sum += self.holder.value[n.slot()];
            }
            let value = sum / sim.network.size() as f64;
            if compat {
                sim.statics::<Average>().0 = Some(value);
            } else {
                self.average = Some(value);
            }
            sim.println(format_args!("AVG only once {}", JavaDouble(value)));
            value
        });
        let near = |balance: &Self, n: NodeId| (balance.holder.value[n.slot()] - average).abs() < 1.0;
        if near(self, node) {
            return sim.network.set_up(node, false);
        }
        if self.quota[node.slot()] == 0.0 {
            return Ok(());
        }
        let overloaded = self.holder.value[node.slot()] < average;
        let peer = self.peer_across_average(node, pid, sim, average, overloaded)?;
        if let Some(peer) = peer {
            self.transfer(node, peer);
        }
        if near(self, node) {
            sim.network.set_up(node, false)?;
        }
        match peer {
            Some(peer) if near(self, peer) => sim.network.set_up(peer, false),
            _ => Ok(()),
        }
    }
}

impl<R: SimRng> Protocol<R> for BasicBalance {
    fn java_class(&self) -> &'static str {
        if self.avg {
            AVG
        } else {
            BASIC
        }
    }

    fn clone_node(&mut self, from: NodeId) {
        self.holder.clone_node(from);
        self.quota.push(self.quota[from.slot()]);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.holder.clone_into(from, to);
        self.quota[to.slot()] = self.quota[from.slot()];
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

    fn methods(&self) -> Vec<Method<R>> {
        let mut methods = Method::inherited(self);
        methods.push(Method::declared(
            "nextCycle",
            &[JavaType::Object, JavaType::Int],
            JavaType::Void,
        ));
        methods
    }
}

impl<R: SimRng> CdProtocol<R> for BasicBalance {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        if self.avg {
            self.avg_cycle(node, pid, sim)
        } else {
            self.basic_cycle(node, pid, sim)
        }
    }
}

/// `(BasicBalance) node.getProtocol(pid)`.
fn balance<R: SimRng>(protocols: &mut Protocols<R>, pid: Pid) -> SimResult<&mut BasicBalance> {
    let class = protocols.get(pid)?.java_class();
    protocols
        .column_mut(pid)
        .map_err(|_| SimError::class_cast(class, BASIC))
}

/// Prints the average, maximum, minimum and variance of the load and the number of nodes
/// with none.
pub struct LBObserver {
    name: String,
    pid: Pid,
    show_values: bool,
}

impl LBObserver {
    pub fn new<R: SimRng>(name: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(LBObserver {
            name: name.to_string(),
            pid: sim.config.get_pid(&format!("{name}.protocol"))? as Pid,
            show_values: sim.config.contains(&format!("{name}.show_values")),
        })
    }
}

impl<R: SimRng> Control<R> for LBObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
        let mut zeros = 0;
        let mut shown = format!("{}: ", self.name);
        if sim.network.size() > 0 {
            let values = sim.protocols.single_value(self.pid)?;
            for &node in sim.network.nodes() {
                let value = values.value(node);
                stats.add(value);
                if value == 0.0 {
                    zeros += 1;
                }
                if self.show_values {
                    let _ = write!(shown, "{}:", JavaDouble(value));
                }
            }
        }
        if self.show_values {
            sim.println(shown);
        }
        sim.println(format_args!(
            "{}: {} {} {} {} {zeros} {}",
            self.name,
            sim.time(),
            JavaDouble(stats.average()),
            JavaDouble(stats.max()),
            JavaDouble(stats.min()),
            JavaDouble(stats.var())
        ));
        sim.report(
            &self.name,
            [
                ("average", stats.average().into()),
                ("max", stats.max().into()),
                ("min", stats.min().into()),
                ("zeros", zeros.into()),
                ("variance", stats.var().into()),
            ],
        );
        if self.show_values && sim.is_reporting() {
            for i in 0..sim.network.size() {
                let value = sim.protocols.single_value(self.pid)?.value(sim.network.get(i));
                sim.report(&self.name, [("node", i.into()), ("value", value.into())]);
            }
        }
        Ok(false)
    }
}

/// Prints statistics of the quota left at each node.
pub struct QuotaObserver {
    name: String,
    pid: Pid,
}

impl QuotaObserver {
    pub fn new<R: SimRng>(name: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(QuotaObserver {
            name: name.to_string(),
            pid: sim.config.get_pid(&format!("{name}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for QuotaObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
        if sim.network.size() > 0 {
            let quota = &balance(&mut sim.protocols, self.pid)?.quota;
            for node in sim.network.nodes() {
                stats.add(quota[node.slot()]);
            }
        }
        sim.println(format_args!(
            "{}: {} {}",
            self.name,
            sim.time(),
            stats_string(&stats.to_fields())
        ));
        sim.report(&self.name, stats_columns(&stats));
        Ok(false)
    }
}

/// Gives every node its full quota again.
pub struct ResetQuota {
    pid: Pid,
}

impl ResetQuota {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(ResetQuota {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for ResetQuota {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if sim.network.size() > 0 {
            let balance = balance(&mut sim.protocols, self.pid)?;
            for node in sim.network.nodes() {
                balance.quota[node.slot()] = balance.quota_value;
            }
        }
        Ok(false)
    }
}

/// The package's own linear initializer: values from `min` to `max` in network order.
pub struct LinearDistributionInitializer {
    max: f64,
    min: f64,
    pid: Pid,
}

impl LinearDistributionInitializer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let max = sim.config.get_double(&format!("{prefix}.max"))?;
        Ok(LinearDistributionInitializer {
            max,
            min: sim.config.get_double_or(&format!("{prefix}.min"), -max)?,
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for LinearDistributionInitializer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.size();
        if size == 0 {
            return Ok(false);
        }
        let step = (self.max - self.min) / (size as f64 - 1.0);
        let values = sim.protocols.single_value_mut(self.pid)?;
        for (i, &node) in sim.network.nodes().iter().enumerate() {
            values.set_value(node, i as f64 * step + self.min);
        }
        Ok(false)
    }
}
