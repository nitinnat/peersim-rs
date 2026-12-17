//! `peersim.vector`: values held by protocols, seen as a vector over the network.

use super::stats_string;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{
    Control, MethodId, NodeInitializer, Num, NumType, Pid, Protocol, SingleValue,
};
use crate::sim::{Sim, SimRng};
use pskernel::IncrementalStats;

/// `SingleValueHolder`: one `f64` per node. Protocols that extend the Java class embed this
/// and hand it out from their `single_value` methods.
pub struct SingleValueHolder {
    class: &'static str,
    pub value: Vec<f64>,
}

impl SingleValueHolder {
    pub fn new(class: &'static str) -> Self {
        SingleValueHolder {
            class,
            value: vec![0.0],
        }
    }

    pub fn clone_node(&mut self, from: NodeId) {
        self.value.push(self.value[from.slot()]);
    }
}

impl SingleValue for SingleValueHolder {
    #[inline]
    fn value(&self, node: NodeId) -> f64 {
        self.value[node.slot()]
    }

    #[inline]
    fn set_value(&mut self, node: NodeId, value: f64) {
        self.value[node.slot()] = value;
    }
}

impl<R: SimRng> Protocol<R> for SingleValueHolder {
    fn java_class(&self) -> &'static str {
        self.class
    }

    fn clone_node(&mut self, from: NodeId) {
        SingleValueHolder::clone_node(self, from);
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(self)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        Some(self)
    }
}

/// `Getter` or `Setter`: a method of a protocol, named in the configuration and looked up
/// on first use.
struct Method {
    prefix: String,
    parameter: &'static str,
    default: &'static str,
    resolved: Option<(Pid, MethodId, NumType)>,
}

impl Method {
    fn resolve<R: SimRng>(
        &mut self,
        sim: &Sim<R>,
        find: impl FnOnce(&dyn Protocol<R>, &str) -> Result<(MethodId, NumType), String>,
    ) -> SimResult<(Pid, MethodId, NumType)> {
        if let Some(resolved) = self.resolved {
            return Ok(resolved);
        }
        let pid = sim.config.get_pid(&format!("{}.protocol", self.prefix))? as Pid;
        let parameter = format!("{}.{}", self.prefix, self.parameter);
        let name = sim.config.get_string_or(&parameter, self.default);
        let (method, kind) = find(sim.protocols.get(pid)?, &name).map_err(|e| {
            SimError::illegal_parameter(parameter, format!("java.lang.NoSuchMethodException: {e}"))
        })?;
        Ok(*self.resolved.insert((pid, method, kind)))
    }
}

/// `peersim.vector.Getter`.
pub struct Getter(Method);

impl Getter {
    pub fn new(prefix: &str) -> Self {
        Getter(Method {
            prefix: prefix.to_string(),
            parameter: "getter",
            default: "getValue",
            resolved: None,
        })
    }

    /// `get(Node)`; a boolean comes back as 1 or 0.
    pub fn get<R: SimRng>(&mut self, sim: &Sim<R>, node: NodeId) -> SimResult<Num> {
        let (pid, method, _) = self.0.resolve(sim, |p, name| p.find_getter(name))?;
        Ok(sim.protocols.get(pid)?.call_getter(method, node))
    }
}

/// `peersim.vector.Setter`.
pub struct Setter(Method);

impl Setter {
    pub fn new(prefix: &str) -> Self {
        Setter(Method {
            prefix: prefix.to_string(),
            parameter: "setter",
            default: "setValue",
            resolved: None,
        })
    }

    fn resolve<R: SimRng>(&mut self, sim: &Sim<R>) -> SimResult<(Pid, MethodId, NumType)> {
        self.0.resolve(sim, |p, name| p.find_setter(name))
    }

    pub fn is_integer<R: SimRng>(&mut self, sim: &Sim<R>) -> SimResult<bool> {
        let (_, _, kind) = self.resolve(sim)?;
        Ok(matches!(kind, NumType::Long | NumType::Int))
    }

    /// `set(Node, long)`.
    pub fn set_long<R: SimRng>(
        &mut self,
        sim: &mut Sim<R>,
        node: NodeId,
        value: i64,
    ) -> SimResult<()> {
        let (pid, method, kind) = self.resolve(sim)?;
        let value = match kind {
            NumType::Long => Num::Long(value),
            NumType::Int => Num::Int(value as i32),
            _ => return Err(SimError::runtime("type has to be int or long")),
        };
        sim.protocols.get_mut(pid)?.call_setter(method, node, value);
        Ok(())
    }

