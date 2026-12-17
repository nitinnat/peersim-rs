//! The state of a run: what the Java original keeps in the statics of `Configuration`,
//! `CommonState`, `CDState`, `Network`, `FastConfig` and `EDSimulator`.

use crate::error::{SimError, SimResult};
use crate::network::{FailState, Network, NodeId};
use crate::protocol::{
    Control, Event, Linkable, NextCycleEvent, NodeInitializer, Pid, Protocol, SingleValue,
};
use crate::registry::{ClassEntry, Ctor, Registry};
use javarand::{JavaRandom, Observer, RandomSource};
use psconfig::{ClassRegistry, Config, ConfigError, FastConfig};
use pskernel::{Clock, Heap, HeapError, Scheduler, SchedulerError, SchedulerParams};
use pstrace::{StdoutLines, Tracer};
use std::any::{Any, TypeId};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::io::Write;
use std::rc::Rc;

/// The global generator together with the tracer that sees its draws. A simulation is
/// generic over this one type, so with [`pstrace::NullTracer`] no tracing code is left.
pub trait SimRng: RandomSource + Sized + 'static {
    type Tracer: Tracer;
    fn tracer(&mut self) -> &mut Self::Tracer;
}

/// Forwards the draws of a [`JavaRandom`] to a tracer as `R` and `S` records.
pub struct TraceObserver<T>(pub T);

impl<T: Tracer> Observer for TraceObserver<T> {
    #[inline(always)]
    fn next(&mut self, bits: u32, value: i32) {
        self.0.draw(bits, value);
    }

    fn set_seed(&mut self, seed: i64) {
        self.0.seed(seed);
    }
}

impl<T: Tracer + 'static> SimRng for JavaRandom<TraceObserver<T>> {
    type Tracer = T;

    #[inline(always)]
    fn tracer(&mut self) -> &mut T {
        &mut self.observer_mut().0
    }
}

/// Lets `pskernel` draw from the simulation's generator.
pub struct KernelRng<'a, R>(pub &'a mut R);

impl<R: RandomSource> pskernel::RandomSource for KernelRng<'_, R> {
    #[inline]
    fn next_int(&mut self, bound: i32) -> i32 {
        self.0.next_int_bound(bound)
    }

    #[inline]
    fn next_double(&mut self) -> f64 {
        self.0.next_double()
    }
}

pub const PHASE_UNKNOWN: i32 = 0;
pub const POST_SIMULATION: i32 = 1;

/// `CommonState` and `CDState`.
#[derive(Debug)]
pub struct State {
    pub clock: Clock,
    pub phase: i32,
    /// `CommonState.getPid`.
    pub pid: Pid,
    /// `CommonState.getNode`.
    pub node: NodeId,
    cycle: i32,
    cycle_t: i32,
}

impl State {
    /// `CDState.isCD`.
    pub fn is_cd(&self) -> bool {
        self.cycle >= 0
    }

    /// `CDState.getCycle`; negative under the event-driven engine, where Java throws.
    pub fn cycle(&self) -> i32 {
        self.cycle
    }

    pub fn set_cycle(&mut self, cycle: i32) {
        self.cycle = cycle;
        self.cycle_t = 0;
        self.clock.set_time(cycle.into());
    }

    /// `CDState.getCycleT`.
    pub fn cycle_t(&self) -> i32 {
        self.cycle_t
    }

    pub fn set_cycle_t(&mut self, t: i32) {
        self.cycle_t = t;
    }
}

/// The protocol columns by pid.
pub struct Protocols<R: SimRng> {
    columns: Vec<Option<Box<dyn Protocol<R>>>>,
    names: Vec<String>,
}

