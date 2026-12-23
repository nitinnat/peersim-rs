//! Event-driven runs in time windows, `simulation.threads`.
//!
//! A message is due no sooner than the smallest delay of its transport after it is sent. So
//! all messages of a window that is no longer than this delay are known when it starts, and
//! its nodes cannot affect each other before it ends. Each node runs its events in the order
//! of their keys, whatever the order of the nodes. Controls run between two windows.
//!
//! One [`Shard`] runs all nodes here. It has all that a thread needs for a part of them, apart
//! from handing over the messages to the other parts at the end of a window.

use super::ed::Log;
use super::{Engine, Schedule};
use crate::error::{catch, SimError, SimResult};
use crate::local::{take_message, Local, LocalCtx, LocalProtocol};
use crate::network::{FailState, Network, NodeId};
use crate::protocol::{Cadence, Control, Delivery, Event, Linkable, Pid};
use crate::sim::{Queued, Sim, SimRng, WhileDown};
use crate::stream::{NodeRng, Position};
use peersim_javarand::RandomSource;
use peersim_kernel::prefetch::prefetch;
use peersim_trace::Tracer;
use std::collections::BTreeMap;

const PAR_THREADS: &str = "simulation.threads";
const NOT_SHARED: &str = "cannot be the linkable in time windows";

/// Whether the configuration asks for time windows. Fails if this run cannot use them.
pub(super) fn requested<R: SimRng>(sim: &mut Sim<R>, engine: Engine) -> SimResult<bool> {
    // not through `Config`, whose lookups can be logged
    if sim.config.properties().get(PAR_THREADS).is_none() {
        return Ok(false);
    }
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
    match sim.config.get_int(PAR_THREADS)? {
        1 => Ok(true),
        _ => refuse("This version runs time windows on one thread, so the value must be 1"),
    }
}

/// Runs the nodes of one protocol. Protocols do not see each other's events, only controls do.
pub trait Lane<R: SimRng> {
    /// Takes an event that a control or an initializer has scheduled.
    fn accept(&mut self, time: i64, priority: u32, event: Queued<R>, sim: &Sim<R>) -> SimResult<()>;

    /// Runs all events before `end` and returns the time of the last one. An error comes with
    /// the time of its event.
    fn run(&mut self, sim: &mut Sim<R>, end: i64) -> Result<i64, (i64, SimError)>;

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
    pub fn new(sim: &mut Sim<R>, endtime: i64) -> SimResult<Self> {
        let mut lanes = Vec::new();
        for pid in 0..sim.protocols.len() {
            let lane = sim.protocols.get(pid)?.lane(pid, sim, endtime)?;
            let column = sim.protocols.get_mut(pid)?;
            if lane.is_none() && (column.cd().is_some() || column.ed().is_some()) {
                return Err(refuse(sim, pid, "cannot run in time windows, because it is not a LocalProtocol"));
            }
            lanes.push(lane);
        }
        Ok(Windows { lanes, endtime })
    }

