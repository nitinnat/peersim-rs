//! The state of a run: what the Java original keeps in the statics of `Configuration`,
//! `CommonState`, `CDState`, `Network`, `FastConfig` and `EDSimulator`.

use crate::components::failures::DelayedFailureDetector;
use crate::components::OutputFiles;
use crate::engine::{ControlOrder, Schedule};
use crate::error::{catch, SimError, SimResult};
use crate::network::{FailState, Network, NodeId};
use crate::protocol::{
    Control, Event, Linkable, NextCycleEvent, NodeInitializer, Pid, Protocol, SingleValue,
};
use crate::registry::{ClassEntry, Ctor, Registry};
use crate::results::Row;
use crate::stream::{NodeStreams, Stream};
use crate::traffic::{Loss, Traffic};
use crate::timer::{Pending, Timer};
use peersim_javarand::{JavaRandom, Observer, RandomSource};
use peersim_config::{Config, ConfigError, FastConfig, LoadError, Properties};
use peersim_kernel::prefetch::prefetch_ref;
use peersim_kernel::{Clock, Heap, HeapError, Scheduler, SchedulerError, SchedulerParams};
use peersim_trace::{NullTracer, StdoutLines, Tracer};
use std::any::{Any, TypeId};
use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::fmt::{self, Write as _};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;

/// The global generator together with the tracer that sees its draws. A simulation is
/// generic over this one type, so with [`peersim_trace::NullTracer`] no tracing code is left.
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

/// The generator of [`Sim::untraced`].
pub type UntracedRng = JavaRandom<TraceObserver<NullTracer>>;

/// Lets `peersim-kernel` draw from the simulation's generator.
pub struct KernelRng<'a, R>(pub &'a mut R);

impl<R: RandomSource> peersim_kernel::RandomSource for KernelRng<'_, R> {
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

    /// `CDState.getCycle`.
    pub fn cycle(&self) -> SimResult<i32> {
        if self.cycle >= 0 {
            Ok(self.cycle)
        } else {
            Err(SimError::no_cycle_state())
        }
    }

    pub fn set_cycle(&mut self, cycle: i32) {
        self.cycle = cycle;
        self.cycle_t = 0;
        self.clock.set_time(cycle.into());
    }

    /// `CDState.getCycleT`.
    pub fn cycle_t(&self) -> SimResult<i32> {
        if self.cycle_t >= 0 {
            Ok(self.cycle_t)
        } else {
            Err(SimError::no_cycle_state())
        }
    }

    pub fn set_cycle_t(&mut self, t: i32) {
        self.cycle_t = t;
    }
}

/// The protocol columns by pid.
pub struct Protocols<R: SimRng> {
    columns: Vec<Option<Box<dyn Protocol<R>>>>,
    /// What became of nodes while a column was checked out, with the `generation` of that column.
    pending: Vec<(u32, Pid, NodeId, Change)>,
    /// Counts the resets of the network, each of which replaces all columns.
    pub(crate) generation: u32,
    names: Vec<String>,
    /// `Network.prototype` is null while the prototype node is being constructed, which is
    /// when the controls of a `DaemonProtocol` are constructed.
    no_prototype: bool,
    /// By pid: what the class of the column is, also while the column is checked out.
    classes: Vec<ClassInfo<R>>,
    /// By pid, for transports that count.
    pub(crate) traffic: Vec<Option<Traffic>>,
}

/// What a column has yet to be told about a node.
#[derive(Clone, Copy)]
enum Change {
    Down,
    Up,
    Dead,
    /// Only `on_kill` is left.
    Killed,
}

struct ClassInfo<R: SimRng> {
    class: &'static str,
    linkable: bool,
    single_value: bool,
    transport: bool,
    cd: bool,
    detached_cycle: Option<fn(NodeId, Pid, &mut Sim<R>) -> SimResult<()>>,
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

    #[cold]
    #[inline(never)]
    fn missing(&self, pid: Pid) -> SimError {
        if self.no_prototype {
            return SimError::null_pointer(
                "Cannot invoke \"peersim.core.Node.getProtocol(int)\" because \"peersim.core.Network.prototype\" is null",
            );
        }
        if pid >= self.columns.len() {
            return SimError::index_out_of_bounds(pid as i64, self.columns.len());
        }
        SimError::java(
            "java.lang.IllegalStateException",
            format!(
                "{} is running and can only be reached through self (to create a node, use Sim::clone_node_with)",
                self.names[pid]
            ),
        )
    }

    /// The error of reaching for the column `pid` as a `to` when it cannot be had: the
    /// failing Java cast if the column is running and its class is no `to`.
    #[cold]
    #[inline(never)]
    fn cast_error(&self, pid: Pid, to: &str, is: fn(&ClassInfo<R>) -> bool) -> SimError {
        match (self.columns.get(pid), self.classes.get(pid)) {
            (Some(None), Some(info)) if !self.no_prototype && !is(info) => {
                SimError::class_cast(info.class, to)
            }
            _ => self.missing(pid),
        }
    }

    fn push(&mut self, name: String, mut column: Box<dyn Protocol<R>>) {
        self.classes.push(ClassInfo {
            class: column.java_class(),
            linkable: column.linkable().is_some(),
            single_value: column.single_value().is_some(),
            transport: column.transport().is_some(),
            cd: column.cd().is_some(),
            detached_cycle: column.detached_cycle(),
        });
        self.traffic.push(column.counts_traffic().then(Traffic::default));
        self.columns.push(Some(column));
        self.names.push(name);
    }