impl<R: SimRng> Protocols<R> {
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.columns.len()
    }

    /// The configuration name, like `protocol.avg`.
    pub fn name(&self, pid: Pid) -> &str {
        &self.names[pid]
    }

    fn missing(&self, pid: Pid) -> SimError {
        if pid >= self.columns.len() {
            return SimError::index_out_of_bounds(pid as i64, self.columns.len());
        }
        SimError::java(
            "java.lang.IllegalStateException",
            format!(
                "{} is running and can only be reached through self",
                self.names[pid]
            ),
        )
    }

    /// Fails for the column whose code is running, which is checked out.
    #[inline]
    pub fn get(&self, pid: Pid) -> SimResult<&dyn Protocol<R>> {
        match self.columns.get(pid) {
            Some(Some(column)) => Ok(column.as_ref()),
            _ => Err(self.missing(pid)),
        }
    }

    #[inline]
    pub fn get_mut(&mut self, pid: Pid) -> SimResult<&mut dyn Protocol<R>> {
        if !matches!(self.columns.get(pid), Some(Some(_))) {
            return Err(self.missing(pid));
        }
        match &mut self.columns[pid] {
            Some(column) => Ok(column.as_mut()),
            None => unreachable!(),
        }
    }

    #[inline]
    pub fn linkable(&self, pid: Pid) -> SimResult<&dyn Linkable> {
        let column = self.get(pid)?;
        column
            .linkable()
            .ok_or_else(|| SimError::class_cast(column.java_class(), "peersim.core.Linkable"))
    }

    #[inline]
    pub fn linkable_mut(&mut self, pid: Pid) -> SimResult<&mut dyn Linkable> {
        let column = self.get_mut(pid)?;
        let class = column.java_class();
        column
            .linkable_mut()
            .ok_or_else(|| SimError::class_cast(class, "peersim.core.Linkable"))
    }

    #[inline]
    pub fn single_value(&self, pid: Pid) -> SimResult<&dyn SingleValue> {
        let column = self.get(pid)?;
        column
            .single_value()
            .ok_or_else(|| SimError::class_cast(column.java_class(), "peersim.vector.SingleValue"))
    }

    #[inline]
    pub fn single_value_mut(&mut self, pid: Pid) -> SimResult<&mut dyn SingleValue> {
        let column = self.get_mut(pid)?;
        let class = column.java_class();
        column
            .single_value_mut()
            .ok_or_else(|| SimError::class_cast(class, "peersim.vector.SingleValue"))
    }

    /// The column as its concrete type, the Java cast `(T) node.getProtocol(pid)`.
    pub fn column<T: Protocol<R>>(&self, pid: Pid) -> SimResult<&T> {
        let column = self.get(pid)?;
        (column as &dyn Any)
            .downcast_ref()
            .ok_or_else(|| SimError::class_cast(column.java_class(), std::any::type_name::<T>()))
    }

    pub fn column_mut<T: Protocol<R>>(&mut self, pid: Pid) -> SimResult<&mut T> {
        let column = self.get_mut(pid)?;
        let class = column.java_class();
        (column as &mut dyn Any)
            .downcast_mut()
            .ok_or_else(|| SimError::class_cast(class, std::any::type_name::<T>()))
    }

    #[inline]
    fn take(&mut self, pid: Pid) -> SimResult<Box<dyn Protocol<R>>> {
        match self.columns.get_mut(pid).and_then(Option::take) {
            Some(column) => Ok(column),
            None => Err(self.missing(pid)),
        }
    }
}

pub(crate) enum Payload<R: SimRng> {
    /// `ControlEvent` of the control with this order.
    Control(usize),
    NextCycle(Box<dyn NextCycleEvent<R>>),
    Message(Box<dyn Event>),
}

impl<R: SimRng> Payload<R> {
    fn java_class(&self) -> &'static str {
        match self {
            Payload::Control(_) => "peersim.edsim.ControlEvent",
            Payload::NextCycle(event) => event.java_class(),
            Payload::Message(event) => event.java_class(),
        }
    }
}

pub(crate) struct Queued<R: SimRng> {
    pub node: Option<NodeId>,
    pub pid: u8,
    pub payload: Payload<R>,
}

pub(crate) struct EventQueue<R: SimRng> {
    heap: Heap<Queued<R>>,
    endtime: i64,
    /// `TracingHeap.nextCheckpoint`.
    next_checkpoint: i64,
}

struct Out {
    sink: Box<dyn Write>,
    lines: StdoutLines,
    scratch: String,
}

