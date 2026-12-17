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

    /// The sign of `(int) (v1 - v2)`: values less than 1 apart, and a NaN with anything,
    /// compare as equal.
    pub fn compare<R: SimRng>(&self, sim: &Sim<R>, a: NodeId, b: NodeId) -> SimResult<Ordering> {
        let values = sim.protocols.single_value(self.pid)?;
        Ok(((values.value(a) - values.value(b)) as i32).cmp(&0))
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