    pub fn run(
        mut self,
        sim: &mut Sim<R>,
        controls: &mut [(Box<dyn Control<R>>, Schedule)],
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
            self.run_until(sim, control.unwrap_or(self.endtime))?;
            let Some(time) = control else {
                log.report(sim.time());
                eprintln!("EDSimulator: queue is empty, quitting at time {}", sim.time());
                return Ok(());
            };
            log.report(time);
            sim.state.clock.set_time(time);
            for (control, schedule) in &mut *controls {
                if schedule.next == time {
                    if control.execute(sim)? {
                        return Ok(());
                    }
                    schedule.advance()?;
                }
            }
        }
    }

    fn accept(&mut self, sim: &mut Sim<R>) -> SimResult<()> {
        for (time, priority, event) in sim.take_queue() {
            let Some((_, pid)) = event.target() else {
                continue;
            };
            let Some(Some(lane)) = self.lanes.get_mut(pid) else {
                return Err(SimError::illegal_argument(format!(
                    "Protocol {} does not implement EDProtocol; class {}",
                    sim.protocols.get(pid)?.java_class(),
                    event.java_class()
                )));
            };
            lane.accept(time, priority, event, sim)?;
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

enum What<M> {
    Cycle(Cadence, WhileDown),
    Message(M),
    Taken,
}

/// Orders the events of one node: the time, a random priority with the low half of the
/// sender's ID, and the low half of the sender's number of draws. These are the same for any
/// order of the nodes.
type Key = (i64, u64, u32);

struct Due<M> {
    time: i64,
    order: u64,
    draws: u32,
    node: NodeId,
    what: What<M>,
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
    /// Windows are `1 << shift` long.
    shift: u32,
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
    fn new(shift: u32) -> Self {
        Calendar {
            shift,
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

    #[inline]
    fn push(&mut self, due: Due<M>) {
        let window = due.time >> self.shift;
        debug_assert!(window >= self.now);
        if window < self.horizon {
            let i = window as usize % RING;
            let events = &mut self.ring[i];
            if events.capacity() == 0 {
                *events = std::mem::take(&mut self.spare);
            }
            events.push(due);
            self.filled[i / 64] |= 1 << (i % 64);
        } else {
            self.far.entry(window / RING as i64).or_default().push(due);
        }
    }

    fn recycle(&mut self, mut events: Vec<Due<M>>) {
        // or in time every buffer would be as large as the fullest window needs
        if events.capacity() <= 4 * events.len() {
            events.clear();
            self.spare = events;
        }
    }

    /// The first window in `ring` that has events.
    fn first_filled(&self) -> Option<i64> {
        let word = self.filled.iter().position(|&word| word != 0)?;
        let i = word * 64 + self.filled[word].trailing_zeros() as usize;
        Some(self.horizon - RING as i64 + i as i64)
    }

    /// Takes the events of the next window that has any before `end`, with the end of the
    /// window. No window that is taken in part goes on after `end`.
    fn next(&mut self, end: i64) -> Option<(Vec<Due<M>>, i64)> {
        let window = if !self.split.is_empty() {
            self.now
        } else if let Some(window) = self.first_filled() {
            window
        } else {
            let first = self.far.first_entry()?;
            let start = first.key() * RING as i64;
            if start << self.shift >= end {
                return None;
            }
            let events = first.remove();
            self.now = self.now.max(start);
            self.horizon = start + RING as i64;
            events.into_iter().for_each(|due| self.push(due));
            self.first_filled()?
        };
        if window << self.shift >= end {
            return None;
        }
        self.now = window;
        let i = window as usize % RING;
        let mut events = std::mem::take(&mut self.ring[i]);
        self.filled[i / 64] &= !(1 << (i % 64));
        let window_end = (window + 1) << self.shift;
        if window_end <= end {
            self.now += 1;
            events.extend(std::mem::take(&mut self.split).into_values());
            return Some((events, window_end));
        }
        for due in events.drain(..) {
            self.split.insert((due.time, self.splits), due);
            self.splits += 1;
        }
        while let Some(first) = self.split.first_entry().filter(|first| first.key().0 < end) {
            events.push(first.remove());
        }
        (!events.is_empty()).then_some((events, end))
    }

    fn events(&self) -> impl Iterator<Item = &Due<M>> {
        let near = self.ring.iter().flatten().chain(self.split.values());
        near.chain(self.far.values().flatten())
    }
}

/// What a protocol asks of its transport, with the layers of transports resolved.
#[derive(Clone, Copy)]
struct Route {
    min: i64,
    range: i64,
    /// The probability that a message is not lost.
    kept: f64,
}

impl Route {
    fn of<R: SimRng>(sim: &Sim<R>, transport: Pid) -> SimResult<Self> {
        let mut kept = 1.0;
        let mut pid = transport;
        for _ in 0..sim.protocols.len() {
            match sim.protocols.get(pid)?.delivery() {
                Some(Delivery::Uniform { min, max }) if min >= 1 => {
                    return Ok(Route {
                        min,
                        range: max - min + 1,
                        kept,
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
                    kept *= 1.0 - f64::from(loss);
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
}

/// What all nodes read during a window.
struct Shared<'a> {
    network: &'a Network,
    /// The error is for a handler that needs what the configuration lacks.
    links: Result<&'a (dyn Linkable + Sync), &'a SimError>,
    route: Result<Route, &'a SimError>,
    seed: i64,
    pid: u8,
    endtime: i64,
    /// `step` and `until` of the protocol, if it has cycles.
    schedule: Option<(i64, i64)>,
}

/// How far a window is.
struct Progress {
    /// The first event in `Shard::order` of the nodes that have not run.
    start: usize,
    /// Of the event that is running.
    key: Key,
    /// The time of the last event.
    last: i64,
    failure: Option<(Key, SimError)>,
}

impl Progress {
    #[cold]
    fn fail(&mut self, error: SimError) {
        if self.failure.as_ref().is_none_or(|(smallest, _)| self.key < *smallest) {
            self.failure = Some((self.key, error));
        }
    }
}

struct Shard<'a, P: LocalProtocol> {
    shared: Shared<'a>,
    protocol: &'a P,
    nodes: &'a mut [P::Node],
    positions: &'a mut [Position],
    calendar: &'a mut Calendar<P::Message>,
    /// The nodes of the events in a window, each with the place of the event below it.
    order: &'a mut Vec<u64>,
}

/// Fails to compile if a shard cannot run on another thread.
const _: () = {
    fn _is_send<P: LocalProtocol>(shard: Shard<'_, P>) -> impl Send + use<'_, P> {
        shard
    }
};

impl<P: LocalProtocol> Shard<'_, P> {
    fn run(mut self, end: i64) -> Result<i64, (i64, SimError)> {
        let mut last = 0;
        while let Some((mut events, window_end)) = self.calendar.next(end) {
            last = self.run_window(&mut events, window_end).map_err(|(key, error)| (key.0, error))?;
            self.calendar.recycle(events);
        }
        Ok(last)
    }

    /// Runs every node also after an error, to report the one with the smallest key.
    fn run_window(&mut self, events: &mut [Due<P::Message>], end: i64) -> Result<i64, (Key, SimError)> {
        self.order.clear();
        self.order.extend(events.iter().enumerate().map(|(i, due)| u64::from(due.node.0) << 32 | i as u64));
        self.order.sort_unstable();
        let mut progress = Progress {
            start: 0,
            key: (0, 0, 0),
            last: 0,
            failure: None,
        };
        while progress.start < self.order.len() {
            // a handler can also `throw`, which ends the loop over the nodes
            if let Err(error) = catch(|| self.run_nodes(events, end, &mut progress)) {
                progress.fail(error);
            }
        }
        progress.failure.map_or(Ok(progress.last), Err)
    }

    fn run_nodes(&mut self, events: &mut [Due<P::Message>], end: i64, progress: &mut Progress) {
        let mut soon = BTreeMap::new();
        while let Some(&first) = self.order.get(progress.start) {
            if let Some(&later) = self.order.get(progress.start + AHEAD) {
                let slot = (later >> 32) as usize;
                prefetch(self.nodes, slot);
                prefetch(self.positions, slot);
                self.shared.network.prefetch(NodeId(slot as u32));
                prefetch(events, later as u32 as usize);
            }
            let same_node = |&&event: &&u64| event >> 32 == first >> 32;
            let count = self.order[progress.start..].iter().take_while(same_node).count();
            let own = &mut self.order[progress.start..][..count];
            progress.start += count;
            if count > 1 {
                own.sort_unstable_by_key(|&event| events[event as u32 as usize].key());
            }
            let mut own = own.iter().map(|&event| event as u32 as usize).peekable();

            let node = NodeId((first >> 32) as u32);
            let slot = node.slot();
            let state = &mut self.nodes[slot];
            let mut ctx = WindowCtx {
                shared: &self.shared,
                node,
                time: 0,
                end,
                rng: NodeRng::new(self.shared.seed, self.shared.pid, self.positions[slot]),
                calendar: self.calendar,
                soon: &mut soon,
            };
            loop {
                let sooner = ctx.soon.first_key_value().map(|(&key, _)| key);
                let (key, what) = match own.next_if(|&i| sooner.is_none_or(|key| events[i].key() < key)) {
                    Some(i) => (events[i].key(), std::mem::replace(&mut events[i].what, What::Taken)),
                    None => match ctx.soon.pop_first() {
                        Some(due) => due,
                        None => break,
                    },
                };
                progress.key = key;
                progress.last = progress.last.max(key.0);
                ctx.time = key.0;
                if let Err(error) = run_event(self.protocol, state, what, &mut ctx) {
                    progress.fail(error);
                    ctx.soon.clear();
                    break;
                }
            }
            self.positions[slot] = ctx.rng.position();
        }
    }
}

#[inline]
fn run_event<P: LocalProtocol>(
    protocol: &P,
    state: &mut P::Node,
    what: What<P::Message>,
    ctx: &mut WindowCtx<'_, P::Message>,
) -> SimResult<()> {
    if ctx.node == NodeId::PROTOTYPE {
        return Ok(());
    }
    let fail_state = ctx.shared.network.fail_state(ctx.node);
    let up = fail_state == FailState::Ok;
    match what {
        What::Taken => {}
        What::Message(message) => {
            if up {
                protocol.message(state, message, ctx)?;
            }
        }
        What::Cycle(mut cadence, while_down) => {
            if fail_state == FailState::Dead {
                return Ok(());
            }
            if up || while_down.execute {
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

struct WindowCtx<'a, M> {
    shared: &'a Shared<'a>,
    node: NodeId,
    time: i64,
    /// Of the window.
    end: i64,
    rng: NodeRng,
    calendar: &'a mut Calendar<M>,
    /// Events that the node has scheduled for itself in this window.
    soon: &'a mut BTreeMap<Key, What<M>>,
}

impl<M: Event> WindowCtx<'_, M> {
    #[inline]
    fn schedule(&mut self, node: NodeId, delay: i64, what: What<M>) -> SimResult<()> {
        if delay < 0 {
            return Err(SimError::illegal_argument(format!(
                "Protocol {} is trying to add an event with a negative delay: {delay}",
                self.shared.pid
            )));
        }
        // as in `Sim::schedule`
        if self.shared.endtime - self.time <= delay {
            return Ok(());
        }
        let time = self.time + delay;
        let order = u64::from(self.rng.next_u32()) << 32;
        let Position { id, draws } = self.rng.position();
        let key = (time, order | u64::from(id as u32), draws as u32);
        if time < self.end {
            self.soon.insert(key, what);
        } else {
            self.calendar.push(Due::new(key, node, what));
        }
        Ok(())
    }
}

impl<M: Event> LocalCtx<M> for WindowCtx<'_, M> {
    type Rng = NodeRng;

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

    fn rng(&mut self) -> &mut NodeRng {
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
        let Route { min, range, kept } = self.shared.route.map_err(SimError::clone)?;
        if kept < 1.0 && self.rng.next_double() >= kept {
            return Ok(());
        }
        let delay = if range == 1 {
            min
        } else {
            min + self.rng.next_long_bound(range)
        };
        self.schedule(to, delay, What::Message(message))
    }

    fn send_self(&mut self, delay: i64, message: M) -> SimResult<()> {
        self.schedule(self.node, delay, What::Message(message))
    }
}

pub(crate) struct NodeLane<P: LocalProtocol> {
    pid: Pid,
    seed: i64,
    endtime: i64,
    /// Used only when a handler asks for a neighbor or sends a message.
    links: SimResult<Pid>,
    route: SimResult<Route>,
    calendar: Calendar<P::Message>,
    order: Vec<u64>,
    /// By slot.
    positions: Vec<Position>,
    /// `Network::created` when `positions` was up to date.
    created: i64,
    /// Events accepted from controls.
    accepted: u32,
}

impl<P: LocalProtocol> NodeLane<P> {
    pub fn new<R: SimRng>(pid: Pid, sim: &Sim<R>, endtime: i64) -> SimResult<Self> {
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
        // without messages between nodes, one window can hold the whole run
        let length = route.as_ref().map_or(endtime.max(1), |route| route.min);
        Ok(NodeLane {
            pid,
            seed: sim.rng.last_seed(),
            endtime,
            links,
            route,
            calendar: Calendar::new(length.ilog2()),
            order: Vec::new(),
            positions: Vec::new(),
            created: -1,
            accepted: 0,
        })
    }

    fn shard<'a, R: SimRng>(&'a mut self, column: &'a mut Local<P>, sim: &'a Sim<R>) -> SimResult<Shard<'a, P>> {
        self.update_positions(&sim.network);
        let links = match &self.links {
            Ok(pid) => match sim.protocols.get(*pid)?.shared_linkable() {
                Some(links) => Ok(links),
                None => return Err(refuse(sim, *pid, NOT_SHARED)),
            },
            Err(error) => Err(error),
        };
        let schedules = sim.cd_schedules.as_ref();
        Ok(Shard {
            shared: Shared {
                network: &sim.network,
                links,
                route: self.route.as_ref().copied(),
                seed: self.seed,
                pid: self.pid as u8,
                endtime: self.endtime,
                schedule: schedules.and_then(|all| all.get(self.pid)?.as_ref()).map(|s| (s.step, s.until)),
            },
            protocol: &column.protocol,
            nodes: &mut column.nodes,
            positions: &mut self.positions,
            calendar: &mut self.calendar,
            order: &mut self.order,
        })
    }

    fn update_positions(&mut self, network: &Network) {
        if self.created == network.created() {
            return;
        }
        self.created = network.created();
        self.positions.resize(network.slots(), Position { id: -1, draws: 0 });
        for (slot, position) in self.positions.iter_mut().enumerate() {
            let id = network.id(NodeId(slot as u32));
            if position.id != id {
                *position = Position { id, draws: 0 };
            }
        }
    }
}

impl<R: SimRng, P: LocalProtocol> Lane<R> for NodeLane<P> {
    fn accept(&mut self, time: i64, priority: u32, event: Queued<R>, sim: &Sim<R>) -> SimResult<()> {
        let (node, what) = match event {
            Queued::Control(_) => return Ok(()),
            Queued::NextCycle { event, node, while_down, .. } => {
                let cadence = event.cadence().ok_or_else(|| {
                    let class = event.java_class();
                    refuse(sim, self.pid, &format!("cannot use {class} in time windows"))
                })?;
                (node, What::Cycle(cadence, while_down))
            }
            Queued::Message { event, node, .. } => match take_message(event, &mut Vec::new())? {
                Some(message) => (node, What::Message(message)),
                None => return Ok(()),
            },
        };
        // no node has this sender
        let order = u64::from(priority) << 32 | u64::from(u32::MAX);
        let key = (time, order, self.accepted);
        self.accepted = self.accepted.wrapping_add(1);
        self.calendar.push(Due::new(key, node, what));
        Ok(())
    }

    fn run(&mut self, sim: &mut Sim<R>, end: i64) -> Result<i64, (i64, SimError)> {
        sim.with_column(self.pid, |column: &mut Local<P>, sim| Ok(self.shard(column, sim)?.run(end)))
            .unwrap_or_else(|error| Err((0, error)))
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        for due in self.calendar.events() {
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
    use crate::components::example::AverageED;
    use crate::sim::UntracedRng;
    use crate::{Config, Properties, Registry};
    use peersim_javarand::JavaRandom;
    use peersim_kernel::Heap;

    /// Runs the nodes in `parts` groups, one after the other from the last to the first. So
    /// messages reach the calendar in another order, as they would from threads.
    struct Parts<P: LocalProtocol> {
        lane: NodeLane<P>,
        parts: usize,
    }

    impl Lane<UntracedRng> for Parts<AverageED> {
        fn accept(
            &mut self,
            time: i64,
            priority: u32,
            event: Queued<UntracedRng>,
            sim: &Sim<UntracedRng>,
        ) -> SimResult<()> {
            self.lane.accept(time, priority, event, sim)
        }

        fn run(&mut self, sim: &mut Sim<UntracedRng>, end: i64) -> Result<i64, (i64, SimError)> {
            let parts = self.parts;
            sim.with_column(self.lane.pid, |column: &mut Local<AverageED>, sim| {
                let mut shard = self.lane.shard(column, sim)?;
                let mut last = 0;
                while let Some((mut events, window_end)) = shard.calendar.next(end) {
                    for part in (0..parts).rev() {
                        let mut own: Vec<_> = events.extract_if(.., |due| due.node.slot() % parts == part).collect();
                        own.reverse();
                        last = last.max(shard.run_window(&mut own, window_end).map_err(|(_, error)| error)?);
                    }
                }
                Ok(last)
            })
            .map_err(|error| (0, error))
        }

        fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
            Lane::<UntracedRng>::node_refs(&self.lane, visit);
        }
    }

    const CHURN: &str = "random.seed 5\nnetwork.size 200\nsimulation.endtime 3000\n\
        protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\n\
        protocol.t.mindelay 13\nprotocol.t.maxdelay 400\n\
        protocol.v example.edaggregation.AverageED\nprotocol.v.linkable l\n\
        protocol.v.transport t\nprotocol.v.step 5\n\
        init.w WireKOut\ninit.w.protocol l\ninit.w.k 5\n\
        init.x LinearDistribution\ninit.x.protocol v\ninit.x.min 1\ninit.x.max 100\n\
        init.y CDScheduler\ninit.y.protocol v\ninit.y.randstart\n\
        control.a DynamicNetwork\ncontrol.a.add -20\ncontrol.a.step 70\ncontrol.a.minsize 100\n\
        control.b DynamicNetwork\ncontrol.b.add 20\ncontrol.b.step 90\ncontrol.b.maxsize 250\n\
        control.b.init.0 RandNI\ncontrol.b.init.0.protocol l\ncontrol.b.init.0.k 5\n\
        control.b.init.1 CDScheduler\ncontrol.b.init.1.protocol v\n";

    /// The ID and value of every node at the end.
    fn run(parts: Option<usize>) -> Vec<(i64, u64)> {
        const PID: Pid = 2;
        let mut properties = Properties::new();
        properties.load_parsed(CHURN).unwrap();
        let mut sim = Sim::untraced(Config::new(properties).unwrap(), Registry::new(), Box::new(std::io::sink()));
        sim.init_common_state().unwrap();
        sim.open_queue(Heap::default(), 3000);
        cd::reset_network(&mut sim).unwrap();
        let mut windows = Windows::new(&mut sim, 3000).unwrap();
        if let Some(parts) = parts {
            let lane = NodeLane::new(PID, &sim, 3000).unwrap();
            windows.lanes[PID] = Some(Box::new(Parts { lane, parts }));
        }
        run_initializers(&mut sim).unwrap();
        let mut controls: Vec<_> = ["control.a", "control.b"]
            .map(|name| sim.scheduled_control(name, false).unwrap())
            .into();
        windows.run(&mut sim, &mut controls, &mut Log::new(3000, i64::MAX)).unwrap();
        assert!(sim.network.created() > 600);
        let values = sim.protocols.single_value(PID).unwrap();
        let nodes = sim.network.nodes().iter();
        nodes.map(|&node| (sim.network.id(node), values.value(node).to_bits())).collect()
    }

    #[test]
    fn parts_and_their_order_do_not_matter() {
        let expected = run(None);
        for parts in [1, 2, 3, 8, 1000] {
            assert_eq!(run(Some(parts)), expected, "{parts} parts");
        }
    }

    #[test]
    fn one_full_window_does_not_enlarge_all_buffers() {
        let mut calendar = Calendar::<()>::new(0);
        for now in 0..3_000 {
            for ahead in 1..100 {
                let copies = if (now + ahead) % 97 == 0 { 100 } else { 1 };
                for _ in 0..copies {
                    calendar.push(Due::new((now + ahead, 0, 0), NodeId(1), What::Message(())));
                }
            }
            if let Some((events, _)) = calendar.next(now + 1) {
                calendar.recycle(events);
            }
        }
        let events = calendar.events().count();
        let capacity: usize = calendar.ring.iter().map(Vec::capacity).sum();
        assert!(capacity < 8 * events, "{capacity} for {events}");
    }

    #[test]
    fn calendar_gives_every_event_in_its_window() {
        let mut rng = JavaRandom::new(3);
        for shift in [0, 3, 12] {
            let mut calendar = Calendar::<()>::new(shift);
            let (mut now, mut added, mut taken) = (0, 0, 0);
            for _ in 0..2_000 {
                for _ in 0..rng.next_int_bound(4) {
                    let spread = [10, 3_000, 5_000_000][rng.next_int_bound(3) as usize];
                    let time = now + rng.next_long_bound(spread);
                    calendar.push(Due::new((time, 0, added), NodeId(1), What::Message(())));
                    added += 1;
                }
                let end = now + rng.next_long_bound(20_000);
                while let Some((events, window_end)) = calendar.next(end) {
                    assert!(window_end <= end && events.iter().all(|due| (now..window_end).contains(&due.time)));
                    let window = events[0].time >> shift;
                    assert!(events.iter().all(|due| due.time >> shift == window));
                    now = window_end;
                    taken += events.len();
                    calendar.recycle(events);
                }
                now = end;
                assert!(calendar.events().all(|due| due.time >= end));
                assert_eq!(calendar.events().count() + taken, added as usize);
            }
            assert!(taken > 1_000);
        }
    }
}