pub struct Sim<R: SimRng> {
    pub config: Config,
    /// `CommonState.r`.
    pub rng: R,
    pub network: Network,
    pub protocols: Protocols<R>,
    pub state: State,
    /// `CDScheduler.sch`: the schedule of each `CdProtocol`, set once per run.
    pub(crate) cd_schedules: Option<Vec<Option<Scheduler>>>,
    registry: Rc<Registry<R>>,
    classes: ClassRegistry,
    fast: OnceCell<Result<FastConfig, ConfigError>>,
    queue: Option<EventQueue<R>>,
    statics: HashMap<TypeId, Box<dyn Any>>,
    out: Out,
    trace_step: i64,
}

fn heap_error(e: HeapError) -> SimError {
    SimError::illegal_argument(e.to_string())
}

impl<R: SimRng> Sim<R> {
    /// `trace_step` is the checkpoint interval of event-driven runs; it is not used
    /// when `rng` does not trace.
    pub fn new(
        config: Config,
        registry: Registry<R>,
        rng: R,
        stdout: Box<dyn Write>,
        trace_step: i64,
    ) -> Self {
        Sim {
            config,
            rng,
            network: Network::default(),
            protocols: Protocols {
                columns: Vec::new(),
                names: Vec::new(),
            },
            state: State {
                clock: Clock::new(),
                phase: PHASE_UNKNOWN,
                pid: 0,
                node: NodeId::PROTOTYPE,
                cycle: -1,
                cycle_t: -1,
            },
            cd_schedules: None,
            classes: registry.class_registry(),
            registry: Rc::new(registry),
            fast: OnceCell::new(),
            queue: None,
            statics: HashMap::new(),
            out: Out {
                sink: stdout,
                lines: StdoutLines::new(),
                scratch: String::new(),
            },
            trace_step,
        }
    }

    /// `CommonState.getTime`.
    #[inline]
    pub fn time(&self) -> i64 {
        self.state.clock.time()
    }

    // ---- stdout ----

    /// `System.out.print`.
    pub fn print(&mut self, text: impl fmt::Display) {
        let out = &mut self.out;
        out.scratch.clear();
        let _ = write!(out.scratch, "{text}");
        out.lines.feed(self.rng.tracer(), out.scratch.as_bytes());
        let _ = out.sink.write_all(out.scratch.as_bytes());
    }

    /// `System.out.println`.
    pub fn println(&mut self, text: impl fmt::Display) {
        let out = &mut self.out;
        out.scratch.clear();
        let _ = writeln!(out.scratch, "{text}");
        out.lines.feed(self.rng.tracer(), out.scratch.as_bytes());
        let _ = out.sink.write_all(out.scratch.as_bytes());
    }

    /// Flushes stdout and ends the trace. Call once, whether the run failed or not.
    pub fn finish(&mut self) -> std::io::Result<()> {
        self.out.lines.finish(self.rng.tracer());
        let flushed = self.out.sink.flush();
        self.rng.tracer().close().and(flushed)
    }

    // ---- configuration ----

    fn fast(&self) -> SimResult<&FastConfig> {
        self.fast
            .get_or_init(|| FastConfig::new(&self.config))
            .as_ref()
            .map_err(|_| SimError::Java {
                class: "java.lang.ExceptionInInitializerError",
                message: None,
            })
    }

    /// `FastConfig.getLinkable(pid)`.
    #[inline]
    pub fn linkable_pid(&self, pid: Pid) -> SimResult<Pid> {
        Ok(self.fast()?.get_linkable(pid as i32)? as Pid)
    }

    /// `FastConfig.getLinkable(pid, index)`.
    pub fn linkable_pid_at(&self, pid: Pid, index: usize) -> SimResult<Pid> {
        Ok(self.fast()?.get_linkable_at(pid as i32, index)? as Pid)
    }

    /// `FastConfig.numLinkables(pid)`.
    pub fn num_linkables(&self, pid: Pid) -> SimResult<usize> {
        Ok(self.fast()?.num_linkables(pid as i32))
    }

    /// `FastConfig.getTransport(pid)`.
    #[inline]
    pub fn transport_pid(&self, pid: Pid) -> SimResult<Pid> {
        Ok(self.fast()?.get_transport(pid as i32)? as Pid)
    }

