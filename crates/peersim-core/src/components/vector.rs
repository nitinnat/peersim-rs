//! `peersim.vector`: values held by protocols, seen as a vector over the network.

use super::{stats_string, OutputFiles};
use crate::error::{catch, SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{CdProtocol, Control, NodeInitializer, Num, Pid, Protocol, SingleValue};
use crate::reflect::{self, GetFn, JavaType, SetFn};
use crate::results::stats_columns;
use crate::sim::{Sim, SimRng};
use peersim_kernel::IncrementalStats;
use std::io::Write;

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

    pub fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.value[to.slot()] = self.value[from.slot()];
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

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        SingleValueHolder::clone_into(self, from, to);
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(self)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        Some(self)
    }
}

struct Resolved<F> {
    pid: Pid,
    name: String,
    ty: JavaType,
    call: F,
}

/// What `Getter` and `Setter` share: a method of a protocol, named in the configuration
/// and looked up on first use.
struct MethodRef<F> {
    prefix: String,
    protocol: &'static str,
    methodn: &'static str,
    resolved: Option<Resolved<F>>,
}

impl<F> MethodRef<F> {
    fn new(prefix: &str, protocol: &'static str, methodn: &'static str) -> Self {
        MethodRef {
            prefix: prefix.to_string(),
            protocol,
            methodn,
            resolved: None,
        }
    }

    fn init<R: SimRng>(
        &mut self,
        sim: &Sim<R>,
        default: &str,
        find: impl FnOnce(&dyn Protocol<R>, &str) -> Result<(JavaType, F), String>,
    ) -> SimResult<&Resolved<F>> {
        let resolved = match self.resolved.take() {
            Some(resolved) => resolved,
            None => {
                let pid = sim
                    .config
                    .get_pid(&format!("{}.{}", self.prefix, self.protocol))?
                    as Pid;
                let parameter = format!("{}.{}", self.prefix, self.methodn);
                let name = sim.config.get_string_or(&parameter, default);
                let (ty, call) = find(sim.protocols.get(pid)?, &name).map_err(|e| {
                    SimError::illegal_parameter(
                        parameter,
                        format!("java.lang.NoSuchMethodException: {e}"),
                    )
                })?;
                Resolved {
                    pid,
                    name,
                    ty,
                    call,
                }
            }
        };
        Ok(self.resolved.insert(resolved))
    }
}

/// `peersim.vector.Getter`: reads a value of a protocol through the method the parameter
/// `methodn` names, `getValue` by default. The protocol is the one parameter `protocol` names.
pub struct Getter<R: SimRng>(MethodRef<GetFn<R>>);

impl<R: SimRng> Getter<R> {
    pub fn new(prefix: &str, protocol: &'static str, methodn: &'static str) -> Self {
        Getter(MethodRef::new(prefix, protocol, methodn))
    }

    fn init(&mut self, sim: &Sim<R>) -> SimResult<&Resolved<GetFn<R>>> {
        self.0.init(sim, "getValue", reflect::find_getter)
    }

    pub fn get_type(&mut self, sim: &Sim<R>) -> SimResult<JavaType> {
        Ok(self.init(sim)?.ty)
    }

    /// `get(Node)`; a boolean comes back as 1 or 0.
    pub fn get(&mut self, sim: &Sim<R>, node: NodeId) -> SimResult<Num> {
        self.call(sim, node)?.map_err(|e| self.wrapped(e))
    }

    /// Like [`Self::get`], but `None` for a node whose getter throws
    /// `UnsupportedOperationException`.
    pub fn get_if_supported(&mut self, sim: &Sim<R>, node: NodeId) -> SimResult<Option<Num>> {
        match self.call(sim, node)? {
            Err(e) if !sim.compat_1_0_5 && e.is_unsupported_operation() => Ok(None),
            result => result.map(Some).map_err(|e| self.wrapped(e)),
        }
    }

    /// The outer error is a failed lookup of the method, the inner one what it threw.
    fn call(&mut self, sim: &Sim<R>, node: NodeId) -> SimResult<SimResult<Num>> {
        let method = self.init(sim)?;
        Ok(
            catch(|| (method.call)(sim.protocols.get(method.pid)?, node, &sim.network))
                .and_then(|result| result),
        )
    }

    /// Whatever the reflective call throws comes back wrapped.
    fn wrapped(&self, e: SimError) -> SimError {
        match (e, &self.0.resolved) {
            (e @ (SimError::Unsupported(_) | SimError::Exit { .. }), _) | (e, None) => e,
            (_, Some(method)) => SimError::runtime(format!("While using getter {}", method.name)),
        }
    }

    /// `getLong(Node)`.
    pub fn get_long(&mut self, sim: &Sim<R>, node: NodeId) -> SimResult<i64> {
        if !self.get_type(sim)?.is_integer() {
            return Err(SimError::runtime("type has to be int or long"));
        }
        Ok(self.get(sim, node)?.long_value())
    }