    /// `set(Node, double)`.
    pub fn set_double<R: SimRng>(
        &mut self,
        sim: &mut Sim<R>,
        node: NodeId,
        value: f64,
    ) -> SimResult<()> {
        let (pid, method, kind) = self.resolve(sim)?;
        let value = match kind {
            NumType::Double => Num::Double(value),
            NumType::Float => Num::Float(value as f32),
            _ => return Err(SimError::runtime("type has to be double or float")),
        };
        sim.protocols.get_mut(pid)?.call_setter(method, node, value);
        Ok(())
    }
}

/// A pair of parameters read as integers when the setter takes one, as doubles otherwise.
#[derive(Clone, Copy)]
enum Pair {
    Int(i64, i64),
    Float(f64, f64),
}

/// Reads `first`, then `second` with the default computed from `first`.
fn read_pair<R: SimRng>(
    sim: &Sim<R>,
    setter: &mut Setter,
    first: &str,
    second: &str,
    default: impl Fn(Pair) -> Pair,
) -> SimResult<Pair> {
    let config = &sim.config;
    if setter.is_integer(sim)? {
        let a = config.get_long(first)?;
        let Pair::Int(d, _) = default(Pair::Int(a, a)) else {
            unreachable!()
        };
        Ok(Pair::Int(a, config.get_long_or(second, d)?))
    } else {
        let a = config.get_double(first)?;
        let Pair::Float(d, _) = default(Pair::Float(a, a)) else {
            unreachable!()
        };
        Ok(Pair::Float(a, config.get_double_or(second, d)?))
    }
}

fn negated(pair: Pair) -> Pair {
    match pair {
        Pair::Int(a, _) => Pair::Int(a.wrapping_neg(), 0),
        Pair::Float(a, _) => Pair::Float(-a, 0.0),
    }
}

/// Values growing linearly from `min` to `max` along the network.
pub struct LinearDistribution {
    setter: Setter,
    /// `(max, min)`.
    range: Pair,
    step: f64,
}

impl LinearDistribution {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut setter = Setter::new(prefix);
        let range = read_pair(
            sim,
            &mut setter,
            &format!("{prefix}.max"),
            &format!("{prefix}.min"),
            negated,
        )?;
        let intervals = f64::from(sim.network.size() as i32 - 1);
        let step = match range {
            Pair::Int(max, min) => max.wrapping_sub(min) as f64 / intervals,
            Pair::Float(max, min) => (max - min) / intervals,
        };
        Ok(LinearDistribution {
            setter,
            range,
            step,
        })
    }
}

impl<R: SimRng> Control<R> for LinearDistribution {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut i = 0;
        while i < sim.network.size() {
            let node = sim.network.get(i);
            let x = i as i32 as f64 * self.step;
            match self.range {
                Pair::Int(_, min) => {
                    self.setter
                        .set_long(sim, node, super::java_round(x).wrapping_add(min))?
                }
                Pair::Float(_, min) => self.setter.set_double(sim, node, x + min)?,
            }
            i += 1;
        }
        Ok(false)
    }
}

/// Uniform random values between `min` and `max`.
pub struct UniformDistribution {
    setter: Setter,
    /// `(max, min)`.
    range: Pair,
}

impl UniformDistribution {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut setter = Setter::new(prefix);
        let range = read_pair(
            sim,
            &mut setter,
            &format!("{prefix}.max"),
            &format!("{prefix}.min"),
            negated,
        )?;
        Ok(UniformDistribution { setter, range })
    }
}

impl<R: SimRng> Control<R> for UniformDistribution {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut i = 0;
        while i < sim.network.size() {
            let node = sim.network.get(i);
            match self.range {
                Pair::Int(max, min) => {
                    let value = sim
                        .rng
                        .next_long_bound(max.wrapping_sub(min))
                        .wrapping_add(min);
                    self.setter.set_long(sim, node, value)?
                }
                Pair::Float(max, min) => {
                    let value = sim.rng.next_double() * (max - min) + min;
                    self.setter.set_double(sim, node, value)?
                }
            }
            i += 1;
        }
        Ok(false)
    }
}

impl<R: SimRng> NodeInitializer<R> for UniformDistribution {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        match self.range {
            Pair::Int(max, min) => {
                let value = sim
                    .rng
                    .next_long_bound(max.wrapping_sub(min))
                    .wrapping_add(min);
                self.setter.set_long(sim, node, value)
            }
            // the original leaves out `min` here
            Pair::Float(max, min) => {
                let value = sim.rng.next_double() * (max - min);
                self.setter.set_double(sim, node, value)
            }
        }
    }
}