    /// `new Scheduler(prefix, useDefault)`.
    pub fn scheduler(&self, prefix: &str, use_default: bool) -> SimResult<Scheduler> {
        let config = &self.config;
        let key = |parameter: &str| format!("{prefix}.{parameter}");
        let illegal = |e: SchedulerError| SimError::illegal_parameter(prefix, e.to_string());
        let mut params = SchedulerParams::default();
        if config.contains(&key("at")) {
            if ["from", "until", "step"]
                .iter()
                .any(|p| config.contains(&key(p)))
            {
                return Err(illegal(SchedulerError::AtWithRange));
            }
            params.at = Some(config.get_long(&key("at"))?);
        } else {
            let step = if use_default {
                config.get_long_or(&key("step"), 1)?
            } else {
                config.get_long(&key("step"))?
            };
            if step < 1 {
                return Err(illegal(SchedulerError::StepTooSmall));
            }
            params.step = Some(step);
            params.from = Some(config.get_long_or(&key("from"), 0)?);
            params.until = Some(config.get_long_or(&key("until"), i64::MAX)?);
        }
        params.fin = config.contains(&key("FINAL"));
        Scheduler::new(params, use_default).map_err(illegal)
    }

    /// The fully-qualified class a component's configuration entry names.
    pub fn class_name(&self, name: &str) -> SimResult<String> {
        Ok(self.config.get_class_name(name, &self.classes)?)
    }

    fn instantiate<T: ?Sized>(
        &mut self,
        name: &str,
        java_type: &str,
        pick: fn(&ClassEntry<R>) -> Option<Ctor<R, T>>,
    ) -> SimResult<Box<T>> {
        let class = self.class_name(name)?;
        let registry = Rc::clone(&self.registry);
        let entry = registry
            .get(&class)
            .ok_or_else(|| SimError::Unsupported(format!("class {class}, named by {name}")))?;
        let ctor = pick(entry).ok_or_else(|| SimError::class_cast(&class, java_type))?;
        ctor(name, self)
    }

    /// `(Control) Configuration.getInstance(name)`.
    pub fn new_control(&mut self, name: &str) -> SimResult<Box<dyn Control<R>>> {
        self.instantiate(name, "peersim.core.Control", |e| e.control)
    }

    /// `(NodeInitializer) Configuration.getInstance(name)`.
    pub fn new_node_initializer(&mut self, name: &str) -> SimResult<Box<dyn NodeInitializer<R>>> {
        self.instantiate(name, "peersim.dynamics.NodeInitializer", |e| {
            e.node_initializer
        })
    }

    /// `(NextCycleEvent) Configuration.getInstance(name)`.
    pub fn new_next_cycle(&mut self, name: &str) -> SimResult<Box<dyn NextCycleEvent<R>>> {
        self.instantiate(name, "peersim.edsim.NextCycleEvent", |e| e.next_cycle)
    }

    fn new_protocol(&mut self, name: &str) -> SimResult<Box<dyn Protocol<R>>> {
        self.instantiate(name, "peersim.core.Protocol", |e| e.protocol)
    }