    fn clear(&mut self) {
        self.columns.clear();
        self.names.clear();
        self.classes.clear();
        self.traffic.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Whether the cycle of `pid` runs with its column checked out.
    pub(crate) fn cycle_takes_column(&self, pid: Pid) -> bool {
        self.classes.get(pid).is_some_and(|info| info.cd && info.detached_cycle.is_none())
    }

    /// Whether the cycle of `pid` does nothing.
    pub(crate) fn has_no_cycle(&self, pid: Pid) -> bool {
        self.classes.get(pid).is_some_and(|info| !info.cd)
    }

    /// The slot is taken if a reset has replaced the column, and gone if that reset failed.
    #[inline]
    fn put_back(&mut self, pid: Pid, column: Option<Box<dyn Protocol<R>>>) {
        if let Some(slot @ None) = self.columns.get_mut(pid) {
            *slot = column;
        }
    }

    fn is_checked_out(&self, pid: Pid) -> bool {
        matches!(self.columns.get(pid), Some(None))
    }

    /// Fails for the column whose code is running, which is checked out.
    #[inline]
    pub fn get(&self, pid: Pid) -> SimResult<&dyn Protocol<R>> {
        match self.columns.get(pid) {
            Some(Some(column)) if !self.no_prototype => Ok(column.as_ref()),
            _ => Err(self.missing(pid)),
        }
    }

    /// `Network.prototype.protocolSize()`.
    pub fn prototype_size(&self) -> SimResult<usize> {
        if self.no_prototype {
            return Err(SimError::null_pointer(
                "Cannot invoke \"peersim.core.Node.protocolSize()\" because \"peersim.core.Network.prototype\" is null",
            ));
        }
        Ok(self.columns.len())
    }

    #[inline]
    pub fn get_mut(&mut self, pid: Pid) -> SimResult<&mut dyn Protocol<R>> {
        if self.no_prototype || !matches!(self.columns.get(pid), Some(Some(_))) {
            return Err(self.missing(pid));
        }
        match &mut self.columns[pid] {
            Some(column) => Ok(column.as_mut()),
            None => unreachable!(),
        }
    }

    #[inline]
    pub fn linkable(&self, pid: Pid) -> SimResult<&dyn Linkable> {
        let column = self
            .get(pid)
            .map_err(|_| self.cast_error(pid, "peersim.core.Linkable", |r| r.linkable))?;
        column
            .linkable()
            .ok_or_else(|| SimError::class_cast(column.java_class(), "peersim.core.Linkable"))
    }

    #[inline]
    pub fn linkable_mut(&mut self, pid: Pid) -> SimResult<&mut dyn Linkable> {
        if self.get(pid).is_err() {
            return Err(self.cast_error(pid, "peersim.core.Linkable", |r| r.linkable));
        }
        let column = self.get_mut(pid)?;
        let class = column.java_class();
        column
            .linkable_mut()
            .ok_or_else(|| SimError::class_cast(class, "peersim.core.Linkable"))
    }

    #[inline]
    pub fn single_value(&self, pid: Pid) -> SimResult<&dyn SingleValue> {
        let column = self.get(pid).map_err(|_| {
            self.cast_error(pid, "peersim.vector.SingleValue", |r| r.single_value)
        })?;
        column
            .single_value()
            .ok_or_else(|| SimError::class_cast(column.java_class(), "peersim.vector.SingleValue"))
    }

    #[inline]
    pub fn single_value_mut(&mut self, pid: Pid) -> SimResult<&mut dyn SingleValue> {
        if self.get(pid).is_err() {
            return Err(self.cast_error(pid, "peersim.vector.SingleValue", |r| r.single_value));
        }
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

    /// Like [`column`](Self::column), to change the state. To call a method that also needs the
    /// simulation, use [`Sim::with_column`].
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

/// A column taken out of `sim.protocols`, which goes back even if a [`throw`](crate::throw)
/// unwinds. Dropping it is only for that case: a cold path costs the normal one nothing.
struct CheckedOut<'a, R: SimRng> {
    sim: &'a mut Sim<R>,
    pid: Pid,
    generation: u32,
    column: Option<Box<dyn Protocol<R>>>,
}

impl<R: SimRng> Drop for CheckedOut<'_, R> {
    #[inline(always)]
    fn drop(&mut self) {
        if let Some(column) = self.column.take() {
            self.sim.put_back_unwound(self.pid, self.generation, column);
        }
    }
}

/// What the cycle event of a node does when it fires while the node is down.
#[derive(Clone, Copy, Default)]
pub struct WhileDown {
    pub reschedule: bool,
    pub execute: bool,
}

/// What the event queue holds. The target is in the variants so that this takes 24 bytes.
pub enum Queued<R: SimRng> {
    /// `ControlEvent` of the control with this order.
    Control(usize),
    NextCycle {
        event: Box<dyn NextCycleEvent<R>>,
        node: NodeId,
        pid: u8,
        while_down: WhileDown,
    },
    Message {
        event: Box<dyn Event>,
        node: NodeId,
        pid: u8,
    },
    /// A message that can be cancelled. [`Pending`] has its event.
    Timer {
        id: u64,
        node: NodeId,
        pid: u8,
        /// [`Event::held_while_down`], also once it was cancelled.
        held: bool,
    },
}

const _: () = assert!(std::mem::size_of::<Option<Queued<UntracedRng>>>() <= 24);

impl<R: SimRng> Queued<R> {
    pub fn java_class(&self) -> &'static str {
        match self {
            Queued::Control(_) => "peersim.edsim.ControlEvent",
            Queued::NextCycle { event, .. } => event.java_class(),
            Queued::Message { event, .. } => event.java_class(),
            Queued::Timer { .. } => unreachable!("its event is in `Pending`"),
        }
    }

    pub fn target(&self) -> Option<(NodeId, Pid)> {
        match *self {
            Queued::Control(_) => None,
            Queued::NextCycle { node, pid, .. }
            | Queued::Message { node, pid, .. }
            | Queued::Timer { node, pid, .. } => Some((node, pid.into())),
        }
    }
}

/// The number of slots from which prefetching saves time whatever the delays of the messages.
/// Removed nodes keep their slots, so a network that shrinks goes on prefetching. In smaller
/// networks the caches hold most of what an event uses.
const PREFETCH_NODES: usize = 200_000;

/// An event from [`Sim::take_queue`].
pub struct Taken<R: SimRng> {
    pub time: i64,
    pub priority: u32,
    pub event: Queued<R>,
    /// The ID, if it can be cancelled.
    pub timer: Option<u64>,
}

pub(crate) struct EventQueue<R: SimRng> {
    heap: Heap<Queued<R>>,
    timers: Pending,
    /// Events that wait for a node that is down, see [`Event::held_while_down`].
    held: HashMap<NodeId, Vec<Queued<R>>>,
    priorities: Priorities,
    endtime: i64,
    /// `TracingHeap.nextCheckpoint`.
    next_checkpoint: i64,
}

impl<R: SimRng> EventQueue<R> {
    /// The event of the timer `first`, or if it was cancelled the next event. A timer that has to
    /// wait for its node stays one, so that it can still be cancelled.
    #[inline(never)]
    fn first_not_cancelled(
        &mut self,
        mut first: Option<(i64, Queued<R>)>,
        network: &Network,
    ) -> Option<(i64, Queued<R>)> {
        while let Some((time, Queued::Timer { id, node, pid, held })) = first {
            if held && network.fail_state(node) == FailState::Down {
                if self.timers.get(id).is_some() {
                    return first;
                }
                // or its release would not draw a priority, which changes the later ones
                self.hold(node, Queued::Timer { id, node, pid, held });
            } else if let Some(event) = self.timers.take(id) {
                return Some((time, Queued::Message { event, node, pid }));
            }
            first = self.heap.remove_first();
        }
        first
    }

    fn events(&self) -> impl Iterator<Item = &Queued<R>> {
        self.heap.payloads().chain(self.held.values().flatten())
    }

    fn hold(&mut self, node: NodeId, queued: Queued<R>) {
        self.held.entry(node).or_default().push(queued);
    }

    fn discard_held(&mut self, node: NodeId) {
        for queued in self.held.remove(&node).unwrap_or_default() {
            if let Queued::Timer { id, .. } = queued {
                self.timers.take(id);
            }
        }
    }

    /// `None` for a timer that was cancelled.
    fn class(&self, queued: &Queued<R>) -> Option<&'static str> {
        match queued {
            Queued::Timer { id, .. } => self.timers.get(*id).map(|event| event.java_class()),
            queued => Some(queued.java_class()),
        }
    }
}

/// How the priorities of events and controls are made, which decide the order of those with the
/// same time.
#[derive(Clone, Copy)]
pub(crate) struct Priorities {
    /// Events draw a number of this many bits, and a control has its position in the configuration.
    bits: u32,
    /// Is set in the priority of every event.
    events: i64,
    /// Is set in the priority of every control.
    controls: i64,
}

impl Priorities {
    /// For a queue with `pbits` bits for the priority, or one more if there is an `order`.
    pub fn new(pbits: u32, order: Option<ControlOrder>) -> Self {
        let highest = 1 << pbits;
        let (events, controls) = match order {
            None => (0, 0),
            Some(ControlOrder::First) => (highest, 0),
            Some(ControlOrder::Last) => (0, highest),
        };
        Priorities { bits: pbits, events, controls }
    }

    pub fn max_controls(&self) -> usize {
        1 << self.bits
    }
}

struct Out {
    sink: Box<dyn Write>,
    lines: Option<StdoutLines>,
    scratch: String,
    tags: Option<OutputTags>,
}

struct OutputTags {
    ranges: String,
    timed: Vec<String>,
    pending: String,
}

