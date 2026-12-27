//! Event-driven runs in time windows, `simulation.threads`.
//!
//! A message is due no sooner than the smallest delay of its transport after it is sent. So
//! all messages of a window that is no longer than this delay are known when it starts, and
//! its nodes cannot affect each other before it ends. Each node runs its events in the order
//! of their keys, whatever the order of the nodes. Controls run between two windows.
//!
//! The nodes are split into parts, one per thread. Within a window each part takes only what is
//! its own, and at its end the parts exchange messages (see [`super::team`]). How many parts and
//! threads there are never shows in the results.

use super::ed::Log;
use super::team::{Mail, Plan, Report, Team, OVERHEAD, NEVER};
use super::{Engine, Schedule};
use crate::components::failures::DelayedFailureDetector;
use crate::components::faults::{Fate, FaultyTransport, Model, Sender};
use crate::error::{SimError, SimResult};
use crate::local::{take_message, Local, LocalCtx, LocalProtocol};
use crate::network::{FailState, Network, NodeId};
use crate::protocol::{Cadence, Control, Delivery, Event, Linkable, Pid};
use crate::sim::{Queued, Sim, SimRng, Taken, WhileDown};
use crate::stream::{Stream, Position};
use crate::timer::{Timer, TimersOfNode};
use crate::traffic::{Loss, Traffic};
use peersim_javarand::RandomSource;
use peersim_kernel::prefetch::prefetch;
use peersim_trace::Tracer;
use std::any::Any;
use std::collections::BTreeMap;
use std::fs::{self, DirEntry};
use std::ops::Range;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::process::Command;
use std::slice::from_mut;
use std::thread;

const PAR_THREADS: &str = "simulation.threads";
const NOT_SHARED: &str = "cannot be the linkable in time windows";

/// The value of `simulation.threads` that leaves the number to the simulator.
pub const AUTO: &str = "auto";

/// The most threads that `simulation.threads=auto` uses: one for each fast core, up to 8. Threads on
/// slower cores hold up the others, and beyond 8 the gain is small at best.
pub fn automatic_threads() -> usize {
    fast_cores().unwrap_or(usize::MAX).min(cores()).min(8)
}

fn cores() -> usize {
    thread::available_parallelism().map_or(1, |cores| cores.get())
}

/// `None` if the system does not tell them apart.
fn fast_cores() -> Option<usize> {
    if cfg!(target_os = "macos") {
        let sysctl = Command::new("/usr/sbin/sysctl").args(["-n", "hw.perflevel0.logicalcpu"]).output();
        return String::from_utf8(sysctl.ok()?.stdout).ok()?.trim().parse().ok();
    }
    let capacity = |entry: DirEntry| fs::read_to_string(entry.path().join("cpu_capacity")).ok()?.trim().parse().ok();
    let cpus = fs::read_dir("/sys/devices/system/cpu").ok()?.flatten();
    let capacities: Vec<u32> = cpus.filter_map(capacity).collect();
    let most = capacities.iter().max()?;
    Some(capacities.iter().filter(|&capacity| capacity == most).count())
}

/// The most threads to use, if the configuration asks for time windows. Fails if this run cannot
/// use them.
pub(super) fn requested<R: SimRng>(sim: &mut Sim<R>, engine: Engine) -> SimResult<Option<usize>> {
    // not through `Config`, whose lookups can be logged
    let Some(value) = sim.config.properties().get(PAR_THREADS) else {
        return Ok(None);
    };
    let auto = value.trim() == AUTO;
    let refuse = |reason: &str| Err(SimError::illegal_parameter(PAR_THREADS, reason));
    if sim.compat_1_0_5 {
        return refuse(
            "Time windows give other results than PeerSim 1.0.5, so they cannot run with PEERSIM_COMPAT=1.0.5",
        );
    }
    if engine == Engine::CycleDriven {
        return refuse("Only event-driven runs can use time windows");
    }
    if sim.rng.tracer().enabled() {
        return refuse("Runs in time windows cannot be traced");
    }
    if auto {
        sim.config.get_string(PAR_THREADS)?;
        return Ok(Some(automatic_threads()));
    }
    match sim.config.get_int(PAR_THREADS)? {
        // more would only wait for each other
        threads @ 1.. => Ok(Some(cores().min(threads as usize))),
        _ => refuse("The number of threads must be at least 1"),
    }
}

/// What a [`Lane`] has to know about the run.
#[derive(Clone, Copy)]
pub struct Limits {
    pub endtime: i64,
    pub threads: usize,
    /// See [`Plan`].
    pub overhead: f64,
    pub timed: bool,
}

/// Runs the nodes of one protocol. Protocols do not see each other's events, only controls do.
pub trait Lane<R: SimRng> {
    /// Takes an event that a control or an initializer has scheduled.
    fn accept(&mut self, taken: Taken<R>, sim: &mut Sim<R>) -> SimResult<()>;

    /// Runs all events before `end` and returns the time of the last one. An error comes with
    /// the time of its event.
    fn run(&mut self, sim: &mut Sim<R>, end: i64) -> Result<i64, (i64, SimError)>;

    /// Whether events that were held for a node that is up again have yet to run.
    fn has_released(&self, network: &Network) -> bool;

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId));
}

pub(super) struct Windows<R: SimRng> {
    /// By pid. `None` for a protocol without events.
    lanes: Vec<Option<Box<dyn Lane<R>>>>,
    endtime: i64,
}

fn refuse<R: SimRng>(sim: &Sim<R>, pid: Pid, reason: &str) -> SimError {
    let class = sim.protocols.get(pid).map_or("?", |column| column.java_class());
    SimError::illegal_parameter(
        PAR_THREADS,
        format!("{} ({class}) {reason}", sim.protocols.name(pid)),
    )
}

impl<R: SimRng> Windows<R> {
    pub fn new(sim: &mut Sim<R>, endtime: i64, threads: usize) -> SimResult<Self> {
        Self::with_limits(sim, Limits { endtime, threads, overhead: OVERHEAD, timed: true })
    }

    fn with_limits(sim: &mut Sim<R>, limits: Limits) -> SimResult<Self> {
        let mut lanes = Vec::new();
        for pid in 0..sim.protocols.len() {
            let lane = sim.protocols.get(pid)?.lane(pid, sim, limits)?;
            let column = sim.protocols.get_mut(pid)?;
            if lane.is_none() && (column.cd().is_some() || column.ed().is_some()) {
                return Err(refuse(sim, pid, "cannot run in time windows, because it is not a LocalProtocol"));
            }
            lanes.push(lane);
        }
        Ok(Windows { lanes, endtime: limits.endtime })
    }

    pub fn run(
        mut self,
        sim: &mut Sim<R>,
        controls: &mut [(Box<dyn Control<R>>, Schedule)],
        controls_last: bool,
        log: &mut Log,
    ) -> SimResult<()> {
        loop {
            self.accept(sim)?;
            sim.free_slots(|visit| {
                for lane in self.lanes.iter().flatten() {
                    lane.node_refs(visit);
                }
            });
            let times = controls.iter().map(|(_, schedule)| schedule.next);
            let control = times.filter(|time| (0..self.endtime).contains(time)).min();
            let end = control.map_or(self.endtime, |time| time + i64::from(controls_last));
            self.run_until(sim, end)?;
            let Some(time) = control else {
                log.report(sim.time());
                progress!("EDSimulator: queue is empty, quitting at time {}", sim.time());
                return Ok(());
            };
            log.report(time);
            sim.state.clock.set_time(time);
            for (control, schedule) in &mut *controls {
                if schedule.next == time {
                    // the controls before this one may have scheduled events without delay, or
                    // brought back nodes for which events were held
                    let released = |lane: &Box<dyn Lane<R>>| lane.has_released(&sim.network);
                    if controls_last && (sim.queue_len() > 0 || self.lanes.iter().flatten().any(released)) {
                        self.accept(sim)?;
                        self.run_until(sim, end)?;
                        sim.state.clock.set_time(time);
                    }
                    if control.execute(sim)? {
                        return Ok(());
                    }
                    schedule.advance()?;
                }
            }
        }
    }

    fn accept(&mut self, sim: &mut Sim<R>) -> SimResult<()> {
        for taken in sim.take_queue() {
            let Some((_, pid)) = taken.event.target() else {
                continue;
            };
            let Some(Some(lane)) = self.lanes.get_mut(pid) else {
                return Err(SimError::illegal_argument(format!(
                    "Protocol {} does not implement EDProtocol; class {}",
                    sim.protocols.get(pid)?.java_class(),
                    taken.event.java_class()
                )));
            };
            lane.accept(taken, sim)?;
        }
        Ok(())
    }