    /// State that a Java component keeps in static fields: one value per type for the whole
    /// run, experiments included.
    pub fn statics<T: Default + 'static>(&mut self) -> &mut T {
        self.statics
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()))
            .downcast_mut()
            .expect("keyed by type")
    }

    // ---- nodes ----

    /// `Network.reset`.
    pub fn reset_network(&mut self) -> SimResult<()> {
        let size = self.config.get_int("network.size")?;
        let capacity = self.config.get_int_or("network.initialCapacity", size)?;
        if capacity < size {
            return Err(SimError::illegal_argument(
                "network.initialCapacity is less than network.size",
            ));
        }
        if size < 0 {
            return Err(SimError::java(
                "java.lang.NegativeArraySizeException",
                size.to_string(),
            ));
        }
        self.network.clear(capacity as usize);
        self.protocols.columns.clear();
        self.protocols.names.clear();
        if !self.config.contains("network.node") {
            eprintln!("Network: no node defined, using GeneralNode");
        } else {
            let class = self.class_name("network.node")?;
            if class != "peersim.core.GeneralNode" {
                return Err(SimError::Unsupported(format!("node class {class}")));
            }
        }
        let names = self.config.get_names("protocol")?;
        self.state.node = self.network.new_slot();
        for (pid, name) in names.into_iter().enumerate() {
            self.state.pid = pid;
            let column = self.new_protocol(&name)?;
            self.protocols.columns.push(Some(column));
            self.protocols.names.push(name);
        }
        for _ in 0..size {
            let node = self.clone_node(NodeId::PROTOTYPE)?;
            self.network.add(node);
        }
        Ok(())
    }

    /// `(Node) from.clone()`. The new node is not in the network until it is added.
    pub fn clone_node(&mut self, from: NodeId) -> SimResult<NodeId> {
        let node = self.network.new_slot();
        self.state.node = node;
        for pid in 0..self.protocols.len() {
            self.state.pid = pid;
            self.protocols.get_mut(pid)?.clone_node(from);
        }
        Ok(node)
    }

    /// `node.setFailState(Fallible.DEAD)`.
    pub fn kill(&mut self, node: NodeId) {
        self.network.mark_dead(node);
        for column in self.protocols.columns.iter_mut().flatten() {
            column.on_kill(node);
        }
    }

    /// `Network.remove()`.
    pub fn remove_last_node(&mut self) -> SimResult<NodeId> {
        let node = self
            .network
            .pop()
            .ok_or_else(|| SimError::index_out_of_bounds(-1, self.network.capacity()))?;
        self.kill(node);
        Ok(node)
    }

    /// `Network.remove(i)`: swaps node `i` with the last one, then removes it.
    pub fn remove_node(&mut self, i: usize) -> SimResult<NodeId> {
        let len = self.network.size();
        if i >= len {
            return Err(SimError::java(
                "java.lang.IndexOutOfBoundsException",
                i.to_string(),
            ));
        }
        self.network.swap(i, len - 1);
        self.remove_last_node()
    }

    // ---- protocols ----

    /// Runs `f` on the column of `pid` with the rest of the simulation at hand. The column
    /// is checked out of `self.protocols` for the duration.
    #[inline]
    pub fn with_protocol<T>(
        &mut self,
        pid: Pid,
        f: impl FnOnce(&mut dyn Protocol<R>, &mut Self) -> SimResult<T>,
    ) -> SimResult<T> {
        let mut column = self.protocols.take(pid)?;
        let result = f(column.as_mut(), self);
        self.protocols.columns[pid] = Some(column);
        result
    }

    /// `((Transport) src.getProtocol(transport)).send(src, dest, msg, pid)`.
    pub fn send(
        &mut self,
        transport: Pid,
        src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
    ) -> SimResult<()> {
        self.with_protocol(transport, |column, sim| {
            let class = column.java_class();
            match column.transport() {
                Some(t) => t.send(src, dest, msg, pid, sim),
                None => Err(SimError::class_cast(class, "peersim.transport.Transport")),
            }
        })
    }

    /// `((Transport) src.getProtocol(transport)).getLatency(src, dest)`.
    pub fn latency(&mut self, transport: Pid, src: NodeId, dest: NodeId) -> SimResult<i64> {
        self.with_protocol(transport, |column, sim| {
            let class = column.java_class();
            match column.transport() {
                Some(t) => t.latency(src, dest, sim),
                None => Err(SimError::class_cast(class, "peersim.transport.Transport")),
            }
        })
    }

    // ---- event queue ----

    pub(crate) fn open_queue(&mut self, heap: Heap<Queued<R>>, endtime: i64) {
        self.queue = Some(EventQueue {
            heap,
            endtime,
            next_checkpoint: 0,
        });
    }

    pub(crate) fn queue_len(&self) -> usize {
        self.queue.as_ref().map_or(0, |q| q.heap.size())
    }

    /// `EDSimulator.add`: delivers `event` to protocol `pid` of `node` after `delay`.
    /// Events falling at or past the end time are dropped.
    pub fn add_event(
        &mut self,
        delay: i64,
        event: Box<dyn Event>,
        node: NodeId,
        pid: Pid,
    ) -> SimResult<()> {
        self.schedule(delay, Payload::Message(event), node, pid)
    }

    pub(crate) fn schedule(
        &mut self,
        delay: i64,
        payload: Payload<R>,
        node: NodeId,
        pid: Pid,
    ) -> SimResult<()> {
        if delay < 0 {
            return Err(SimError::illegal_argument(format!(
                "Protocol {} is trying to add event {} with a negative delay: {delay}",
                self.protocols.names.get(pid).map_or("?", String::as_str),
                payload.java_class()
            )));
        }
        if pid > i8::MAX as usize {
            return Err(SimError::illegal_argument(
                "This version does not support more than 127 protocols",
            ));
        }
        let queue = self.queue.as_mut().ok_or(SimError::Java {
            class: "java.lang.NullPointerException",
            message: None,
        })?;
        let now = self.state.clock.time();
        if queue.endtime.wrapping_sub(now) > delay {
            let time = now.wrapping_add(delay);
            let tracer = self.rng.tracer();
            if tracer.enabled() {
                let id = self.network.id(node);
                tracer.event_added(time, Some(id), pid as i32, payload.java_class());
            }
            let queued = Queued {
                node: Some(node),
                pid: pid as u8,
                payload,
            };
            queue
                .heap
                .add(time, queued, &mut KernelRng(&mut self.rng))
                .map_err(heap_error)?;
        }
        Ok(())
    }

    /// `EDSimulator.addControlEvent`.
    pub(crate) fn schedule_control(&mut self, time: i64, order: usize) -> SimResult<()> {
        let Some(queue) = self.queue.as_mut() else {
            return Ok(());
        };
        if time >= queue.endtime {
            return Ok(());
        }
        let payload = Payload::Control(order);
        self.rng
            .tracer()
            .event_added(time, None, 0, payload.java_class());
        let queued = Queued {
            node: None,
            pid: 0,
            payload,
        };
        queue
            .heap
            .add_with_priority(time, queued, order as i64)
            .map_err(heap_error)
    }

    /// `heap.removeFirst()`, with the checkpoint the tracing queue takes.
    pub(crate) fn next_event(&mut self) -> Option<(i64, Queued<R>)> {
        let Some(removed) = self.queue.as_mut()?.heap.remove_first() else {
            self.rng.tracer().queue_empty();
            return None;
        };
        if self.rng.tracer().enabled() {
            let (time, event) = &removed;
            if self
                .queue
                .as_ref()
                .is_some_and(|q| *time >= q.next_checkpoint)
            {
                self.checkpoint();
                let step = self.trace_step.max(1);
                if let Some(queue) = self.queue.as_mut() {
                    queue.next_checkpoint = (time / step + 1) * step;
                }
            }
            let id = event.node.map(|n| self.network.id(n));
            self.rng.tracer().event_removed(
                *time,
                id,
                event.pid.into(),
                event.payload.java_class(),
            );
        }
        Some(removed)
    }

    // ---- tracing ----

    /// Dumps the state of every node to the trace, as the oracle's `StateDump` does.
    pub fn checkpoint(&mut self) {
        let Sim {
            rng,
            network,
            protocols,
            state,
            ..
        } = self;
        let tracer = rng.tracer();
        if !tracer.enabled() {
            return;
        }
        let network: &Network = network;
        tracer.checkpoint_start(state.clock.time(), network.size());
        for (i, &node) in network.nodes().iter().enumerate() {
            let fail_state = network.fail_state(node);
            tracer.node(i, network.id(node), fail_state);
            if fail_state == FailState::Dead {
                continue;
            }
            for (pid, column) in protocols.columns.iter().enumerate() {
                let Some(column) = column else { continue };
                let mut links = column.linkable().map(|linkable| {
                    (0..linkable.degree(node, network))
                        .map(move |k| Some(network.id(linkable.neighbor(node, k, network))))
                });
                tracer.protocol(
                    pid as i32,
                    links
                        .as_mut()
                        .map(|links| links as &mut dyn Iterator<Item = Option<i64>>),
                    column.single_value().map(|v| v.value(node)),
                );
            }
        }
        tracer.checkpoint_end();
    }
}