    /// `getDouble(Node)`.
    pub fn get_double(&mut self, sim: &Sim<R>, node: NodeId) -> SimResult<f64> {
        if !self.get_type(sim)?.is_floating() {
            return Err(SimError::runtime("type has to be double or float"));
        }
        Ok(self.get(sim, node)?.double_value())
    }
}

/// `peersim.vector.Setter`: the counterpart of [`Getter`], `setValue` by default.
pub struct Setter<R: SimRng>(MethodRef<SetFn<R>>);

impl<R: SimRng> Setter<R> {
    pub fn new(prefix: &str, protocol: &'static str, methodn: &'static str) -> Self {
        Setter(MethodRef::new(prefix, protocol, methodn))
    }

    fn init(&mut self, sim: &Sim<R>) -> SimResult<&Resolved<SetFn<R>>> {
        self.0.init(sim, "setValue", reflect::find_setter)
    }

    pub fn get_type(&mut self, sim: &Sim<R>) -> SimResult<JavaType> {
        Ok(self.init(sim)?.ty)
    }

    pub fn is_integer(&mut self, sim: &Sim<R>) -> SimResult<bool> {
        Ok(self.get_type(sim)?.is_integer())
    }

    /// `set(Node, long)`, narrowed to `int` for an `int` setter.
    pub fn set_long(&mut self, sim: &mut Sim<R>, node: NodeId, value: i64) -> SimResult<()> {
        let method = self.init(sim)?;
        if !method.ty.is_integer() {
            return Err(SimError::runtime("type has to be int or long"));
        }
        (method.call)(sim.protocols.get_mut(method.pid)?, node, Num::Long(value));
        Ok(())
    }

    /// `set(Node, double)`, narrowed to `float` for a `float` setter.
    pub fn set_double(&mut self, sim: &mut Sim<R>, node: NodeId, value: f64) -> SimResult<()> {
        let method = self.init(sim)?;
        if !method.ty.is_floating() {
            return Err(SimError::runtime("type has to be double or float"));
        }
        (method.call)(sim.protocols.get_mut(method.pid)?, node, Num::Double(value));
        Ok(())
    }

    /// The setter the integer or floating type of the target picks, as the callers of
    /// `isInteger` do: `set(n, value.longValue())` or `set(n, value.doubleValue())`.
    pub fn set_number(&mut self, sim: &mut Sim<R>, node: NodeId, value: Num) -> SimResult<()> {
        if self.is_integer(sim)? {
            self.set_long(sim, node, value.long_value())
        } else {
            self.set_double(sim, node, value.double_value())
        }
    }

    /// `set(int, ...)` starts with `Network.get(i)`, which gives null past the end of the
    /// network and throws past the end of its array.
    fn node_at(&mut self, sim: &Sim<R>, i: i64) -> SimResult<NodeId> {
        let capacity = sim.network.capacity();
        if i < 0 || i >= capacity as i64 {
            return Err(SimError::index_out_of_bounds(i, capacity));
        }
        if i >= sim.network.size() as i64 {
            let name = &self.init(sim)?.name;
            return Err(SimError::runtime(format!("While using setter {name}")));
        }
        Ok(sim.network.get(i as usize))
    }
}

/// `VectControl`: the `protocol`, `setter` and `getter` parameters its subclasses share.
pub struct VectControl<R: SimRng> {
    pub setter: Setter<R>,
    pub getter: Getter<R>,
}