    fn run_until(&mut self, sim: &mut Sim<R>, end: i64) -> SimResult<()> {
        let mut last = sim.time();
        let mut failure: Option<(i64, SimError)> = None;
        for lane in self.lanes.iter_mut().flatten() {
            // only an earlier error than the one so far counts
            match lane.run(sim, failure.as_ref().map_or(end, |&(time, _)| time)) {
                Ok(time) => last = last.max(time),
                Err(earlier) => failure = Some(earlier),
            }
        }
        sim.state.clock.set_time(last);
        failure.map_or(Ok(()), |(_, error)| Err(error))
    }
}

pub(crate) enum What<M> {
    Cycle(Cadence, WhileDown),
    Message(M),
    /// The node has the message, unless the timer was cancelled.
    Timer(u64),
    Taken,
}

/// Orders the events of one node: the time, a random priority with the low half of the
/// sender's ID, and the low half of the sender's number of draws. These are the same for any
/// order of the nodes.
type Key = (i64, u64, u32);

pub(crate) struct Due<M> {
    time: i64,
    order: u64,
    draws: u32,
    node: NodeId,
    pub what: What<M>,
}

impl<M> Due<M> {
    fn new((time, order, draws): Key, node: NodeId, what: What<M>) -> Self {
        Due { time, order, draws, node, what }
    }

    fn key(&self) -> Key {
        (self.time, self.order, self.draws)
    }
}

/// Events by the window they are due in. `RING` windows in a row are a block.
struct Calendar<M> {
    /// Of a window.
    length: i64,
    /// No event is due in a window before this one.
    now: i64,
    /// The end of the block in `ring`.
    horizon: i64,
    /// By window in its block.
    ring: Vec<Vec<Due<M>>>,
    /// A bit for every window in `ring` that has events.
    filled: [u64; RING / 64],
    /// What is left of the window `now`, by time, if it has run in part. The number tells
    /// events of the same time apart.
    split: BTreeMap<(i64, usize), Due<M>>,
    splits: usize,
    /// The events of later blocks.
    far: BTreeMap<i64, Vec<Due<M>>>,
    /// The buffer of a window that has run.
    spare: Vec<Due<M>>,
}

const RING: usize = 1024;

/// How many events before its turn the state of a node is prefetched.
const AHEAD: usize = 8;

impl<M> Calendar<M> {
    fn new(length: i64) -> Self {
        Calendar {
            length,
            now: 0,
            horizon: RING as i64,
            ring: (0..RING).map(|_| Vec::new()).collect(),
            filled: [0; RING / 64],
            split: BTreeMap::new(),
            splits: 0,
            far: BTreeMap::new(),
            spare: Vec::new(),
        }
    }

    /// A calendar without events for the same windows.
    fn empty_copy(&self) -> Self {
        Calendar { now: self.now, horizon: self.horizon, ..Self::new(self.length) }
    }

    #[inline]
    fn push(&mut self, due: Due<M>) {
        let window = due.time / self.length;
        debug_assert!(window >= self.now);
        if window < self.horizon {
            let i = window as usize % RING;
            let events = &mut self.ring[i];
            if events.capacity() == 0 {
                *events = std::mem::take(&mut self.spare);
            } else if events.len() == events.capacity() {
                // in place it would grow in the memory of the thread that made it, and all
                // threads would wait for the lock of that
                let mut larger = Vec::with_capacity(2 * events.len());
                larger.append(events);
                *events = larger;
            }
            events.push(due);
            self.filled[i / 64] |= 1 << (i % 64);
        } else {
            self.far.entry(window / RING as i64).or_default().push(due);
        }
    }

    /// Goes back to the window of `time`, which may have run to its end when a control schedules an
    /// event without delay. Later windows have not run.
    fn reopen(&mut self, time: i64) {
        self.now = self.now.min(time / self.length);
    }

    fn recycle(&mut self, mut events: Vec<Due<M>>) {
        // or in time every buffer would be as large as the fullest window needs
        if events.capacity() <= 4 * events.len() {
            events.clear();
            self.spare = events;
        }
    }

    /// No event is due in a window before this one. `NEVER` if there are no events.
    fn first(&self) -> i64 {
        if !self.split.is_empty() {
            return self.now;
        }
        match self.filled.iter().position(|&word| word != 0) {
            Some(word) => {
                let i = word * 64 + self.filled[word].trailing_zeros() as usize;
                self.horizon - RING as i64 + i as i64
            }
            None => self.far.first_key_value().map_or(NEVER, |(block, _)| block * RING as i64),
        }
    }

    /// Goes on to `window`, before which no events are left.
    fn enter(&mut self, window: i64) {
        self.now = window;
        if window >= self.horizon {
            let block = window / RING as i64;
            self.horizon = (block + 1) * RING as i64;
            for due in self.far.remove(&block).unwrap_or_default() {
                self.push(due);
            }
        }
    }

    /// Takes the events of the window `now` that are due before `end`, in or after it.
    fn take(&mut self, end: i64) -> Vec<Due<M>> {
        let i = self.now as usize % RING;
        let mut events = std::mem::take(&mut self.ring[i]);
        self.filled[i / 64] &= !(1 << (i % 64));
        if (self.now + 1) * self.length <= end {
            self.now += 1;
            events.extend(std::mem::take(&mut self.split).into_values());
            return events;
        }
        for due in events.drain(..) {
            self.split.insert((due.time, self.splits), due);
            self.splits += 1;
        }
        while let Some(first) = self.split.first_entry().filter(|first| first.key().0 < end) {
            events.push(first.remove());
        }
        events
    }

    /// Removes all events.
    fn drain(&mut self) -> impl Iterator<Item = Due<M>> + '_ {
        self.filled = [0; RING / 64];
        let near = self.ring.iter_mut().flat_map(std::mem::take);
        let split = std::mem::take(&mut self.split).into_values();
        near.chain(split).chain(std::mem::take(&mut self.far).into_values().flatten())
    }

    fn events(&self) -> impl Iterator<Item = &Due<M>> {
        let near = self.ring.iter().flatten().chain(self.split.values());
        near.chain(self.far.values().flatten())
    }
}

/// What a protocol asks of its transport, with the layers of transports resolved.
struct Route {
    min: i64,
    range: i64,
    /// What a message goes through first.
    layers: Vec<Layer>,
}

enum Layer {
    /// Transports one over the other that lose messages at random. One draw decides for all of
    /// them: each has the probability that a message gets through it and those before it.
    Random(Vec<(Pid, f64)>),
    /// A [`FaultyTransport`], and its place among those of the route.
    Faulty(Pid, usize),
}

impl Route {
    fn of<R: SimRng>(sim: &Sim<R>, transport: Pid) -> SimResult<Self> {
        let mut layers = Vec::new();
        let mut faulty = 0;
        let mut pid = transport;
        for _ in 0..sim.protocols.len() {
            if let Ok(transport) = sim.protocols.column::<FaultyTransport>(pid) {
                layers.push(Layer::Faulty(pid, faulty));
                faulty += 1;
                pid = transport.over;
                continue;
            }
            match sim.protocols.get(pid)?.delivery() {
                Some(Delivery::Uniform { min, max }) if min >= 1 => {
                    return Ok(Route {
                        min,
                        range: max - min + 1,
                        layers,
                    });
                }
                Some(Delivery::Uniform { min, .. }) => {
                    return Err(refuse(
                        sim,
                        pid,
                        &format!("can deliver after a delay of {min}, but time windows need at least 1"),
                    ));
                }
                Some(Delivery::Lossy { loss, over }) => {
                    let kept = 1.0 - f64::from(loss);
                    match layers.last_mut() {
                        Some(Layer::Random(transports)) => {
                            let before = transports.last().map_or(1.0, |&(_, kept)| kept);
                            transports.push((pid, before * kept));
                        }
                        _ => layers.push(Layer::Random(vec![(pid, kept)])),
                    }
                    pid = over;
                }
                None => {
                    return Err(refuse(
                        sim,
                        pid,
                        "cannot be the transport in time windows, because its smallest delay is not known",
                    ));
                }
            }
        }
        Err(refuse(sim, transport, "is a transport over itself"))
    }

