use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Num, Pid};
use crate::reflect::{find_getter, GetFn};
use crate::sim::{Sim, SimRng};
use std::cmp::Ordering;

/// `peersim.vector.SingleValueComparator`: orders nodes by the value of a `SingleValue`
/// protocol.
pub struct SingleValueComparator {
    pid: Pid,
}

impl SingleValueComparator {
    pub fn new(pid: Pid) -> Self {
        SingleValueComparator { pid }
    }

    /// PeerSim 1.0.5 takes the sign of `(int) (v1 - v2)`: values less than 1 apart, and a
    /// NaN with anything, compare as equal.
    pub fn compare<R: SimRng>(&self, sim: &Sim<R>, a: NodeId, b: NodeId) -> SimResult<Ordering> {
        let values = sim.protocols.single_value(self.pid)?;
        let (a, b) = (values.value(a), values.value(b));
        Ok(if sim.compat_1_0_5 {
            ((a - b) as i32).cmp(&0)
        } else {
            double_compare(a, b)
        })
    }
}

/// `peersim.vector.VectorComparator`: orders nodes by what a getter returns.
pub struct VectorComparator<R: SimRng> {
    pid: Pid,
    method: GetFn<R>,
}

/// `Double.compare`: -0.0 is below 0.0, and NaN is equal to itself and above the rest.
fn double_compare(a: f64, b: f64) -> Ordering {
    let bits = |v: f64| {
        if v.is_nan() {
            i64::MAX
        } else {
            v.to_bits() as i64
        }
    };
    match a.partial_cmp(&b) {
        Some(order) if order.is_ne() => order,
        _ => bits(a).cmp(&bits(b)),
    }
}

impl<R: SimRng> VectorComparator<R> {
    pub fn new(pid: Pid, method_name: &str, sim: &Sim<R>) -> SimResult<Self> {
        let (_, method) = find_getter(sim.protocols.get(pid)?, method_name)
            .map_err(SimError::illegal_argument)?;
        Ok(VectorComparator { pid, method })
    }

    /// `compareTo` of the boxed results.
    pub fn compare(&self, sim: &Sim<R>, a: NodeId, b: NodeId) -> SimResult<Ordering> {
        let protocol = sim.protocols.get(self.pid)?;
        let a = (self.method)(protocol, a, &sim.network)?;
        let b = (self.method)(protocol, b, &sim.network)?;
        Ok(match a {
            Num::Float(_) | Num::Double(_) => double_compare(a.double_value(), b.double_value()),
            _ => a.long_value().cmp(&b.long_value()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::vector::SingleValueHolder;
    use crate::{Registry, TraceObserver};
    use peersim_javarand::JavaRandom;
    use peersim_config::{Config, Properties};
    use peersim_trace::NullTracer;

    #[test]
    fn close_values_are_ordered() {
        let mut properties = Properties::new();
        properties.load_parsed("network.size 2\nprotocol.v SingleValueHolder\n").unwrap();
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        let config = Config::new(properties).unwrap();
        let mut sim = Sim::new(config, Registry::new(), rng, Box::new(std::io::sink()), 0);
        sim.reset_network().unwrap();
        let (a, b) = (sim.network.get(0), sim.network.get(1));
        let values = &mut sim.protocols.column_mut::<SingleValueHolder>(0).unwrap().value;
        values[a.slot()] = 0.25;
        values[b.slot()] = 0.75;
        let comparator = SingleValueComparator::new(0);
        assert_eq!(comparator.compare(&sim, a, b), Ok(Ordering::Less));
        sim.compat_1_0_5 = true;
        assert_eq!(comparator.compare(&sim, a, b), Ok(Ordering::Equal));
    }
}