impl<R: SimRng> VectControl<R> {
    pub fn new(prefix: &str) -> Self {
        VectControl {
            setter: Setter::new(prefix, "protocol", "setter"),
            getter: Getter::new(prefix, "protocol", "getter"),
        }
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
    setter: &mut Setter<R>,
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
pub struct LinearDistribution<R: SimRng> {
    setter: Setter<R>,
    /// `(max, min)`.
    range: Pair,
    step: f64,
}

impl<R: SimRng> LinearDistribution<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut setter = VectControl::new(prefix).setter;
        let range = read_pair(
            sim,
            &mut setter,
            &format!("{prefix}.max"),
            &format!("{prefix}.min"),
            negated,
        )?;
        let intervals = f64::from(sim.network.java_size() - 1);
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

impl<R: SimRng> Control<R> for LinearDistribution<R> {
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

/// `ExtendedRandom.nextLong(long)`.
fn next_long<R: SimRng>(sim: &mut Sim<R>, n: i64) -> SimResult<i64> {
    if n <= 0 {
        return Err(SimError::illegal_argument("n must be positive"));
    }
    Ok(sim.rng.next_long_bound(n))
}

/// Uniform random values between `min` and `max`.
pub struct UniformDistribution<R: SimRng> {
    setter: Setter<R>,
    /// `(max, min)`.
    range: Pair,
}

impl<R: SimRng> UniformDistribution<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut setter = VectControl::new(prefix).setter;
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

impl<R: SimRng> Control<R> for UniformDistribution<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut i = 0;
        while i < sim.network.size() {
            let node = sim.network.get(i);
            match self.range {
                Pair::Int(max, min) => {
                    let value = next_long(sim, max.wrapping_sub(min))?.wrapping_add(min);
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

impl<R: SimRng> NodeInitializer<R> for UniformDistribution<R> {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        match self.range {
            Pair::Int(max, min) => {
                let value = next_long(sim, max.wrapping_sub(min))?.wrapping_add(min);
                self.setter.set_long(sim, node, value)
            }
            Pair::Float(max, min) => {
                let mut value = sim.rng.next_double() * (max - min);
                if !sim.compat_1_0_5 {
                    value += min;
                }
                self.setter.set_double(sim, node, value)
            }
        }
    }
}

/// A total `value` shared by the first `peaks` nodes, `background` for the others.
pub struct PeakDistribution<R: SimRng> {
    setter: Setter<R>,
    peaks: f64,
    /// `(value, background)`.
    values: Pair,
}

impl<R: SimRng> PeakDistribution<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut setter = VectControl::new(prefix).setter;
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

impl<R: SimRng> Control<R> for PeakDistribution<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.java_size();
        let pn = if self.peaks < 1.0 {
            (self.peaks * f64::from(size)) as i32
        } else {
            self.peaks as i32
        };
        let (peak, background) = match self.values {
            Pair::Int(_, _) if pn == 0 => {
                return Err(SimError::java("java.lang.ArithmeticException", "/ by zero"))
            }
            Pair::Int(value, background) => (
                Num::Long(value.wrapping_div(pn.into())),
                Num::Long(background),
            ),
            Pair::Float(value, background) => {
                (Num::Double(value / f64::from(pn)), Num::Double(background))
            }
        };
        let pn = i64::from(pn);
        for (range, value) in [(0..pn, peak), (pn..size.into(), background)] {
            for i in range {
                let node = self.setter.node_at(sim, i)?;
                self.setter.set_number(sim, node, value)?;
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
    let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
    if sim.network.size() > 0 {
        let values = sim.protocols.single_value(pid)?;
        for &node in sim.network.nodes() {
            match catch(|| values.value(node)) {
                Ok(value) => stats.add(value),
                Err(e) if !sim.compat_1_0_5 && e.is_unsupported_operation() => {}
                Err(e) => return Err(e),
            }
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
        sim.report(&self.name, stats_columns(&stats));
        Ok(stats.std() <= self.accuracy && sim.time() > 0)
    }
}

/// Prints statistics of the values a getter returns.
pub struct VectorObserver<R: SimRng> {
    prefix: String,
    getter: Getter<R>,
}

impl<R: SimRng> VectorObserver<R> {
    pub fn new(prefix: &str) -> Self {
        VectorObserver {
            prefix: prefix.to_string(),
            getter: VectControl::new(prefix).getter,
        }
    }
}

impl<R: SimRng> Control<R> for VectorObserver<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
        for &node in sim.network.nodes() {
            if let Some(value) = self.getter.get_if_supported(sim, node)? {
                stats.add(value.double_value());
            }
        }
        sim.println(format_args!(
            "{}: {}",
            self.prefix,
            stats_string(&stats.to_fields())
        ));
        sim.report(&self.prefix, stats_columns(&stats));
        Ok(false)
    }
}

/// Prints the value a getter returns for every node.
///
/// The results get a row per node. With the parameter `list`, which PeerSim does not have, they get
/// one row with the values of all nodes in the column `values`.
pub struct ValueDumper<R: SimRng> {
    prefix: String,
    getter: Getter<R>,
    files: Option<OutputFiles>,
    list: bool,
}

impl<R: SimRng> ValueDumper<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(ValueDumper {
            files: OutputFiles::new(&sim.config, prefix),
            list: !sim.compat_1_0_5 && sim.config.contains(&format!("{prefix}.list")),
            prefix: prefix.to_string(),
            getter: VectControl::new(prefix).getter,
        })
    }
}

impl<R: SimRng> Control<R> for ValueDumper<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut file = if let Some(files) = &mut self.files {
            let path = files.next("vec");
            sim.println(format_args!("{}: writing {path}", self.prefix));
            Some(OutputFiles::create(sim, &path).map_err(|e| {
                SimError::runtime(format!("{}: Unable to write to file: {e}", self.prefix))
            })?)
        } else {
            sim.println(format_args!("{}: ", self.prefix));
            None
        };
        let mut values = Vec::new();
        let mut i = 0;
        while i < sim.network.size() {
            let value = self.getter.get(sim, sim.network.get(i))?;
            if let Some(out) = &mut file {
                writeln!(out, "{value}").map_err(|e| SimError::runtime(e.to_string()))?;
            } else {
                sim.println(value);
            }
            if self.list {
                values.push(value);
            } else if sim.is_reporting() {
                sim.report(&self.prefix, [("node", i.into()), ("value", value.into())]);
            }
            i += 1;
        }
        if self.list {
            sim.report(&self.prefix, [("values", values.into())]);
        }
        if let Some(mut out) = file {
            out.flush().map_err(|e| SimError::runtime(e.to_string()))?;
        }
        Ok(false)
    }
}