    fn faulty(&self) -> impl Iterator<Item = Pid> + '_ {
        self.layers.iter().filter_map(|layer| match layer {
            Layer::Faulty(pid, _) => Some(*pid),
            Layer::Random(_) => None,
        })
    }
}

/// A message that a transport has lost, for the hook.
struct Lost<M> {
    time: i64,
    transport: Pid,
    src: NodeId,
    dest: NodeId,
    message: M,
}

/// What all nodes read during a window.
struct Shared<'a, M> {
    network: &'a Network,
    /// The error is for a handler that needs what the configuration lacks.
    links: Result<&'a (dyn Linkable + Sync), &'a SimError>,
    detector: Result<Option<&'a DelayedFailureDetector>, &'a SimError>,
    route: Result<&'a Route, &'a SimError>,
    /// Of the [`Layer::Faulty`] of the route.
    models: Vec<&'a Model>,
    /// Whether a hook wants the lost messages.
    keep_lost: bool,
    seed: i64,
    pid: u8,
    endtime: i64,
    /// `step` and `until` of the protocol, if it has cycles.
    schedule: Option<(i64, i64)>,
    /// Of a window.
    length: i64,
    /// Windows are cut off here.
    end: i64,
    owners: &'a Owners,
    mail: &'a Mail<Due<M>>,
}

/// Which part a node belongs to.
struct Owners {
    /// By `slot >> shift`. The last part also has all later slots.
    parts: Vec<u16>,
    shift: u32,
    last: u16,
}

impl Owners {
    const BLOCKS: usize = 4096;

    /// Gives each of `parts` a range of slots with about the same number of `events`.
    fn new(parts: usize, slots: usize, events: impl Iterator<Item = NodeId>) -> Self {
        let shift = slots.div_ceil(Self::BLOCKS).next_power_of_two().ilog2();
        let mut blocks = vec![0; if parts == 1 { 0 } else { slots.div_ceil(1 << shift) }];
        if parts > 1 {
            events.for_each(|node| blocks[node.slot() >> shift] += 1);
        }
        let total = blocks.iter().sum::<usize>().max(1);
        let mut before = 0;
        let owner = |events: usize| {
            let middle = 2 * before + events;
            before += events;
            (middle * parts / (2 * total)).min(parts - 1) as u16
        };
        Owners {
            parts: blocks.into_iter().map(owner).collect(),
            shift,
            last: parts as u16 - 1,
        }
    }

    #[inline]
    fn of(&self, slot: usize) -> usize {
        self.parts.get(slot >> self.shift).copied().unwrap_or(self.last).into()
    }

    /// The end of the slots of `part`.
    fn end(&self, part: usize, slots: usize) -> usize {
        if part == usize::from(self.last) {
            return slots;
        }
        // the last block can reach beyond the slots
        (self.parts.partition_point(|&owner| usize::from(owner) <= part) << self.shift).min(slots)
    }
}

/// Why a handler ended.
enum Fault {
    Error(SimError),
    /// A defect in the handler, for which the panic goes on.
    Panic(Box<dyn Any + Send>),
}

type Failure = (Key, Fault);

/// How far a window is.
struct Progress {
    /// The first event in `Shard::order` of the nodes that have not run.
    start: usize,
    /// Of the event that is running.
    key: Key,
    /// The time of the last event.
    last: i64,
    processed: u64,
    failure: Option<Failure>,
}

impl Progress {
    #[cold]
    fn fail(&mut self, fault: Fault) {
        self.failure = first_failure(self.failure.take(), Some((self.key, fault)));
    }
}

fn first_failure(a: Option<Failure>, b: Option<Failure>) -> Option<Failure> {
    a.into_iter().chain(b).min_by_key(|&(key, _)| key)
}

/// The events of some nodes. Threads change their own parts all the time, so two of them must not
/// share a cache line.
#[repr(align(128))]
struct Part<M> {
    calendar: Calendar<M>,
    /// Messages of this window for the other parts.
    out: Vec<Vec<Due<M>>>,
    /// The first window that one of them is due in.
    out_first: i64,
    /// The slots of its nodes.
    slots: Range<usize>,
    /// The nodes of the events in a window, each with the place of the event below it.
    order: Vec<u64>,
    /// See [`NodeLane`].
    held: Vec<NodeId>,
    /// By transport, since the team started.
    traffic: Vec<Own<Traffic>>,
    lost: Vec<Lost<M>>,
}

/// Keeps what belongs to one thread off the cache lines of the others.
#[derive(Clone, Copy, Default)]
#[repr(align(128))]
struct Own<T>(T);

impl<M> Part<M> {
    fn new(calendar: Calendar<M>, parts: usize) -> Self {
        Part {
            calendar,
            out: (0..parts).map(|_| Vec::new()).collect(),
            out_first: NEVER,
            slots: 0..0,
            order: Vec::new(),
            held: Vec::new(),
            traffic: Vec::new(),
            lost: Vec::new(),
        }
    }

    #[inline]
    fn send(&mut self, due: Due<M>, owners: &Owners) {
        let slot = due.node.slot();
        if self.slots.contains(&slot) {
            self.calendar.push(due);
        } else {
            self.out_first = self.out_first.min(due.time / self.calendar.length);
            self.out[owners.of(slot)].push(due);
        }
    }
}

/// All that a thread needs to run a part.
struct Shard<'a, P: LocalProtocol> {
    index: usize,
    shared: &'a Shared<'a, P::Message>,
    protocol: &'a P,
    /// By slot, from the first one of the part.
    nodes: &'a mut [P::Node],
    positions: &'a mut [Position],
    timers: &'a mut [TimersOfNode<P::Message>],
    /// By [`Layer::Faulty`] of the route, then like `nodes`.
    senders: Vec<&'a mut [Sender]>,
    part: &'a mut Part<P::Message>,
    /// The time of the last event.
    last: i64,
    /// How many events the protocol has processed.
    processed: u64,
    failure: Option<Failure>,
}