impl Out {
    fn emit(&mut self, tracer: &mut impl Tracer, time: i64) {
        if let Some(tags) = &mut self.tags {
            for chunk in self.scratch.split_inclusive('\n') {
                let Some(line) = chunk.strip_suffix('\n') else {
                    tags.pending.push_str(chunk);
                    break;
                };
                tags.pending.push_str(line);
                if let Some((name, _)) = tags.pending.split_once(':').filter(|(_, m)| !m.contains(':')) {
                    let start = name.len() + 1;
                    if tags.timed.iter().any(|observer| observer == name) {
                        tags.pending.insert_str(start, &format!(" TIME {time} "));
                    }
                    tags.pending.insert_str(start, &tags.ranges);
                    tags.pending.insert(start, ' ');
                }
                tags.pending.push_str("\x01\n");
                if let Some(lines) = &mut self.lines {
                    lines.feed(tracer, tags.pending.as_bytes());
                }
                let _ = self.sink.write_all(tags.pending.as_bytes());
                tags.pending.clear();
            }
        } else {
            if let Some(lines) = &mut self.lines {
                lines.feed(tracer, self.scratch.as_bytes());
            }
            let _ = self.sink.write_all(self.scratch.as_bytes());
        }
    }
}

pub struct Sim<R: SimRng> {
    pub config: Config,
    /// `Properties::compat_1_0_5` of the configuration.
    pub(crate) compat_1_0_5: bool,
    /// Gives the slots of nodes that nothing refers to any more to new nodes, so that memory
    /// follows the nodes in use. References are looked for between cycles and events. On if
    /// every component is one of this crate's or of `peersim-protocols`. A program with its
    /// own components can turn it on before the run, here or in the [`Registry`], if its
    /// protocols implement [`Protocol::clone_into`] and [`Protocol::node_refs`], its events
    /// [`Event::node_refs`], it passes any other [`NodeId`] it keeps between calls to
    /// [`Network::pin`], and it orders nodes by [`Network::id`] rather than by `NodeId`.
    pub reuse_slots: bool,
    /// `CommonState.r`.
    pub rng: R,
    pub network: Network,
    pub protocols: Protocols<R>,
    pub state: State,
    /// `CDScheduler.sch`: the schedule of each `CdProtocol`, set once per run.
    pub(crate) cd_schedules: Option<Vec<Option<Scheduler>>>,
    registry: Rc<Registry<R>>,
    fast: OnceCell<Result<FastConfig, ConfigError>>,
    queue: Option<EventQueue<R>>,
    /// Changes of nodes that the protocols still have to be told, in order.
    changes: VecDeque<(NodeId, Change)>,
    /// Whether the hooks for one of them are running.
    telling: bool,
    /// By pid: what `detector` names.
    detectors: OnceCell<Vec<SimResult<Option<Pid>>>>,
    /// See [`Sim::events_processed_by`]. The queue takes no more protocols than this.
    processed: [u64; i8::MAX as usize + 1],
    /// `random.seed`, or the time that replaces it.
    seed: i64,
    /// Whether the static initializer of `CommonState` has run.
    common_state: bool,
    node_depth: u32,
    transport_depth: u32,
    statics: HashMap<TypeId, Box<dyn Any>>,
    out: Out,
    pub(crate) before_files: Option<Box<dyn FnOnce()>>,
    pub(crate) report_sink: Option<Box<dyn FnMut(Row)>>,
    pub(crate) loss_hook: Option<Box<dyn FnMut(&Loss)>>,
    /// Counts from 1.
    pub(crate) experiment: i32,
    trace_step: i64,
}

/// `Configuration.getInstance` rethrows what a constructor throws, but an `Error` or a
/// checked exception only as the message of a new `RuntimeException`.
fn thrown_by_constructor(e: SimError) -> SimError {
    match e {
        SimError::Java { class, message } if class.ends_with("Error") => {
            SimError::runtime(match message {
                Some(message) => format!("{class}: {message}"),
                None => class.to_string(),
            })
        }
        e => e,
    }
}

fn heap_error(e: HeapError) -> SimError {
    SimError::illegal_argument(e.to_string())
}

impl Sim<UntracedRng> {
    /// A simulation that writes no trace. The run seeds the generator from `random.seed`.
    pub fn untraced(
        config: Config,
        registry: Registry<UntracedRng>,
        stdout: Box<dyn Write>,
    ) -> Self {
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        Self::new(config, registry, rng, stdout, 0)
    }
}