/// A total `value` shared by the first `peaks` nodes, `background` for the others.
pub struct PeakDistribution {
    setter: Setter,
    peaks: f64,
    /// `(value, background)`.
    values: Pair,
}

impl PeakDistribution {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut setter = Setter::new(prefix);
        let peaks = sim.config.get_double_or(&format!("{prefix}.peaks"), 1.0)?;
        let values = read_pair(
            sim,
            &mut setter,
            &format!("{prefix}.value"),
            &format!("{prefix}.background"),
            |pair| match pair {
                Pair::Int(..) => Pair::Int(0, 0),
                Pair::Float(..) => Pair::Float(0.0, 0.0),
            },
        )?;
        Ok(PeakDistribution {
            setter,
            peaks,
            values,
        })
    }
}

impl<R: SimRng> Control<R> for PeakDistribution {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.size();
        let pn = if self.peaks < 1.0 {
            (self.peaks * size as i32 as f64) as i32
        } else {
            self.peaks as i32
        };
        let peak_nodes = pn.max(0) as usize;
        if let Pair::Int(_, _) = self.values {
            if pn == 0 {
                return Err(SimError::java("java.lang.ArithmeticException", "/ by zero"));
            }
        }
        for i in 0..peak_nodes.max(size) {
            if i >= size {
                return Err(SimError::index_out_of_bounds(
                    i as i64,
                    sim.network.capacity(),
                ));
            }
            let node = sim.network.get(i);
            match self.values {
                Pair::Int(value, background) => {
                    let v = if i < peak_nodes {
                        value.wrapping_div(pn.into())
                    } else {
                        background
                    };
                    self.setter.set_long(sim, node, v)?
                }
                Pair::Float(value, background) => {
                    let v = if i < peak_nodes {
                        value / f64::from(pn)
                    } else {
                        background
                    };
                    self.setter.set_double(sim, node, v)?
                }
            }
        }
        Ok(false)
    }
}

/// Prints statistics of the values of a `SingleValue` protocol.
pub struct SingleValueObserver {
    name: String,
    accuracy: f64,
    pid: Pid,
}

impl SingleValueObserver {
    pub fn new<R: SimRng>(name: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(SingleValueObserver {
            name: name.to_string(),
            accuracy: sim
                .config
                .get_double_or(&format!("{name}.accuracy"), -1.0)?,
            pid: sim.config.get_pid(&format!("{name}.protocol"))? as Pid,
        })
    }
}

/// The statistics of the values of protocol `pid` over the network.
pub fn value_stats<R: SimRng>(sim: &Sim<R>, pid: Pid) -> SimResult<IncrementalStats> {
    let mut stats = IncrementalStats::new();
    if sim.network.size() > 0 {
        let values = sim.protocols.single_value(pid)?;
        for &node in sim.network.nodes() {
            stats.add(values.value(node));
        }
    }
    Ok(stats)
}

impl<R: SimRng> Control<R> for SingleValueObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let stats = value_stats(sim, self.pid)?;
        sim.println(format_args!(
            "{}: {}",
            self.name,
            stats_string(&stats.to_fields())
        ));
        Ok(stats.std() <= self.accuracy && sim.time() > 0)
    }
}

/// Prints statistics of the values a getter returns.
pub struct VectorObserver {
    prefix: String,
    getter: Getter,
}

impl VectorObserver {
    pub fn new(prefix: &str) -> Self {
        VectorObserver {
            prefix: prefix.to_string(),
            getter: Getter::new(prefix),
        }
    }
}

impl<R: SimRng> Control<R> for VectorObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut stats = IncrementalStats::new();
        for &node in sim.network.nodes() {
            stats.add(self.getter.get(sim, node)?.double_value());
        }
        sim.println(format_args!(
            "{}: {}",
            self.prefix,
            stats_string(&stats.to_fields())
        ));
        Ok(false)
    }
}

/// Prints the value a getter returns for every node.
pub struct ValueDumper {
    prefix: String,
    getter: Getter,
}

impl ValueDumper {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        if sim.config.contains(&format!("{prefix}.outf")) {
            return Err(SimError::Unsupported(
                "ValueDumper writing to files (outf)".into(),
            ));
        }
        Ok(ValueDumper {
            prefix: prefix.to_string(),
            getter: Getter::new(prefix),
        })
    }
}

impl<R: SimRng> Control<R> for ValueDumper {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.println(format_args!("{}: ", self.prefix));
        let mut i = 0;
        while i < sim.network.size() {
            let value = self.getter.get(sim, sim.network.get(i))?;
            sim.println(value);
            i += 1;
        }
        Ok(false)
    }
}