/// Runs the windows of a team for some of its parts.
fn work<P: LocalProtocol>(shards: &mut [Shard<'_, P>], team: &Team) {
    let _guard = team.guard();
    let mut side = 0;
    let mut window = team.window();
    while let Some(now) = window {
        let mut report = Report::EMPTY;
        for shard in &mut *shards {
            shard.part.calendar.enter(now);
            shard.receive(side ^ 1);
            report.add(shard.run_window());
            shard.shared.mail.put(side, shard.index, &mut shard.part.out);
        }
        window = team.arrive(report);
        side ^= 1;
    }
    shards.iter_mut().for_each(|shard| shard.receive(side ^ 1));
}

impl<P: LocalProtocol> Shard<'_, P> {
    fn receive(&mut self, side: usize) {
        let calendar = &mut self.part.calendar;
        self.shared.mail.take(side, self.index, |due| calendar.push(due));
    }

    /// Runs every node also after an error, to report the one with the smallest key.
    fn run_window(&mut self) -> Report {
        let window_end = (self.part.calendar.now + 1) * self.shared.length;
        let mut events = self.part.calendar.take(self.shared.end);
        self.part.out_first = NEVER;
        let count = events.len();
        if count > 0 {
            self.run_events(&mut events, window_end.min(self.shared.end));
            self.part.calendar.recycle(events);
        }
        Report {
            next: self.part.calendar.first().min(self.part.out_first),
            events: count,
            most: count,
            failed: self.failure.is_some(),
        }
    }

    fn run_events(&mut self, events: &mut [Due<P::Message>], end: i64) {
        let mut order = std::mem::take(&mut self.part.order);
        order.clear();
        order.extend(events.iter().enumerate().map(|(i, due)| u64::from(due.node.0) << 32 | i as u64));
        order.sort_unstable();
        let mut progress = Progress {
            start: 0,
            key: (0, 0, 0),
            last: self.last,
            processed: 0,
            failure: None,
        };
        while progress.start < order.len() {
            // a handler can also `throw`, which ends the loop over the nodes
            let run = || self.run_nodes(&mut order, events, end, &mut progress);
            if let Err(panic) = catch_unwind(AssertUnwindSafe(run)) {
                progress.fail(SimError::of_panic(panic).map_or_else(Fault::Panic, Fault::Error));
            }
        }
        self.part.order = order;
        self.last = progress.last;
        self.processed += progress.processed;
        self.failure = progress.failure;
    }

    fn run_nodes(
        &mut self,
        order: &mut [u64],
        events: &mut [Due<P::Message>],
        end: i64,
        progress: &mut Progress,
    ) {
        let base = self.part.slots.start;
        let mut soon = BTreeMap::new();
        while let Some(&first) = order.get(progress.start) {
            if let Some(&later) = order.get(progress.start + AHEAD) {
                let slot = (later >> 32) as usize;
                prefetch(self.nodes, slot - base);
                prefetch(self.positions, slot - base);
                self.shared.network.prefetch(NodeId(slot as u32));
                prefetch(events, later as u32 as usize);
            }
            let same_node = |&&event: &&u64| event >> 32 == first >> 32;
            let count = order[progress.start..].iter().take_while(same_node).count();
            let own = &mut order[progress.start..][..count];
            progress.start += count;
            if count > 1 {
                own.sort_unstable_by_key(|&event| events[event as u32 as usize].key());
            }
            let mut own = own.iter().map(|&event| event as u32 as usize).peekable();

            let node = NodeId((first >> 32) as u32);
            let slot = node.slot() - base;
            let state = &mut self.nodes[slot];
            let mut ctx = WindowCtx {
                shared: self.shared,
                node,
                time: 0,
                end,
                processed: 0,
                rng: Stream::new(self.shared.seed, self.shared.pid, self.positions[slot]),
                senders: &mut self.senders,
                part: self.part,
                timers: &mut self.timers[slot],
                soon: &mut soon,
            };
            loop {
                let sooner = ctx.soon.first_key_value().map(|(&key, _)| key);
                let (key, mut what) = match own.next_if(|&i| sooner.is_none_or(|key| events[i].key() < key)) {
                    Some(i) => (events[i].key(), std::mem::replace(&mut events[i].what, What::Taken)),
                    None => match ctx.soon.pop_first() {
                        Some(due) => due,
                        None => break,
                    },
                };
                if let What::Timer(id) = what {
                    let Some(timers) = ctx.timers.as_mut() else {
                        continue;
                    };
                    let is_down = self.shared.network.fail_state(node) == FailState::Down;
                    // one that is held stays a timer, so that it can still be cancelled
                    if !is_down || !timers.get(id).is_some_and(Event::held_while_down) {
                        match timers.take(id) {
                            Some(message) => what = What::Message(message),
                            None => continue,
                        }
                    }
                }
                progress.key = key;
                progress.last = progress.last.max(key.0);
                ctx.time = key.0;
                if let Err(error) = run_event(self.protocol, state, key, what, &mut ctx) {
                    progress.fail(Fault::Error(error));
                    ctx.soon.clear();
                    break;
                }
            }
            progress.processed += ctx.processed;
            self.positions[slot] = ctx.rng.position();
        }
    }
}

#[inline]
fn run_event<P: LocalProtocol>(
    protocol: &P,
    state: &mut P::Node,
    key: Key,
    what: What<P::Message>,
    ctx: &mut WindowCtx<'_, '_, P::Message>,
) -> SimResult<()> {
    if ctx.node == NodeId::PROTOTYPE {
        return Ok(());
    }
    let fail_state = ctx.shared.network.fail_state(ctx.node);
    let up = fail_state == FailState::Ok;
    match what {
        What::Taken => {}
        // `run_nodes` turns the others into their messages
        What::Timer(_) => ctx.hold(key, what),
        What::Message(message) => {
            if up {
                ctx.processed += 1;
                protocol.message(state, message, ctx)?;
            } else if fail_state == FailState::Down && message.held_while_down() {
                ctx.hold(key, What::Message(message));
            }
        }
        What::Cycle(mut cadence, while_down) => {
            if fail_state == FailState::Dead {
                return Ok(());
            }
            if up || while_down.execute {
                ctx.processed += 1;
                protocol.cycle(state, ctx)?;
            }
            if let (Some((step, until)), true) = (ctx.shared.schedule, up || while_down.reschedule) {
                let delay = cadence.next_delay(step, ctx.time, &mut ctx.rng);
                if ctx.time.wrapping_add(delay) < until {
                    ctx.schedule(ctx.node, delay, What::Cycle(cadence, while_down))?;
                }
            }
        }
    }
    Ok(())
}

struct WindowCtx<'a, 's, M> {
    shared: &'a Shared<'a, M>,
    node: NodeId,
    time: i64,
    /// Of the window.
    end: i64,
    processed: u64,
    rng: Stream,
    senders: &'a mut [&'s mut [Sender]],
    part: &'a mut Part<M>,
    timers: &'a mut TimersOfNode<M>,
    /// Events that the node has scheduled for itself in this window.
    soon: &'a mut BTreeMap<Key, What<M>>,
}

impl<M: Event> WindowCtx<'_, '_, M> {
    /// As in [`Sim`].
    #[inline]
    fn is_before_end(&self, delay: i64) -> bool {
        self.shared.endtime - self.time > delay
    }

    /// Keeps an event until the node is up.
    #[cold]
    fn hold(&mut self, key: Key, what: What<M>) {
        let held = &mut self.timers.get_or_insert_default().held;
        if held.is_empty() {
            self.part.held.push(self.node);
        }
        held.push(Due::new(key, self.node, what));
    }

    #[inline]
    fn deliver(&mut self, route: &Route, to: NodeId, message: M) -> SimResult<()> {
        let delay = if route.range == 1 {
            route.min
        } else {
            route.min + self.rng.next_long_bound(route.range)
        };
        self.schedule(to, delay, What::Message(message))
    }

    /// Sends `message` through `layers`, the last ones of `route`.
    fn pass(&mut self, route: &Route, layers: &[Layer], to: NodeId, message: M) -> SimResult<()> {
        let Some((layer, below)) = layers.split_first() else {
            return self.deliver(route, to, message);
        };
        let size = message.size();
        match layer {
            Layer::Random(transports) => {
                if let Some(transport) = self.lost_at(transports, size) {
                    self.lose(transport, to, message);
                    return Ok(());
                }
            }
            &Layer::Faulty(transport, i) => {
                let network = self.shared.network;
                let sender = &mut self.senders[i][self.node.slot() - self.part.slots.start];
                let fate = self.shared.models[i].fate(
                    sender,
                    self.shared.pid.into(),
                    network.id(self.node),
                    network.id(to),
                );
                self.part.traffic[transport].0.sent.add(size);
                match fate {
                    Fate::Lost => {
                        self.lose(transport, to, message);
                        return Ok(());
                    }
                    Fate::Once => {}
                    Fate::Twice => {
                        let event: &dyn Event = &message;
                        let copy = event.duplicate()?.downcast::<M>()?;
                        self.part.traffic[transport].0.duplicated.add(size);
                        self.pass(route, below, to, message)?;
                        return self.pass(route, below, to, *copy);
                    }
                }
            }
        }
        self.pass(route, below, to, message)
    }

    /// Counts a message in the transports that it reaches, and returns the one that loses it.
    #[inline]
    fn lost_at(&mut self, transports: &[(Pid, f64)], size: u64) -> Option<Pid> {
        let kept = transports.last().map_or(1.0, |&(_, kept)| kept);
        let draw = if kept < 1.0 { self.rng.next_double() } else { 0.0 };
        for &(transport, kept) in transports {
            self.part.traffic[transport].0.sent.add(size);
            if draw >= kept {
                return Some(transport);
            }
        }
        None
    }

    fn lose(&mut self, transport: Pid, dest: NodeId, message: M) {
        self.part.traffic[transport].0.lost.add(message.size());
        if self.shared.keep_lost {
            let (time, src) = (self.time, self.node);
            self.part.lost.push(Lost { time, transport, src, dest, message });
        }
    }

    #[inline]
    fn schedule(&mut self, node: NodeId, delay: i64, what: What<M>) -> SimResult<()> {
        if delay < 0 {
            return Err(SimError::illegal_argument(format!(
                "Protocol {} is trying to add an event with a negative delay: {delay}",
                self.shared.pid
            )));
        }
        if !self.is_before_end(delay) {
            return Ok(());
        }
        let time = self.time + delay;
        let order = u64::from(self.rng.next_u32()) << 32;
        let Position { id, draws } = self.rng.position();
        let key = (time, order | u64::from(id as u32), draws as u32);
        if time < self.end {
            debug_assert!(node == self.node, "a message is due before the window ends");
            self.soon.insert(key, what);
        } else {
            self.part.send(Due::new(key, node, what), self.shared.owners);
        }
        Ok(())
    }
}

impl<M: Event> LocalCtx<M> for WindowCtx<'_, '_, M> {
    type Rng = Stream;