impl<R: SimRng> Sim<R> {
    /// `trace_step` is the checkpoint interval of event-driven runs; it is not used
    /// when `rng` does not trace.
    pub fn new(
        config: Config,
        registry: impl Into<Rc<Registry<R>>>,
        rng: R,
        stdout: Box<dyn Write>,
        trace_step: i64,
    ) -> Self {
        let registry = registry.into();
        Sim {
            compat_1_0_5: config.properties().compat_1_0_5,
            config,
            reuse_slots: registry.reuse_slots,
            rng,
            network: Network::default(),
            protocols: Protocols {
                columns: Vec::new(),
                pending: Vec::new(),
                generation: 0,
                names: Vec::new(),
                no_prototype: false,
                classes: Vec::new(),
                traffic: Vec::new(),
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
            registry,
            fast: OnceCell::new(),
            queue: None,
            changes: VecDeque::new(),
            telling: false,
            detectors: OnceCell::new(),
            processed: [0; i8::MAX as usize + 1],
            seed: 0,
            common_state: false,
            node_depth: 0,
            transport_depth: 0,
            statics: HashMap::new(),
            out: Out {
                sink: stdout,
                lines: Some(StdoutLines::new()),
                scratch: String::new(),
                tags: None,
            },
            before_files: None,
            report_sink: None,
            loss_hook: None,
            experiment: 1,
            trace_step,
        }
    }

    /// `CommonState.getTime`.
    #[inline]
    pub fn time(&self) -> i64 {
        self.state.clock.time()
    }

    /// `CDState.getCycle`. Fails outside of the cycle-driven engine.
    pub fn cycle(&self) -> SimResult<i32> {
        self.state.cycle()
    }

    /// Random numbers of their own for the component or the purpose `name`. They depend only on
    /// `random.seed`, the number of the experiment and `name`, and drawing them leaves
    /// [`rng`](Self::rng) as it is. Two variants of a protocol that choose their peers with such
    /// a stream therefore make the same choices, whatever else they draw.
    ///
    /// A stream starts from its beginning whenever this is called, so call it once, in the
    /// constructor of the component, and keep the result. Components that use the same name get
    /// the same numbers. The configuration prefix is a name that no other component has.
    ///
    /// A sweep gives every point another `random.seed`. To compare its points on the same
    /// numbers, sweep over the seed as well: `range.seed random.seed;1:5`.
    pub fn stream(&self, name: &str) -> Stream {
        self.node_streams(name).shared()
    }

    /// Like [`stream`](Self::stream), with a stream for every node, so that the numbers of a node
    /// do not depend on the order in which nodes run.
    pub fn node_streams(&self, name: &str) -> NodeStreams {
        NodeStreams::new(self.seed, self.experiment, name)
    }

    // ---- stdout ----

    pub(crate) fn redirect_stdout(&mut self) -> SimResult<()> {
        if !self.config.contains("simulation.stdout") {
            return Ok(());
        }
        let class = self.class_name("simulation.stdout")?;
        if class == "java.io.PrintStream" {
            self.out.sink =
                Box::new(OutputFiles::open(self, "simulation.stdout").map_err(SimError::runtime)?);
            self.out.lines = None;
            return Ok(());
        }
        if class != "peersim.rangesim.TaggedOutputStream" {
            self.construct("simulation.stdout", &class).map_err(thrown_by_constructor)?;
            return Err(SimError::class_cast(&class, "java.io.PrintStream"));
        }
        self.out.tags = Some(OutputTags {
            ranges: self.config.get_string_or("simulation.stdout.ranges", ""),
            timed: self.config.get_string_or("simulation.timed-observers", "")
                .split([' ', ':', ','])
                .map(|name| format!("control.{name}"))
                .collect(),
            pending: String::new(),
        });
        Ok(())
    }

    /// `System.out.print`.
    pub fn print(&mut self, text: impl fmt::Display) {
        let out = &mut self.out;
        out.scratch.clear();
        let _ = write!(out.scratch, "{text}");
        out.emit(self.rng.tracer(), self.state.clock.time());
    }

    /// `System.out.println`.
    pub fn println(&mut self, text: impl fmt::Display) {
        let out = &mut self.out;
        out.scratch.clear();
        let _ = writeln!(out.scratch, "{text}");
        out.emit(self.rng.tracer(), self.state.clock.time());
    }

    /// `File::create`. In a parallel sweep it first waits for the points before this one to end,
    /// so files with the same name in several points end up as in a sequential sweep. When a
    /// configuration is only checked, it touches no file and discards what is written.
    pub fn create_file(&mut self, path: impl AsRef<Path>) -> std::io::Result<File> {
        if let Some(wait) = self.before_files.take() {
            wait();
        }
        if self.is_recovering() {
            let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
            return File::options().write(true).open(null);
        }
        File::create(path)
    }

    /// Flushes stdout and ends the trace. Call once, whether the run failed or not.
    pub fn finish(&mut self) -> std::io::Result<()> {
        if let Some(lines) = &mut self.out.lines {
            lines.finish(self.rng.tracer());
        }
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
        if self.config.properties().get(name) == Some("java.io.PrintStream") {
            return Ok(self.config.get_class_string(name)?.to_owned());
        }
        Ok(self.config.get_class_name(name, self.registry.classes())?)
    }

    fn instantiate<T: ?Sized>(
        &mut self,
        name: &str,
        java_type: &str,
        pick: fn(&ClassEntry<R>) -> Option<&Ctor<R, T>>,
    ) -> SimResult<Box<T>> {
        self.instantiate_uncast(name, java_type, pick)?
    }

    /// `Configuration.getInstance(name)` with the cast to `T` left to the caller: the inner
    /// error is the `ClassCastException`, to be thrown where the original casts.
    fn instantiate_uncast<T: ?Sized>(
        &mut self,
        name: &str,
        java_type: &str,
        pick: fn(&ClassEntry<R>) -> Option<&Ctor<R, T>>,
    ) -> SimResult<SimResult<Box<T>>> {
        let class = self.class_name(name)?;
        self.init_class(&class)?;
        let registry = Rc::clone(&self.registry);
        if let Some(ctor) = registry.get(&class).and_then(pick) {
            return ctor(name, self).map(Ok).map_err(thrown_by_constructor);
        }
        self.construct(name, &class)
            .map_err(thrown_by_constructor)?;
        Ok(Err(SimError::class_cast(&class, java_type)))
    }

    /// `Class.forName` initializes the class, outside the reflective constructor call.
    fn init_class(&mut self, class: &str) -> SimResult<()> {
        match self.registry.get(class).and_then(|entry| entry.static_init) {
            Some(init) => init(self),
            None => Ok(()),
        }
    }

    /// The elements of `Configuration.getInstanceArray`, each cast to `Control` only when used.
    pub fn new_control_uncast(&mut self, name: &str) -> SimResult<SimResult<Box<dyn Control<R>>>> {
        match self.instantiate_uncast(name, "peersim.core.Control", |e| e.control.as_ref()) {
            Err(SimError::Config(error)) if self.config.is_checking() => {
                self.config.check_result(Err(error), ())?;
                Ok(Ok(Box::new(NullControl)))
            }
            Err(SimError::Java { class, message })
                if self.config.is_checking() && !class.ends_with("Error") =>
            {
                self.config.report_error(message.as_deref().unwrap_or("null"));
                Ok(Ok(Box::new(NullControl)))
            }
            result => result,
        }
    }

    /// `Configuration.getInstanceArray(name)` cast to `NodeInitializer`s: all are constructed
    /// before the first cast.
    pub fn new_node_initializers(
        &mut self,
        name: &str,
    ) -> SimResult<Vec<Box<dyn NodeInitializer<R>>>> {
        let mut inits = Vec::new();
        for name in self.config.get_names(name)? {
            inits.push(
                self.instantiate_uncast(&name, "peersim.dynamics.NodeInitializer", |e| {
                    e.node_initializer.as_ref()
                })?,
            );
        }
        inits.into_iter().collect()
    }

    /// `Configuration.getInstance(name)` for an object of a type the caller does not want:
    /// runs the constructor of `class` for what it throws and discards the object.
    pub(crate) fn construct(&mut self, name: &str, class: &str) -> SimResult<()> {
        let registry = Rc::clone(&self.registry);
        if let Some(entry) = registry.get(class) {
            if let Some(ctor) = &entry.protocol {
                return ctor(name, self).map(drop);
            }
            if let Some(ctor) = &entry.control {
                return ctor(name, self).map(drop);
            }
            if let Some(ctor) = &entry.node_initializer {
                return ctor(name, self).map(drop);
            }
            if let Some(ctor) = &entry.next_cycle {
                return ctor(name, self).map(drop);
            }
        }
        match class {
            "java.io.PrintStream" => OutputFiles::open(self, name).map(drop).map_err(SimError::runtime),
            "peersim.config.NullPrintStream" => Err(SimError::illegal_parameter(
                name,
                "Class NullPrintStream has no NullPrintStream(String) constructor",
            )),
            "peersim.core.Scheduler" => self.scheduler(name, true).map(drop),
            "peersim.edsim.Heap" | "trace.TracingHeap" => self.heap_params(name).map(drop),
            // their constructors take the name for something else and throw nothing
            "trace.TracingRandom" | "org.nfunk.jep.ParseException" => Ok(()),
            "peersim.rangesim.TaggedOutputStream" => {
                self.config.get_string_or("simulation.timed-observers", "");
                self.config.get_string_or(&format!("{name}.ranges"), "");
                Ok(())
            }
            _ if self.is_node_class(class) => {
                // a node that is its own protocol recurses until the JVM gives up
                if self.node_depth > 500 {
                    return Err(SimError::Java {
                        class: "java.lang.StackOverflowError",
                        message: None,
                    });
                }
                self.node_depth += 1;
                for protocol in self.config.get_names("protocol")? {
                    self.new_protocol(&protocol)?;
                }
                self.node_depth -= 1;
                self.init_node_class(name, class)
            }
            "peersim.config.ConfigProperties" | "peersim.config.ParsedProperties" => {
                let mut properties = Properties::new();
                properties.compat_1_0_5 = self.compat_1_0_5;
                let result = if class == "peersim.config.ParsedProperties" {
                    properties.load_file(name)
                } else {
                    std::fs::read(name).map_err(LoadError::Io).and_then(|bytes| {
                        properties.load_property_string(&String::from_utf8_lossy(&bytes))
                    })
                };
                result.map_err(|error| match error {
                    LoadError::Exit(stderr) => SimError::Exit { code: 1, stderr },
                    LoadError::Exception { class, message } => SimError::java(class, message),
                    LoadError::Io(_) => SimError::runtime(format!(
                        "java.io.FileNotFoundException: {name} (No such file or directory)"
                    )),
                })
            }
            _ => Err(SimError::Unsupported(format!(
                "class {class}, named by {name}"
            ))),
        }
    }

    /// The parameters `new Heap(prefix)` reads: `(pbits, size)`.
    pub(crate) fn heap_params(&self, prefix: &str) -> SimResult<(i32, usize)> {
        const PAR_PBITS_LEGACY: &str = "simulation.timebits";
        let config = &self.config;
        let size = config.get_int_or(&format!("{prefix}.size"), 65536)?;
        let pbits_name = format!("{prefix}.pbits");
        let pbits = if !config.contains(PAR_PBITS_LEGACY) {
            config.get_int_or(&pbits_name, 8)?
        } else {
            let pbits = config.get_int(PAR_PBITS_LEGACY)?;
            if config.contains(&pbits_name) {
                return Err(SimError::illegal_parameter(
                    PAR_PBITS_LEGACY,
                    format!(
                        "Your configuration file contains both {pbits_name} and {PAR_PBITS_LEGACY}; \
                         please remove {PAR_PBITS_LEGACY}"
                    ),
                ));
            }
            pbits
        };
        peersim_kernel::heap::validate_pbits(pbits)
            .map_err(|e| SimError::illegal_parameter(pbits_name, e.to_string()))?;
        let size = usize::try_from(size)
            .map_err(|_| SimError::java("java.lang.NegativeArraySizeException", size.to_string()))?;
        Ok((pbits, size))
    }

    /// The static initializer of `CommonState`: creates and seeds the generator. It runs
    /// when the class is first used, and whatever it throws surfaces as an `Error`.
    pub(crate) fn init_common_state(&mut self) -> SimResult<()> {
        if self.common_state {
            return Ok(());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let seed = self
            .config
            .get_long_or("random.seed", now)
            .map_err(|_| SimError::initializer())?;
        if self.config.contains("random") {
            let result = self.class_name("random").and_then(|class| {
                if class == "trace.TracingRandom" {
                    return Ok(());
                }
                self.construct("random", &class)?;
                Err(SimError::class_cast(&class, "peersim.util.ExtendedRandom"))
            });
            match result {
                Err(SimError::Config(error)) if self.config.is_checking() => {
                    self.config.check_result(Err(error), ())?;
                }
                Err(_) => return Err(SimError::initializer()),
                Ok(()) => {}
            }
        }
        self.rng.set_seed(seed);
        self.seed = seed;
        self.common_state = true;
        Ok(())
    }

    /// The checkpoint the oracle's `trace.Main` takes after `Simulator.main` returns.
    pub fn final_checkpoint(&mut self) -> SimResult<()> {
        if self.rng.tracer().enabled() {
            self.init_common_state()?;
            self.checkpoint();
        }
        Ok(())
    }

    /// `(Control) Configuration.getInstance(name)`.
    pub fn new_control(&mut self, name: &str) -> SimResult<Box<dyn Control<R>>> {
        self.new_control_uncast(name)?
    }

    /// A control of the configuration with its schedule.
    pub(crate) fn scheduled_control(
        &mut self,
        name: &str,
        use_default: bool,
    ) -> SimResult<(Box<dyn Control<R>>, Schedule)> {
        let control = self.new_control(name);
        match control.and_then(|mut control| {
            let schedule = Schedule::new(name, control.as_mut(), use_default, self)?;
            Ok((control, schedule))
        }) {
            Err(error) => {
                self.recover(error)?;
                let never = SchedulerParams {
                    at: Some(-1),
                    ..SchedulerParams::default()
                };
                let schedule = Scheduler::new(never, use_default)
                    .map_err(|e| SimError::illegal_parameter(name, e.to_string()))?;
                Ok((Box::new(NullControl), Schedule::configured(schedule)))
            }
            loaded => loaded,
        }
    }

    /// Whether a configuration check goes on after an error that ends a run. Java's does not.
    pub(crate) fn is_recovering(&self) -> bool {
        self.config.is_checking() && !self.compat_1_0_5
    }

    pub(crate) fn recover(&self, error: SimError) -> SimResult<()> {
        if !self.is_recovering() {
            return Err(error);
        }
        self.config.report_error(error.message());
        Ok(())
    }

    /// `(NodeInitializer) Configuration.getInstance(name)`.
    pub fn new_node_initializer(&mut self, name: &str) -> SimResult<Box<dyn NodeInitializer<R>>> {
        self.instantiate(name, "peersim.dynamics.NodeInitializer", |e| {
            e.node_initializer.as_ref()
        })
    }

    /// `(NextCycleEvent) Configuration.getInstance(name)`.
    pub fn new_next_cycle(&mut self, name: &str) -> SimResult<Box<dyn NextCycleEvent<R>>> {
        self.instantiate(name, "peersim.edsim.NextCycleEvent", |e| e.next_cycle.as_ref())
    }

    fn new_protocol(&mut self, name: &str) -> SimResult<Box<dyn Protocol<R>>> {
        self.instantiate(name, "peersim.core.Protocol", |e| e.protocol.as_ref())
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
        while let Some(node) = self.network.pop() {
            self.network.mark_dead(node);
            self.run_on_kill(node);
        }
        if let Some(queue) = &mut self.queue {
            for node in queue.held.keys().copied().collect::<Vec<_>>() {
                queue.discard_held(node);
            }
        }
        self.changes.clear();
        let size = self.config.get_int("network.size")?;
        let capacity = self.config.get_int_or("network.initialCapacity", size)?;
        if capacity < size {
            return Err(SimError::illegal_argument(
                "network.initialCapacity is less than network.size",
            ));
        }
        if capacity < 0 {
            return Err(SimError::java(
                "java.lang.NegativeArraySizeException",
                capacity.to_string(),
            ));
        }
        self.network.clear(capacity as usize);
        self.protocols.clear();
        // the size is set before there are nodes, and the prototype only after it is built
        self.network.declare_size(Some(size));
        self.protocols.no_prototype = true;
        if !self.config.contains("network.node") {
            progress!("Network: no node defined, using GeneralNode");
            self.new_prototype()?;
        } else {
            let class = self.class_name("network.node")?;
            self.init_class(&class)?;
            if !self.is_node_class(&class) {
                self.construct("network.node", &class)
                    .map_err(thrown_by_constructor)?;
                return Err(SimError::class_cast(&class, "peersim.core.Node"));
            }
            // a named class goes through `Configuration.getInstance`
            self.new_prototype().map_err(thrown_by_constructor)?;
            self.protocols.no_prototype = false;
            self.init_node_class("network.node", &class).map_err(thrown_by_constructor)?;
        }
        self.protocols.no_prototype = false;
        if size >= 0 {
            self.network.declare_size(None);
        }
        for _ in 0..size {
            let node = self.clone_node(NodeId::PROTOTYPE)?;
            self.network.add(node)?;
        }
        Ok(())
    }

    fn is_node_class(&self, class: &str) -> bool {
        matches!(class, "peersim.core.GeneralNode" | "peersim.core.ModifiableNode")
            || self.registry.get(class).is_some_and(|entry| entry.node.is_some())
    }

    fn init_node_class(&mut self, name: &str, class: &str) -> SimResult<()> {
        let registry = Rc::clone(&self.registry);
        match registry.get(class).and_then(|entry| entry.node.as_ref()) {
            Some(init) => init(name, self),
            None => Ok(()),
        }
    }

    /// `new GeneralNode(prefix)` as the prototype.
    fn new_prototype(&mut self) -> SimResult<()> {
        let names = self.config.get_names("protocol")?;
        self.state.node = self.network.new_slot();
        let mut failure = None;
        for (pid, name) in names.into_iter().enumerate() {
            self.state.pid = pid;
            match self.new_protocol(&name) {
                Ok(column) => self.protocols.push(name, column),
                Err(error) => {
                    if let Some(earlier) = failure.replace(error) {
                        self.recover(earlier)?;
                    }
                    if !self.is_recovering() {
                        break;
                    }
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// `(Node) from.clone()`. The new node is not in the network until it is added. Inside a
    /// protocol's own method use [`Sim::clone_node_with`].
    pub fn clone_node(&mut self, from: NodeId) -> SimResult<NodeId> {
        self.clone_columns(from, None)
    }

    /// [`Sim::clone_node`] for a running protocol, which passes its own `pid` and `self`. As
    /// in Java the new node's state is there when this returns, copied from what `from` holds
    /// now. It fails if another protocol is running as well, such as the sender of a message
    /// that `pid` is transporting.
    pub fn clone_node_with(
        &mut self,
        from: NodeId,
        pid: Pid,
        running: &mut dyn Protocol<R>,
    ) -> SimResult<NodeId> {
        if !self.protocols.is_checked_out(pid) {
            return Err(SimError::illegal_argument(format!("protocol {pid} is not running")));
        }
        // Java has run `onKill` by now
        self.run_pending(pid, self.protocols.generation, running)?;
        self.clone_columns(from, Some((pid, running)))
    }

    fn clone_columns(
        &mut self,
        from: NodeId,
        mut running: Option<(Pid, &mut dyn Protocol<R>)>,
    ) -> SimResult<NodeId> {
        // a failure after the first column has grown would leave the others behind
        for pid in 0..self.protocols.len() {
            if running.as_ref().is_none_or(|(own, _)| *own != pid) {
                self.protocols.get(pid)?;
            }
        }
        let slots = self.network.slots();
        let node = self.network.new_slot();
        self.network.copy_fields(from, node);
        self.state.node = node;
        for pid in 0..self.protocols.len() {
            self.state.pid = pid;
            let column = match &mut running {
                Some((own, column)) if *own == pid => &mut **column,
                _ => self.protocols.get_mut(pid)?,
            };
            if node.slot() < slots {
                column.clone_into(from, node);
            } else {
                column.clone_node(from);
            }
        }
        Ok(node)
    }

    /// Collects the slots to reuse. The engines call it where no component is running, so
    /// that every reference is in a column, in the queue or in `state`, or given by `queued`.
    #[inline]
    pub(crate) fn free_slots(&mut self, queued: impl FnOnce(&mut dyn FnMut(NodeId))) {
        if self.network.collection_due() && self.reuse_slots {
            self.collect_slots(queued);
        }
    }

    #[cold]
    fn collect_slots(&mut self, queued: impl FnOnce(&mut dyn FnMut(NodeId))) {
        let mut roots = vec![NodeId::PROTOTYPE, self.state.node];
        queued(&mut |node| roots.push(node));
        for queued in self.queue.iter().flat_map(EventQueue::events) {
            roots.extend(queued.target().map(|(node, _)| node));
            if let Queued::Message { event, .. } = queued {
                event.node_refs(&mut |node| roots.push(node));
            }
        }
        for event in self.queue.iter().flat_map(|q| q.timers.events()) {
            event.node_refs(&mut |node| roots.push(node));
        }
        let columns = &self.protocols.columns;
        self.network.collect(roots, |node, visit| {
            for column in columns.iter().flatten() {
                column.node_refs(node, visit);
            }
        });
    }

    /// `node.setFailState(Fallible.DEAD)`. Runs [`Protocol::on_death`] of all protocols, then
    /// [`Protocol::on_kill`].
    pub fn kill(&mut self, node: NodeId) -> SimResult<()> {
        self.network.mark_dead(node);
        if let Some(queue) = &mut self.queue {
            queue.discard_held(node);
        }
        self.announce(node, Change::Dead)
    }

    fn run_on_kill(&mut self, node: NodeId) {
        let generation = self.protocols.generation;
        for (pid, column) in self.protocols.columns.iter_mut().enumerate() {
            if let Some(column) = column {
                column.on_kill(node);
            } else {
                self.protocols.pending.push((generation, pid, node, Change::Killed));
            }
        }
    }

    /// `node.setFailState` with `OK` or `DOWN`, which also runs [`Protocol::on_up`] or
    /// [`Protocol::on_down`] of all protocols and gives the node the events that were
    /// [held](Event::held_while_down) for it. Does nothing if the node is in that state already.
    pub fn set_up(&mut self, node: NodeId, up: bool) -> SimResult<()> {
        let before = self.network.is_up(node);
        self.network.set_up(node, up)?;
        if up == before {
            return Ok(());
        }
        if up {
            self.release(node)?;
        }
        self.announce(node, if up { Change::Up } else { Change::Down })
    }

    /// Tells all protocols of a change. One that a hook makes has to wait until all know of the
    /// one before.
    fn announce(&mut self, node: NodeId, change: Change) -> SimResult<()> {
        self.changes.push_back((node, change));
        if self.telling {
            return Ok(());
        }
        self.telling = true;
        let mut result = Ok(());
        while let Some((node, change)) = self.changes.pop_front() {
            result = result.and(self.tell(node, change));
        }
        self.telling = false;
        result
    }

    pub(crate) fn hold(&mut self, node: NodeId, queued: Queued<R>) {
        if let Some(queue) = &mut self.queue {
            queue.hold(node, queued);
        }
    }

    /// Puts the events that waited for `node` back into the queue. In time windows its lane has them.
    fn release(&mut self, node: NodeId) -> SimResult<()> {
        let Some(held) = self.queue.as_mut().and_then(|queue| queue.held.remove(&node)) else {
            return Ok(());
        };
        for queued in held {
            let pid = queued.target().map_or(0, |(_, pid)| pid);
            if self.is_before_end(0) {
                let class = self.queue.as_ref().and_then(|queue| queue.class(&queued));
                self.enqueue(0, queued, pid, |_| class)?;
            }
        }
        Ok(())
    }

    /// Runs the hooks of all columns for `change`. Those that are checked out follow later.
    fn tell(&mut self, node: NodeId, change: Change) -> SimResult<()> {
        let generation = self.protocols.generation;
        let mut result = Ok(());
        for pid in 0..self.protocols.len() {
            let told = if self.protocols.is_checked_out(pid) {
                self.protocols.pending.push((self.protocols.generation, pid, node, change));
                Ok(())
            } else {
                // a throw must not keep the others from being told
                catch(|| self.with_protocol(pid, |column, sim| sim.run_hook(node, change, pid, column)))
                    .and_then(|told| told)
            };
            result = result.and(told);
            // the node is gone if the hook has reset the network
            if self.protocols.generation != generation {
                return result;
            }
        }
        if let Change::Dead = change {
            result = result.and(catch(|| self.run_on_kill(node)));
        }
        result
    }

    fn run_hook(&mut self, node: NodeId, change: Change, pid: Pid, column: &mut dyn Protocol<R>) -> SimResult<()> {
        match change {
            Change::Down => column.on_down(node, pid, self),
            Change::Up => column.on_up(node, pid, self),
            Change::Dead => column.on_death(node, pid, self),
            Change::Killed => {
                column.on_kill(node);
                Ok(())
            }
        }
    }

    /// Tells a checked-out column what became of nodes while its code was running.
    #[inline]
    pub(crate) fn run_pending(
        &mut self,
        pid: Pid,
        generation: u32,
        column: &mut dyn Protocol<R>,
    ) -> SimResult<()> {
        if self.protocols.pending.is_empty() {
            return Ok(());
        }
        self.run_changes(pid, generation, column)
    }

    #[cold]
    fn run_changes(&mut self, pid: Pid, generation: u32, column: &mut dyn Protocol<R>) -> SimResult<()> {
        let mut result = Ok(());
        let own = |&(g, p, ..): &(u32, Pid, NodeId, Change)| (g, p) == (generation, pid);
        while let Some(i) = self.protocols.pending.iter().position(own) {
            let (.., node, change) = self.protocols.pending.remove(i);
            result = result.and(self.run_hook(node, change, pid, column));
        }
        result
    }

    #[cold]
    #[inline(never)]
    fn put_back_unwound(&mut self, pid: Pid, generation: u32, mut column: Box<dyn Protocol<R>>) {
        // a second throw would abort
        while catch(|| self.run_pending(pid, generation, column.as_mut())).is_err() {}
        self.protocols.put_back(pid, Some(column));
    }

    fn detector_pid(&self, pid: Pid) -> SimResult<Option<Pid>> {
        let detector = |pid| {
            let name = format!("{}.detector", self.protocols.name(pid));
            // not through `Config`, whose lookups can be logged
            match self.config.properties().get(&name) {
                Some(_) => Ok(Some(self.config.get_pid(&name)? as Pid)),
                None => Ok(None),
            }
        };
        let all = self.detectors.get_or_init(|| (0..self.protocols.len()).map(detector).collect());
        all[pid].clone()
    }

    /// The [`DelayedFailureDetector`] that the parameter `detector` of the protocol `pid` names.
    pub(crate) fn detector(&self, pid: Pid) -> SimResult<Option<&DelayedFailureDetector>> {
        self.detector_pid(pid)?.map(|detector| self.protocols.column(detector)).transpose()
    }

    /// Whether `node` takes `peer` for down, by the [`DelayedFailureDetector`] that the
    /// parameter `detector` of the protocol `pid` names. Without one it knows at once.
    pub fn suspects(&self, pid: Pid, node: NodeId, peer: NodeId) -> SimResult<bool> {
        Ok(match self.detector(pid)? {
            Some(detector) => detector.suspects(node, peer, self.time(), &self.network),
            None => !self.network.is_up(peer),
        })
    }

    /// `Network.remove()`.
    pub fn remove_last_node(&mut self) -> SimResult<NodeId> {
        let node = self
            .network
            .pop()
            .ok_or_else(|| SimError::index_out_of_bounds(
                self.network.java_size().wrapping_sub(1).into(),
                self.network.capacity(),
            ))?;
        self.kill(node)?;
        Ok(node)
    }

    /// `Network.remove(i)`: swaps node `i` with the last one, then removes it.
    ///
    /// **The last node of the network gets the index `i`**, so data that a component keeps by
    /// index belongs to the wrong nodes from then on. Keep it by [`NodeId::slot`], which never
    /// changes while a node exists.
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
    /// is checked out of `self.protocols` for the duration. If `f` resets the network, the
    /// column it holds is the old one and `self.protocols` has the new one.
    #[inline]
    pub fn with_protocol<T>(
        &mut self,
        pid: Pid,
        f: impl FnOnce(&mut dyn Protocol<R>, &mut Self) -> SimResult<T>,
    ) -> SimResult<T> {
        let mut out = CheckedOut {
            pid,
            generation: self.protocols.generation,
            column: Some(self.protocols.take(pid)?),
            sim: self,
        };
        let Some(column) = &mut out.column else {
            unreachable!()
        };
        let result = f(column.as_mut(), out.sim);
        let told = out.sim.run_pending(pid, out.generation, column.as_mut());
        out.sim.protocols.put_back(pid, out.column.take());
        let value = result?;
        told.map(|()| value)
    }

    /// [`with_protocol`](Self::with_protocol) for a column of known type, the Java call
    /// `((T) node.getProtocol(pid)).start(node, pid)`:
    /// `sim.with_column::<Join, _>(pid, |join, sim| join.start(node, pid, sim))`.
    pub fn with_column<T: Protocol<R>, U>(
        &mut self,
        pid: Pid,
        f: impl FnOnce(&mut T, &mut Self) -> SimResult<U>,
    ) -> SimResult<U> {
        self.with_protocol(pid, |column, sim| {
            let class = column.java_class();
            match (column as &mut dyn Any).downcast_mut() {
                Some(column) => f(column, sim),
                None => Err(SimError::class_cast(class, std::any::type_name::<T>())),
            }
        })
    }

    /// `((CDProtocol) node.getProtocol(pid)).nextCycle(node, pid)`. False, with nothing
    /// done, if the protocol is no `CDProtocol`.
    pub fn next_cycle(&mut self, pid: Pid, node: NodeId) -> SimResult<bool> {
        let Some(info) = self.protocols.classes.get(pid) else {
            return self.protocols.get(pid).map(|_| false);
        };
        if !info.cd {
            return Ok(false);
        }
        if let Some(cycle) = info.detached_cycle {
            return cycle(node, pid, self).map(|()| true);
        }
        self.with_protocol(pid, |column, sim| match column.cd() {
            Some(cd) => cd.next_cycle(node, pid, sim).map(|()| true),
            None => Ok(false),
        })
    }

    /// The transport column, or the error of the cast `(Transport) src.getProtocol(pid)`.
    fn with_transport<T>(
        &mut self,
        pid: Pid,
        f: impl FnOnce(&mut dyn crate::protocol::Transport<R>, &mut Self) -> SimResult<T>,
    ) -> SimResult<T> {
        const TRANSPORT: &str = "peersim.transport.Transport";
        let detached = match self.protocols.get(pid) {
            Ok(column) => column.detached_transport(),
            Err(_) => return Err(self.protocols.cast_error(pid, TRANSPORT, |r| r.transport)),
        };
        if let Some(mut transport) = detached {
            // a transport over itself that never drops recurses until the JVM gives up
            if self.transport_depth > 4000 {
                return Err(SimError::Java {
                    class: "java.lang.StackOverflowError",
                    message: None,
                });
            }
            self.transport_depth += 1;
            let result = f(transport.as_mut(), self);
            self.transport_depth -= 1;
            return result;
        }
        self.with_protocol(pid, |column, sim| {
            let class = column.java_class();
            match column.transport() {
                Some(t) => f(t, sim),
                None => Err(SimError::class_cast(class, TRANSPORT)),
            }
        })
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
        self.with_transport(transport, |t, sim| t.send(src, dest, msg, pid, sim))
    }

    /// `((Transport) src.getProtocol(transport)).getLatency(src, dest)`.
    pub fn latency(&mut self, transport: Pid, src: NodeId, dest: NodeId) -> SimResult<i64> {
        self.with_transport(transport, |t, sim| t.latency(src, dest, sim))
    }

    // ---- event queue ----

    pub(crate) fn open_queue(&mut self, heap: Heap<Queued<R>>, priorities: Priorities, endtime: i64) {
        self.processed.fill(0);
        self.queue = Some(EventQueue {
            heap,
            timers: Pending::default(),
            held: HashMap::new(),
            priorities,
            endtime,
            next_checkpoint: 0,
        });
    }

    /// Empties the queue in no particular order, but the same one in every run. With the time
    /// of each event comes its priority, scaled to 32 bits.
    pub(crate) fn take_queue(&mut self) -> Vec<Taken<R>> {
        self.queue.as_mut().map_or(Vec::new(), |q| {
            let shift = 32 - q.heap.pbits();
            let timers = &mut q.timers;
            let events = q.heap.drain().filter_map(|(time, priority, event)| {
                let (event, timer) = match event {
                    Queued::Timer { id, node, pid, .. } => {
                        (Queued::Message { event: timers.take(id)?, node, pid }, Some(id))
                    }
                    event => (event, None),
                };
                Some(Taken { time, priority: (priority as u32) << shift, event, timer })
            });
            events.collect()
        })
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
        let queued = Queued::Message {
            event,
            node,
            pid: pid as u8,
        };
        self.schedule(delay, queued, pid)
    }

    /// Like [`add_event`](Self::add_event), for an event that may have to be cancelled:
    ///
    /// ```
    /// # use peersim_core::*;
    /// # struct Timeout;
    /// # impl Event for Timeout {
    /// #     fn java_class(&self) -> &'static str { "user.Timeout" }
    /// # }
    /// # fn heard<R: SimRng>(timeout: &mut Option<Timer>, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
    /// // a message has arrived, so the timeout starts again
    /// if let Some(timer) = timeout.take() {
    ///     sim.cancel(timer);
    /// }
    /// *timeout = Some(sim.add_timer(500, Box::new(Timeout), node, pid)?);
    /// # Ok(())
    /// # }
    /// ```
    pub fn add_timer(
        &mut self,
        delay: i64,
        event: Box<dyn Event>,
        node: NodeId,
        pid: Pid,
    ) -> SimResult<Timer> {
        if delay < 0 || pid > i8::MAX as usize || !self.is_before_end(delay) {
            self.add_event(delay, event, node, pid)?;
            return Ok(Timer::never(node, pid));
        }
        let (class, held) = (event.java_class(), event.held_while_down());
        let id = self.queue.as_mut().map_or(u64::MAX, |queue| queue.timers.add(event));
        let timer = Timer { id, node, pid: pid as u8 };
        let queued = Queued::Timer { id, node, pid: timer.pid, held };
        self.enqueue(delay, queued, pid, |_| Some(class))?;
        Ok(timer)
    }

    /// Cancels the event of a timer, which then has no effect at all: the order of the other
    /// events stays the same, and the clock does not stop at its time. False, with nothing done,
    /// if the event has been delivered, discarded or cancelled before, or if it was due at or past
    /// the end time. A timer that is due while its node is down is discarded then, or can still be
    /// cancelled if it is [held](Event::held_while_down).
    ///
    /// This takes constant time. The queue keeps a few bytes for the event until its time.
    pub fn cancel(&mut self, timer: Timer) -> bool {
        let queued = self.queue.as_mut().and_then(|queue| queue.timers.take(timer.id));
        if queued.is_some() {
            return true;
        }
        // in time windows the protocol has it
        let column = self.protocols.get_mut(timer.pid.into());
        column.is_ok_and(|column| column.cancel_timer(timer.node, timer.id))
    }

    /// How many events the protocols have processed in this experiment: the messages, timers and
    /// cycles in event-driven runs. Events that were discarded because their node was down or
    /// that were cancelled do not count, and neither do controls. One that is
    /// [held](Event::held_while_down) counts when it is delivered. A message that a transport has
    /// lost does not count, and one that it has duplicated counts once for each copy that arrives.
    /// [`traffic`](Self::traffic) has what was sent. In cycle-driven runs it is 0.
    /// The control `peersim.edsim.EventCounter` prints these numbers.
    pub fn events_processed(&self) -> u64 {
        self.processed.iter().sum()
    }

    /// The part of [`events_processed`](Self::events_processed) of the protocol `pid`.
    pub fn events_processed_by(&self, pid: Pid) -> u64 {
        self.processed.get(pid).copied().unwrap_or(0)
    }

    #[inline]
    pub(crate) fn count_events(&mut self, pid: Pid, n: u64) {
        let last = self.processed.len() - 1;
        self.processed[pid & last] += n;
    }

    /// Whether an event after `delay` happens before the end time.
    #[inline]
    fn is_before_end(&self, delay: i64) -> bool {
        // under the cycle-driven engine `EDSimulator.endtime` is 0 and there is no heap
        let endtime = self.queue.as_ref().map_or(0, |q| q.endtime);
        endtime.wrapping_sub(self.state.clock.time()) > delay
    }

    /// `pid` is the target of `queued`, which cannot hold one that is too large.
    pub(crate) fn schedule(
        &mut self,
        delay: i64,
        queued: Queued<R>,
        pid: Pid,
    ) -> SimResult<()> {
        if delay < 0 {
            return Err(SimError::illegal_argument(format!(
                "Protocol {} is trying to add event {} with a negative delay: {delay}",
                self.protocols.names.get(pid).map_or("?", String::as_str),
                queued.java_class()
            )));
        }
        if pid > i8::MAX as usize {
            return Err(SimError::illegal_argument(
                "This version does not support more than 127 protocols",
            ));
        }
        if self.is_before_end(delay) {
            self.enqueue(delay, queued, pid, |queued| Some(queued.java_class()))?;
        }
        Ok(())
    }

    #[inline(always)]
    fn enqueue(
        &mut self,
        delay: i64,
        queued: Queued<R>,
        pid: Pid,
        class: impl FnOnce(&Queued<R>) -> Option<&'static str>,
    ) -> SimResult<()> {
        let queue = self.queue.as_mut().ok_or_else(|| {
            SimError::null_pointer(
                "Cannot invoke \"peersim.edsim.PriorityQ.add(long, Object, peersim.core.Node, byte)\" because \"peersim.edsim.EDSimulator.heap\" is null",
            )
        })?;
        let time = self.state.clock.time().wrapping_add(delay);
        let tracer = self.rng.tracer();
        if tracer.enabled() {
            let id = queued.target().map(|(node, _)| self.network.id(node));
            if let Some(class) = class(&queued) {
                tracer.event_added(time, id, pid as i32, class);
            }
        }
        // before the overflow check, as in `Heap::add`
        let priority = i64::from(self.rng.next_int_bound(1 << queue.priorities.bits));
        queue
            .heap
            .add_with_priority(time, queued, priority | queue.priorities.events)
            .map_err(heap_error)
    }

    /// `EDSimulator.addControlEvent`.
    pub(crate) fn schedule_control(&mut self, time: i64, order: usize) -> SimResult<()> {
        let Some(queue) = self.queue.as_mut() else {
            return Ok(());
        };
        if time >= queue.endtime {
            return Ok(());
        }
        let queued = Queued::Control(order);
        self.rng
            .tracer()
            .event_added(time, None, 0, queued.java_class());
        queue
            .heap
            .add_with_priority(time, queued, order as i64 | queue.priorities.controls)
            .map_err(heap_error)
    }

    /// `heap.removeFirst()`, with the checkpoint the tracing queue takes.
    pub(crate) fn next_event(&mut self) -> Option<(i64, Queued<R>)> {
        if self.network.slots() >= PREFETCH_NODES {
            self.prefetch_event();
        }
        let queue = self.queue.as_mut()?;
        let mut first = queue.heap.remove_first();
        if let Some((_, Queued::Timer { .. })) = first {
            first = queue.first_not_cancelled(first, &self.network);
        }
        let Some(removed) = first else {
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
            let target = event.target();
            let id = target.map(|(node, _)| self.network.id(node));
            let class = self.queue.as_ref().and_then(|queue| queue.class(event)).unwrap_or_default();
            self.rng.tracer().event_removed(
                *time,
                id,
                target.map_or(0, |(_, pid)| pid as i32),
                class,
            );
        }
        Some(removed)
    }

    /// Starts loading what the next event will use. Its removal from a large queue takes long
    /// enough for that. Inlining this slows down small networks, which never call it.
    #[inline(never)]
    fn prefetch_event(&self) {
        let Some(queued) = self.queue.as_ref().and_then(|q| q.heap.first()) else {
            return;
        };
        if let Queued::Message { event, .. } = queued {
            prefetch_ref(event.as_ref());
        }
        if let Some((node, pid)) = queued.target() {
            self.network.prefetch(node);
            if let Some(Some(column)) = self.protocols.columns.get(pid) {
                column.prefetch(node);
            }
            if let (Queued::NextCycle { .. }, Some(Ok(fast))) = (queued, self.fast.get()) {
                for &link in fast.linkables(pid as i32) {
                    if let Some(Some(column)) = self.protocols.columns.get(link as usize) {
                        column.prefetch(node);
                    }
                }
            }
        }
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
        tracer.checkpoint_start(state.clock.time(), network.java_size());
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

struct NullControl;

impl<R: SimRng> Control<R> for NullControl {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if sim.is_recovering() {
            return Ok(false);
        }
        Err(SimError::null_pointer("Control is null"))
    }
}