    fn time(&self) -> i64 {
        self.time
    }

    fn node(&self) -> NodeId {
        self.node
    }

    #[inline]
    fn network(&self) -> &Network {
        self.shared.network
    }

    fn rng(&mut self) -> &mut Stream {
        &mut self.rng
    }

    fn degree(&self) -> SimResult<usize> {
        Ok(self.shared.links.map_err(SimError::clone)?.degree(self.node, self.shared.network))
    }

    fn neighbor(&self, i: usize) -> SimResult<NodeId> {
        Ok(self.shared.links.map_err(SimError::clone)?.neighbor(self.node, i, self.shared.network))
    }

    #[inline]
    fn random_neighbor(&mut self) -> SimResult<Option<NodeId>> {
        let links = self.shared.links.map_err(SimError::clone)?;
        let degree = links.degree(self.node, self.shared.network);
        if degree == 0 {
            return Ok(None);
        }
        let i = self.rng.next_int_bound(degree as i32) as usize;
        Ok(Some(links.neighbor(self.node, i, self.shared.network)))
    }

    #[inline]
    fn send(&mut self, to: NodeId, message: M) -> SimResult<()> {
        let route = self.shared.route.map_err(SimError::clone)?;
        match &route.layers[..] {
            [] => {}
            // the usual case, without the cost of a call
            [Layer::Random(transports)] => {
                if let Some(transport) = self.lost_at(transports, message.size()) {
                    self.lose(transport, to, message);
                    return Ok(());
                }
            }
            layers => return self.pass(route, layers, to, message),
        }
        self.deliver(route, to, message)
    }

    fn send_self(&mut self, delay: i64, message: M) -> SimResult<()> {
        self.schedule(self.node, delay, What::Message(message))
    }

    fn suspects(&self, peer: NodeId) -> SimResult<bool> {
        let network = self.shared.network;
        Ok(match self.shared.detector.map_err(SimError::clone)? {
            Some(detector) => detector.suspects(self.node, peer, self.time, network),
            None => !network.is_up(peer),
        })
    }

    fn set_timer(&mut self, delay: i64, message: M) -> SimResult<Timer> {
        if delay < 0 || !self.is_before_end(delay) {
            self.send_self(delay, message)?;
            return Ok(Timer::never(self.node, self.shared.pid.into()));
        }
        let id = self.timers.get_or_insert_default().add(message);
        self.schedule(self.node, delay, What::Timer(id))?;
        Ok(Timer { id, node: self.node, pid: self.shared.pid })
    }

    fn cancel(&mut self, timer: Timer) -> bool {
        (timer.node, timer.pid) == (self.node, self.shared.pid)
            && self.timers.as_mut().and_then(|timers| timers.take(timer.id)).is_some()
    }
}

pub(crate) struct NodeLane<P: LocalProtocol> {
    pid: Pid,
    seed: i64,
    endtime: i64,
    /// Used only when a handler asks for a neighbor or sends a message.
    links: SimResult<Pid>,
    route: SimResult<Route>,
    length: i64,
    parts: Vec<Part<P::Message>>,
    owners: Owners,
    mail: Mail<Due<P::Message>>,
    plan: Plan,
    /// By slot.
    positions: Vec<Position>,
    /// By [`Layer::Faulty`] of the route, then by slot. Only here while the lane runs.
    senders: Vec<Vec<Sender>>,
    /// Since the lane started to run.
    traffic: Vec<Traffic>,
    lost: Vec<Lost<P::Message>>,
    /// `Network::created` when `positions` was up to date.
    created: i64,
    /// Events accepted from controls.
    accepted: u32,
    /// The nodes that were down when an event came that waits for them. `NodeTimers` has the events.
    held: Vec<NodeId>,
    /// How many events the protocol has processed since [`Sim`] was told.
    processed: u64,
}

impl<P: LocalProtocol> NodeLane<P> {
    pub fn new<R: SimRng>(pid: Pid, sim: &Sim<R>, limits: Limits) -> SimResult<Self> {
        let links = sim.linkable_pid(pid);
        if let Ok(links) = links {
            if sim.protocols.get(links)?.shared_linkable().is_none() {
                return Err(refuse(sim, links, NOT_SHARED));
            }
        }
        let route = match sim.transport_pid(pid) {
            Ok(transport) => Ok(Route::of(sim, transport)?),
            Err(error) => Err(error),
        };
        let faulty = route.as_ref().map_or(0, |route| route.faulty().count());
        // without messages between nodes, one window can hold the whole run
        let length = route.as_ref().map_or(limits.endtime.max(1), |route| route.min);
        Ok(NodeLane {
            pid,
            seed: sim.rng.last_seed(),
            endtime: limits.endtime,
            links,
            route,
            length,
            parts: vec![Part::new(Calendar::new(length), 1)],
            owners: Owners::new(1, 0, std::iter::empty()),
            mail: Mail::new(1),
            plan: Plan::new(limits.threads, limits.overhead, limits.timed),
            positions: Vec::new(),
            senders: vec![Vec::new(); faulty],
            traffic: vec![Traffic::default(); sim.protocols.len()],
            lost: Vec::new(),
            created: -1,
            accepted: 0,
            held: Vec::new(),
            processed: 0,
        })
    }

    /// Lets the events go that were held for nodes that are up again.
    fn release(&mut self, timers: &mut [TimersOfNode<P::Message>], now: i64, network: &Network) {
        for node in self.held.extract_if(.., |&mut node| network.fail_state(node) != FailState::Down) {
            // a dead node has none left
            let held = timers[node.slot()].as_mut().map(|timers| std::mem::take(&mut timers.held));
            let calendar = &mut self.parts[self.owners.of(node.slot())].calendar;
            calendar.reopen(now);
            for due in held.unwrap_or_default() {
                calendar.push(Due { time: now, ..due });
            }
        }
    }

    /// Runs all events before `end` and returns the time of the last one.
    fn run_until<R: SimRng>(
        &mut self,
        column: &mut Local<P>,
        sim: &Sim<R>,
        end: i64,
    ) -> SimResult<Result<i64, (i64, SimError)>> {
        self.update_nodes(&sim.network, &mut column.timers);
        self.release(&mut column.timers, sim.time(), &sim.network);
        let last_window = (end - 1).div_euclid(self.length);
        let mut last = 0;
        loop {
            let first = self.parts.iter().map(|part| part.calendar.first()).min().unwrap_or(NEVER);
            if first > last_window {
                return Ok(Ok(last));
            }
            if self.plan.is_empty() {
                let events = self.parts.iter().flat_map(|part| part.calendar.events());
                let events = events.filter(|due| due.time / self.length == first).count();
                // there will be more, because most events send messages
                self.plan.add(first, 2 * events, 2 * events);
            }
            let (threaded, parts) = self.plan.choose(first, last_window);
            if parts != self.plan.parts || self.plan.unbalanced() {
                self.split(parts, sim.network.slots());
            }
            let team = Team::new(if threaded { parts } else { 1 }, first, last_window, self.plan.clone());
            let (time, failure) = self.run_team(column, sim, end, &team, threaded)?;
            last = last.max(time);
            match failure {
                Some((key, Fault::Error(error))) => return Ok(Err((key.0, error))),
                Some((_, Fault::Panic(panic))) => resume_unwind(panic),
                None => {}
            }
            let ended;
            (self.plan, ended) = team.into_plan();
            if ended {
                return Ok(Ok(last));
            }
        }
    }

    /// Splits the nodes by the events that are due.
    fn split(&mut self, parts: usize, slots: usize) {
        let events = || self.parts.iter().flat_map(|part| part.calendar.events());
        let pending = events().count();
        self.owners = Owners::new(parts, slots, events().map(|due| due.node));
        let mut calendar = self.parts[0].calendar.empty_copy();
        // only some parts may have gone back to an earlier window
        calendar.now = self.parts.iter().map(|part| part.calendar.now).min().unwrap_or(0);
        let new = |_| Part::new(calendar.empty_copy(), parts);
        let mut split: Vec<Part<_>> = (0..parts).map(new).collect();
        for part in &mut self.parts {
            for due in part.calendar.drain() {
                split[self.owners.of(due.node.slot())].calendar.push(due);
            }
        }
        self.parts = split;
        self.mail = Mail::new(parts);
        self.plan.split(parts, pending);
    }

    /// Runs windows until the team stops. Returns the time of the last event and the failure
    /// with the smallest key.
    fn run_team<R: SimRng>(
        &mut self,
        column: &mut Local<P>,
        sim: &Sim<R>,
        end: i64,
        team: &Team,
        threaded: bool,
    ) -> SimResult<(i64, Option<Failure>)> {
        let links = match &self.links {
            Ok(pid) => match sim.protocols.get(*pid)?.shared_linkable() {
                Some(links) => Ok(links),
                None => return Err(refuse(sim, *pid, NOT_SHARED)),
            },
            Err(error) => Err(error),
        };
        let faulty = self.route.iter().flat_map(Route::faulty);
        let models = faulty.map(|pid| Ok(&sim.protocols.column::<FaultyTransport>(pid)?.model));
        let schedules = sim.cd_schedules.as_ref();
        let detector = sim.detector(self.pid);
        let shared = Shared {
            network: &sim.network,
            links,
            detector: detector.as_ref().copied(),
            route: self.route.as_ref(),
            models: models.collect::<SimResult<_>>()?,
            keep_lost: sim.loss_hook.is_some(),
            seed: self.seed,
            pid: self.pid as u8,
            endtime: self.endtime,
            schedule: schedules.and_then(|all| all.get(self.pid)?.as_ref()).map(|s| (s.step, s.until)),
            length: self.length,
            end,
            owners: &self.owners,
            mail: &self.mail,
        };
        let slots = sim.network.slots();
        let mut nodes = &mut column.nodes[..];
        let mut positions = &mut self.positions[..];
        let mut timers = &mut column.timers[..];
        let mut senders: Vec<_> = self.senders.iter_mut().map(|senders| &mut senders[..]).collect();
        let mut start = 0;
        let mut shards = Vec::with_capacity(self.parts.len());
        for (index, part) in self.parts.iter_mut().enumerate() {
            part.traffic.resize(self.traffic.len(), Own::default());
            part.slots = start..self.owners.end(index, slots).max(start);
            start = part.slots.end;
            let (own_nodes, own_positions, own_timers);
            (own_nodes, nodes) = nodes.split_at_mut(part.slots.len());
            (own_positions, positions) = positions.split_at_mut(part.slots.len());
            (own_timers, timers) = timers.split_at_mut(part.slots.len());
            shards.push(Shard {
                index,
                shared: &shared,
                protocol: &column.protocol,
                nodes: own_nodes,
                positions: own_positions,
                timers: own_timers,
                senders: senders.iter_mut().filter_map(|rest| rest.split_off_mut(..part.slots.len())).collect(),
                part,
                last: 0,
                processed: 0,
                failure: None,
            });
        }
        if threaded {
            run_threads(&mut shards, team)?;
        } else {
            work(&mut shards, team);
        }
        self.processed += shards.iter().map(|shard| shard.processed).sum::<u64>();
        let ended = shards.into_iter().fold((0, None), |(last, failure), shard| {
            (last.max(shard.last), first_failure(failure, shard.failure))
        });
        for part in &mut self.parts {
            self.held.append(&mut part.held);
            for (total, Own(traffic)) in self.traffic.iter_mut().zip(part.traffic.drain(..)) {
                total.merge(traffic);
            }
            self.lost.append(&mut part.lost);
        }
        Ok(ended)
    }

    /// Gets the senders from the transports, or gives them back.
    fn swap_senders<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<()> {
        for (pid, senders) in self.route.iter().flat_map(Route::faulty).zip(&mut self.senders) {
            let transport = sim.protocols.column_mut::<FaultyTransport>(pid)?;
            std::mem::swap(transport.senders(self.pid), senders);
        }
        Ok(())
    }

    fn report_traffic<R: SimRng>(&mut self, sim: &mut Sim<R>) {
        for (total, traffic) in sim.protocols.traffic.iter_mut().zip(&mut self.traffic) {
            let traffic = std::mem::take(traffic);
            if let Some(total) = total {
                total.merge(traffic);
            }
        }
        // the losses of one node are in order already
        self.lost.sort_by_key(|lost| (lost.time, sim.network.id(lost.src)));
        if let Some(hook) = &mut sim.loss_hook {
            for Lost { time, transport, src, dest, message } in self.lost.drain(..) {
                let (pid, network) = (self.pid, &sim.network);
                hook(&Loss { time, transport, src, dest, pid, event: &message, network });
            }
        }
    }

    /// Starts what belongs to a node anew where a slot has a new one.
    fn update_nodes(&mut self, network: &Network, timers: &mut Vec<TimersOfNode<P::Message>>) {
        if self.created == network.created() {
            return;
        }
        self.created = network.created();
        self.positions.resize(network.slots(), Position { id: -1, draws: 0 });
        timers.resize_with(network.slots(), || None);
        for (slot, (position, timers)) in self.positions.iter_mut().zip(timers).enumerate() {
            let id = network.id(NodeId(slot as u32));
            if position.id != id {
                *position = Position { id, draws: 0 };
                if let Some(timers) = timers {
                    timers.clear();
                }
            }
        }
    }
}

/// One thread for each shard, this one included.
fn run_threads<P: LocalProtocol>(shards: &mut [Shard<'_, P>], team: &Team) -> SimResult<()> {
    let Some((own, others)) = shards.split_first_mut() else {
        return Ok(());
    };
    thread::scope(|scope| {
        for shard in others {
            // as much stack as the main thread usually has
            let builder = thread::Builder::new().stack_size(8 << 20);
            if let Err(error) = builder.spawn_scoped(scope, || work(from_mut(shard), team)) {
                team.abandon();
                return Err(SimError::runtime(format!("{PAR_THREADS}: cannot start a thread: {error}")));
            }
        }
        work(from_mut(own), team);
        Ok(())
    })
}

impl<R: SimRng, P: LocalProtocol> Lane<R> for NodeLane<P> {
    fn accept(&mut self, taken: Taken<R>, sim: &mut Sim<R>) -> SimResult<()> {
        let Taken { time, priority, event, timer } = taken;
        let (node, what) = match event {
            Queued::Control(_) | Queued::Timer { .. } => return Ok(()),
            Queued::NextCycle { event, node, while_down, .. } => {
                let cadence = event.cadence().ok_or_else(|| {
                    let class = event.java_class();
                    refuse(sim, self.pid, &format!("cannot use {class} in time windows"))
                })?;
                (node, What::Cycle(cadence, while_down))
            }
            Queued::Message { event, node, .. } => match take_message(event, &mut Vec::new())? {
                None => return Ok(()),
                Some(message) => match timer {
                    None => (node, What::Message(message)),
                    Some(id) => {
                        let column = sim.protocols.column_mut::<Local<P>>(self.pid)?;
                        self.update_nodes(&sim.network, &mut column.timers);
                        column.timers[node.slot()].get_or_insert_default().insert(id, message);
                        (node, What::Timer(id))
                    }
                },
            },
        };
        // no node has this sender
        let order = u64::from(priority) << 32 | u64::from(u32::MAX);
        let key = (time, order, self.accepted);
        self.accepted = self.accepted.wrapping_add(1);
        let calendar = &mut self.parts[self.owners.of(node.slot())].calendar;
        calendar.reopen(time);
        calendar.push(Due::new(key, node, what));
        Ok(())
    }

    fn run(&mut self, sim: &mut Sim<R>, end: i64) -> Result<i64, (i64, SimError)> {
        let mut run = |sim: &mut Sim<R>| {
            self.swap_senders(sim)?;
            let slots = sim.network.slots();
            self.senders.iter_mut().for_each(|senders| senders.resize(slots, Sender::NEW));
            let ended = sim.with_column(self.pid, |column: &mut Local<P>, sim| self.run_until(column, sim, end))?;
            self.swap_senders(sim)?;
            self.report_traffic(sim);
            sim.count_events(self.pid, std::mem::take(&mut self.processed));
            Ok(ended)
        };
        run(sim).unwrap_or_else(|error| Err((0, error)))
    }

    fn has_released(&self, network: &Network) -> bool {
        self.held.iter().any(|&node| network.is_up(node))
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        self.held.iter().copied().for_each(&mut *visit);
        for due in self.parts.iter().flat_map(|part| part.calendar.events()) {
            visit(due.node);
            if let What::Message(message) = &due.what {
                message.node_refs(visit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{cd, run_initializers};
    use crate::sim::Priorities;
    use crate::{Config, Properties, Registry};
    use peersim_javarand::JavaRandom;
    use peersim_kernel::Heap;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Hello {
        value: u64,
        /// Who gets the answer.
        sender: Option<NodeId>,
    }

    impl Event for Hello {
        fn java_class(&self) -> &'static str {
            "user.Hello"
        }

        fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
            self.sender.into_iter().for_each(visit);
        }

        /// Some timers and some messages.
        fn held_while_down(&self) -> bool {
            self.value % 5 < 2
        }

        fn size(&self) -> u64 {
            self.value % 10
        }

        fn clone_event(&self) -> Option<Box<dyn Event>> {
            Some(Box::new(self.clone()))
        }
    }

    /// The state of a node depends on the order of all that it does. Fails now and then from a time
    /// on.
    struct Rough {
        fails: String,
        from: i64,
    }

    fn mix(state: &mut u64, value: u64) {
        *state = (*state ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23);
    }

    impl LocalProtocol for Rough {
        /// With the last timer, which may have fired, or belong to the node this one is a copy of.
        type Node = (u64, Option<Timer>);
        type Message = Hello;
        const CYCLES: bool = true;

        fn java_class(&self) -> &'static str {
            "user.Rough"
        }

        fn cycle(&self, (state, timer): &mut (u64, Option<Timer>), ctx: &mut impl LocalCtx<Hello>) -> SimResult<()> {
            mix(state, ctx.time() as u64);
            if ctx.rng().next_int_bound(3) > 0 {
                let delay = ctx.rng().next_long_bound(300);
                let sender = timer.map(|timer| timer.node);
                *timer = Some(ctx.set_timer(delay, Hello { value: 1, sender })?);
            }
            let sender = Some(ctx.node());
            match ctx.random_neighbor()? {
                Some(peer) => ctx.send(peer, Hello { value: *state, sender }),
                None => Ok(()),
            }
        }

        fn message(&self, (state, timer): &mut (u64, Option<Timer>), message: Hello, ctx: &mut impl LocalCtx<Hello>) -> SimResult<()> {
            mix(state, ctx.time() as u64);
            mix(state, message.value);
            if message.value % 3 == 0 {
                mix(state, timer.is_some_and(|timer| ctx.cancel(timer)).into());
            }
            if self.fails != "never" && ctx.time() >= self.from && ctx.rng().next_int_bound(20) == 0 {
                let place = format!("node {} at {}", ctx.network().id(ctx.node()), ctx.time());
                match self.fails.as_str() {
                    "throws" => crate::throw(SimError::runtime(place)),
                    "panics" => resume_unwind(Box::new(place)),
                    _ => return Err(SimError::runtime(place)),
                }
            }
            if let Some(sender) = message.sender {
                ctx.send(sender, Hello { value: *state, sender: None })?;
                let delay = ctx.rng().next_long_bound(40);
                ctx.send_self(delay, Hello { value: 0, sender: None })?;
            }
            Ok(())
        }

        fn on_down(&self, (state, timer): &mut (u64, Option<Timer>), ctx: &mut impl LocalCtx<Hello>) -> SimResult<()> {
            mix(state, ctx.time() as u64);
            if *state % 4 == 0 {
                mix(state, timer.is_some_and(|timer| ctx.cancel(timer)).into());
            }
            match ctx.random_neighbor()? {
                Some(peer) => ctx.send(peer, Hello { value: *state, sender: None }),
                None => Ok(()),
            }
        }

        fn on_up(&self, (state, timer): &mut (u64, Option<Timer>), ctx: &mut impl LocalCtx<Hello>) -> SimResult<()> {
            mix(state, ctx.rng().next_long() as u64);
            if *state % 2 == 0 {
                mix(state, timer.is_some_and(|timer| ctx.cancel(timer)).into());
            }
            *timer = Some(ctx.set_timer((*state % 4) as i64, Hello { value: *state % 7, sender: None })?);
            Ok(())
        }

        fn on_death(&self, node: &mut (u64, Option<Timer>), ctx: &mut impl LocalCtx<Hello>) -> SimResult<()> {
            self.on_down(node, ctx)
        }
    }

    struct Stop(bool);

    impl<R: SimRng> Control<R> for Stop {
        fn execute(&mut self, _: &mut Sim<R>) -> SimResult<bool> {
            Ok(self.0)
        }
    }

    /// Sends to some nodes without delay, sets a timer and cancels the one of another node.
    struct Poke;

    impl<R: SimRng> Control<R> for Poke {
        fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
            let pid = sim.config.lookup_pid("v")? as Pid;
            for _ in 0..3 {
                let [a, b, c] = [0; 3].map(|_| sim.network.get(sim.rng.next_int_bound(sim.network.size() as i32) as usize));
                sim.add_event(0, Box::new(Hello { value: 2, sender: Some(b) }), a, pid)?;
                let delay = sim.rng.next_long_bound(100);
                let timer = sim.add_timer(delay, Box::new(Hello { value: 4, sender: Some(a) }), b, pid)?;
                let nodes = sim.protocols.column_mut::<Local<Rough>>(pid)?;
                nodes.node_mut(b).1 = Some(timer);
                if let Some(timer) = nodes.node(c).1 {
                    let cancelled = sim.cancel(timer);
                    assert!(!sim.cancel(timer));
                    let state = &mut sim.protocols.column_mut::<Local<Rough>>(pid)?.node_mut(c).0;
                    mix(state, cancelled.into());
                }
            }
            Ok(false)
        }
    }

    #[derive(Debug, PartialEq)]
    struct Outcome {
        /// The message of a panic is an error too here.
        result: Result<(), String>,
        time: i64,
        /// The ID and state of every node.
        nodes: Vec<(i64, u64)>,
        created: i64,
        slots: usize,
        processed: u64,
        traffic: Vec<Option<Traffic>>,
        /// Time, transport, sender and value of every lost message.
        lost: Vec<(i64, Pid, NodeId, u64)>,
    }

    fn run(config: &str, threads: usize, overhead: f64) -> Outcome {
        let mut registry = Registry::new();
        registry.protocol("user.Rough", |prefix, sim| {
            let fails = sim.config.get_string(&format!("{prefix}.fails"))?;
            let from = sim.config.get_long(&format!("{prefix}.from"))?;
            Ok(Box::new(Local::new(Rough { fails, from }, (0, None))))
        });
        registry.control("user.Poke", |_, _| Ok(Box::new(Poke)));
        registry.control("user.Stop", |_, _| Ok(Box::new(Stop(true))));
        registry.control("user.Nothing", |_, _| Ok(Box::new(Stop(false))));
        let mut properties = Properties::new();
        properties.load_parsed(config).unwrap();
        let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
        sim.reuse_slots = true;
        sim.init_common_state().unwrap();
        let endtime = sim.config.get_long("simulation.endtime").unwrap();
        sim.open_queue(Heap::default(), Priorities::new(8, None), endtime);
        cd::reset_network(&mut sim).unwrap();
        let windows = Windows::with_limits(&mut sim, Limits { endtime, threads, overhead, timed: false }).unwrap();
        run_initializers(&mut sim).unwrap();
        let names = sim.config.get_names("control").unwrap();
        let mut controls: Vec<_> = names.iter().map(|name| sim.scheduled_control(name, false).unwrap()).collect();
        let mut log = Log::new(endtime, i64::MAX);
        let lost = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lost);
        sim.on_loss(move |loss| {
            let value = loss.event.downcast_ref::<Hello>().unwrap().value;
            sink.borrow_mut().push((loss.time, loss.transport, loss.src, value));
        });
        let last = sim.config.contains("last");
        let run = || windows.run(&mut sim, &mut controls, last, &mut log);
        let result = match catch_unwind(AssertUnwindSafe(run)) {
            Ok(result) => result.map_err(|error| error.message()),
            Err(panic) => Err(format!("panic: {}", panic.downcast::<String>().unwrap())),
        };
        // what the nodes of a failed run did after the first error is of no interest
        let column = sim.protocols.column::<Local<Rough>>(sim.config.lookup_pid("v").unwrap() as Pid).unwrap();
        let nodes = sim.network.nodes().iter().map(|&node| (sim.network.id(node), column.node(node).0));
        Outcome {
            nodes: if result.is_ok() { nodes.collect() } else { Vec::new() },
            traffic: if result.is_ok() { sim.protocols.traffic.clone() } else { Vec::new() },
            lost: if result.is_ok() { lost.take() } else { Vec::new() },
            result,
            time: sim.time(),
            created: sim.network.created(),
            slots: sim.network.slots(),
            processed: sim.events_processed(),
        }
    }

    fn random_config(rng: &mut JavaRandom) -> String {
        let mut below = |n: i32| rng.next_int_bound(n);
        let scale = below(3) as usize;
        let size = [3, 40, 400][scale] + below(100);
        let endtime = 200 + below(1_500);
        let mindelay = if below(2) == 0 { 1 + below(2) } else { 1 + below(60) };
        let mut config = format!(
            "random.seed {}\nnetwork.size {size}\nsimulation.endtime {endtime}\n\
             protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\n\
             protocol.t.mindelay {mindelay}\nprotocol.t.maxdelay {}\n\
             protocol.u UnreliableTransport\nprotocol.u.transport t\nprotocol.u.drop 0.{}\n\
             protocol.v user.Rough\nprotocol.v.linkable l\nprotocol.v.transport {}\nprotocol.v.step {}\n\
             init.w WireKOut\ninit.w.protocol l\ninit.w.k 2\n\
             init.y CDScheduler\ninit.y.protocol v\n",
            below(1_000_000),
            mindelay + below(200),
            below(5),
            ["t", "u"][below(2) as usize],
            5 + below(200),
        );
        if below(3) > 0 {
            config += "init.y.randstart\n";
        }
        if below(3) == 0 {
            config += "init.y.nextcycle RandNextCycle\n";
        }
        if below(2) == 0 {
            let many = 1 + size / if below(2) == 0 { 40 } else { 4 };
            config += &format!(
                "control.a DynamicNetwork\ncontrol.a.add -{many}\ncontrol.a.step {}\ncontrol.a.minsize 3\n\
                 control.b DynamicNetwork\ncontrol.b.add {many}\ncontrol.b.step {}\ncontrol.b.maxsize {}\n\
                 control.b.init.0 RandNI\ncontrol.b.init.0.protocol l\ncontrol.b.init.0.k 2\n\
                 control.b.init.1 CDScheduler\ncontrol.b.init.1.protocol v\n",
                5 + below(50),
                5 + below(50),
                2 * size,
            );
        }
        if below(3) == 0 {
            config += &format!("control.c user.Nothing\ncontrol.c.step {}\n", 1 + below(100));
        }
        if below(3) == 0 {
            let step = 20 + below(100);
            config += &format!(
                "control.dd RandomOutages\ncontrol.dd.step {step}\ncontrol.dd.uptime {}\ncontrol.dd.downtime {}\n",
                step + below(500),
                step + below(200),
            );
        }
        for name in ["e", "f"] {
            if below(2) == 0 {
                config += &format!("control.{name} user.Poke\ncontrol.{name}.step {}\n", 20 + below(100));
            }
        }
        if below(2) == 0 {
            config += "last\n";
        }
        if below(4) == 0 {
            config += &format!("control.d user.Stop\ncontrol.d.at {}\n", below(endtime));
        }
        let fails = ["never", "never", "returns", "throws", "panics"][below(5) as usize];
        if below(2) == 0 {
            let (over, sender) = [("u", "f"), ("t", "f"), ("t", "u")][below(3) as usize];
            config += &format!(
                "protocol.f FaultyTransport\nprotocol.f.transport {over}\nprotocol.v.transport {sender}\n\
                 protocol.f.drop 0.{}\nprotocol.f.maxdrop 0.5\nprotocol.f.duplicate 0.{}\n",
                below(5),
                below(3),
            );
            if sender == "u" {
                config += "protocol.u.transport f\n";
            }
            if below(2) == 0 {
                config += &format!("protocol.f.burst.start 0.{}\nprotocol.f.burst.stop 0.3\n", 1 + below(5));
            }
        }
        config + &format!("protocol.v.fails {fails}\nprotocol.v.from {}\n", below(endtime))
    }

    /// `WINDOWS_CASES` sets how many configurations to try.
    #[test]
    fn the_number_of_threads_does_not_matter() {
        let default = if cfg!(miri) { 3 } else { 150 };
        let cases = std::env::var("WINDOWS_CASES").map_or(default, |n| n.parse().unwrap());
        let (mut failed, mut reused) = (0, 0);
        for case in 0..cases {
            let config = random_config(&mut JavaRandom::new(case));
            let expected = run(&config, 1, 0.0);
            failed += usize::from(expected.result.is_err());
            reused += usize::from((expected.slots as i64) < expected.created);
            // few events per part make the number of parts change on the way
            for (threads, overhead) in [(1, 0.0), (2, 0.0), (3, 2.0), (8, 0.0), (8, 5.0), (15, 0.0)] {
                let outcome = run(&config, threads, overhead);
                assert!(outcome == expected, "case {case}, {threads} threads, {overhead}\n{config}");
            }
        }
        assert!(cases < 100 || (failed > cases as usize / 10 && reused > 0), "{failed} {reused}");
    }

    #[test]
    fn parts_get_about_as_many_events() {
        for slots in [10, 4_096, 4_097, 100_000] {
            // the first nodes have most of them
            let events: Vec<_> = (0..20_000).map(|i| NodeId((i * i / 20_000 * slots / 20_000) as u32)).collect();
            for parts in [1, 2, 3, 15] {
                let owners = Owners::new(parts, slots, events.iter().copied());
                let mut counts = vec![0usize; parts];
                events.iter().for_each(|node| counts[owners.of(node.slot())] += 1);
                let mut start = 0;
                for part in 0..parts {
                    let end = owners.end(part, slots).max(start);
                    assert!((start..end).all(|slot| owners.of(slot) == part));
                    start = end;
                }
                assert_eq!(start, slots);
                assert_eq!(owners.of(slots + 5), parts - 1);
                if slots >= 4_096 {
                    let most = counts.iter().max().unwrap() * parts;
                    assert!(most < events.len() * 3 / 2, "{slots} slots: {counts:?}");
                }
            }
        }
    }

    #[test]
    fn any_part_can_have_the_last_nodes() {
        for slots in [4_097, 5_001, 100_001] {
            let hub = vec![NodeId(slots as u32 - 1); 100];
            for parts in [2, 3, 8] {
                let owners = Owners::new(parts, slots, (0..50).map(NodeId).chain(hub.iter().copied()));
                let ends = (0..parts).map(|part| owners.end(part, slots));
                assert!(ends.is_sorted_by(|a, b| a <= b && *b <= slots), "{slots} slots, {parts} parts");
            }
        }
    }

    #[test]
    fn one_full_window_does_not_enlarge_all_buffers() {
        let mut calendar = Calendar::<()>::new(1);
        for now in 0..3_000 {
            for ahead in 1..100 {
                let copies = if (now + ahead) % 97 == 0 { 100 } else { 1 };
                for _ in 0..copies {
                    calendar.push(Due::new((now + ahead, 0, 0), NodeId(1), What::Message(())));
                }
            }
            calendar.enter(now);
            let events = calendar.take(now + 1);
            calendar.recycle(events);
        }
        let events = calendar.events().count();
        let capacity: usize = calendar.ring.iter().map(Vec::capacity).sum();
        assert!(capacity < 8 * events, "{capacity} for {events}");
    }

    #[test]
    fn calendar_gives_every_event_in_its_window() {
        let mut rng = JavaRandom::new(3);
        for length in [1, 10, 4096] {
            let mut calendar = Calendar::<()>::new(length);
            let (mut now, mut added, mut taken) = (0, 0, 0);
            for _ in 0..2_000 {
                for _ in 0..rng.next_int_bound(4) {
                    let spread = [10, 3_000, 5_000_000][rng.next_int_bound(3) as usize];
                    let time = now + rng.next_long_bound(spread);
                    calendar.push(Due::new((time, 0, added), NodeId(1), What::Message(())));
                    added += 1;
                }
                let end = now + rng.next_long_bound(20_000);
                while calendar.first() <= (end - 1).div_euclid(length) {
                    let window = calendar.first();
                    calendar.enter(window);
                    let events = calendar.take(end);
                    let window_end = ((window + 1) * length).min(end);
                    assert!(events.iter().all(|due| (now..window_end).contains(&due.time)));
                    assert!(events.iter().all(|due| due.time / length == window));
                    now = window_end;
                    taken += events.len();
                    calendar.recycle(events);
                    if now == end {
                        break;
                    }
                }
                now = end;
                assert!(calendar.events().all(|due| due.time >= end));
                assert_eq!(calendar.events().count() + taken, added as usize);
            }
            assert!(taken > 1_000);
        }
    }
}
