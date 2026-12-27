//! Crashes, downtime and their detection, which PeerSim does not have.
//!
//! The controls draw from random numbers of their own, which depend only on the seed of the
//! experiment and the name of the control. So the protocols draw the same numbers with and
//! without them. They work in both engines and in time windows, where a time is a cycle in the
//! cycle-driven engine.
//!
//! | Component | Parameters and effect |
//! | --- | --- |
//! | `MassCrash` | `fraction`, `downtime`. In each run of the control, usually one with `at`, this share of the nodes that are up crashes, rounded to a whole number. They leave for good, or are down for the time `downtime` if it is given. |
//! | `RandomDepartures` | `lifetime`. Every node leaves for good after a random time with the mean `lifetime`. |
//! | `RandomOutages` | `uptime`, `downtime`. Every node goes down after a random time with the mean `uptime` and comes back after one with the mean `downtime`, again and again. |
//! | `DelayedFailureDetector` | A protocol with `delay` and `maxdelay` (default `delay`). See below. |
//!
//! ```text
//! control.crash MassCrash
//! control.crash.at 50000
//! control.crash.fraction 0.3
//!
//! control.outages RandomOutages
//! control.outages.step 100
//! control.outages.uptime 600000
//! control.outages.downtime 30000
//! ```
//!
//! `RandomDepartures` and `RandomOutages` act only at the times of their schedule. The random
//! times are geometric: whole numbers of steps, for which every step is as likely to be the last.
//! With a step much shorter than the means, that is an exponential distribution. A mean cannot be
//! shorter than a step. The first run changes nothing. Nodes that join later are treated like the
//! others. `RandomOutages` brings back only the nodes that it took down, also those that are left
//! after `until`. `FINAL` has no effect on the controls.
//!
//! A node that leaves is removed from the network. One that is down stays in it, loses the
//! messages that arrive meanwhile, and keeps its state. [`Protocol::on_down`],
//! [`Protocol::on_up`] and [`Protocol::on_death`] tell the protocols.
//!
//! # `DelayedFailureDetector`
//!
//! It tells a node that another one is down, or has left, only some time after that happened. It
//! makes no other mistakes, and trusts a node again as soon as it is back. A protocol names it in
//! its parameter `detector` and asks with [`Sim::suspects`] or [`LocalCtx::suspects`]:
//!
//! ```text
//! protocol.fd DelayedFailureDetector
//! protocol.fd.delay 1000
//! protocol.fd.maxdelay 3000
//! protocol.gossip.detector fd
//! ```
//!
//! With `maxdelay`, each node notices each failure after a random time between the two, without
//! drawing from the random numbers of the run. The detector knows of changes made with
//! [`Sim::set_up`] and [`Sim::kill`]. A node that [`Network::set_up`] took down is suspected at
//! once.
//!
//! [`LocalCtx::suspects`]: crate::LocalCtx::suspects

use super::java_round;
use crate::engine::Engine;
use crate::error::{SimError, SimResult};
use crate::network::{FailState, Network, NodeId};
use crate::protocol::{CdProtocol, Control, Pid, Protocol};
use crate::registry::Registry;
use crate::sim::{Sim, SimRng, POST_SIMULATION};
use peersim_javarand::{JavaRandom, RandomSource};
use peersim_kernel::Scheduler;
use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

pub(super) fn register<R: SimRng>(registry: &mut Registry<R>) {
    registry.control("failures.MassCrash", |prefix, sim| Ok(Box::new(MassCrash::new(prefix, sim)?)));
    registry.control("failures.RandomDepartures", |prefix, sim| {
        Ok(Box::new(RandomDepartures::new(prefix, sim)?))
    });
    registry.control("failures.RandomOutages", |prefix, sim| {
        Ok(Box::new(RandomOutages::new(prefix, sim)?))
    });
    registry.protocol("failures.DelayedFailureDetector", |prefix, sim| {
        Ok(Box::new(DelayedFailureDetector::new(prefix, sim)?))
    });
}

/// The end of SplitMix64 (Steele et al., 2014).
fn mix(mut z: u64) -> u64 {
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

fn hash(seed: i64, values: impl IntoIterator<Item = u64>) -> u64 {
    let step = |hash: u64, value| mix(hash.wrapping_add(0x9e37_79b9_7f4a_7c15) ^ value);
    values.into_iter().fold(mix(seed as u64), step)
}

/// Random numbers for the component `prefix` only.
fn own_rng<R: SimRng>(prefix: &str, sim: &Sim<R>) -> JavaRandom {
    JavaRandom::new(hash(sim.rng.last_seed(), prefix.bytes().map(u64::from)) as i64)
}

fn time<R: SimRng>(prefix: &str, name: &str, min: i64, sim: &Sim<R>) -> SimResult<i64> {
    let name = format!("{prefix}.{name}");
    match sim.config.get_long(&name)? {
        time if time >= min => Ok(time),
        _ => Err(SimError::illegal_parameter(name, format!("must be at least {min}"))),
    }
}

/// Takes a node out of the network.
fn remove<R: SimRng>(node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
    sim.remove_node(sim.network.index(node) as usize).map(drop)
}

/// See the [module](self).
pub struct MassCrash {
    fraction: f64,
    downtime: Option<i64>,
    rng: JavaRandom,
    /// The configured times.
    starts: Box<dyn FnMut() -> i64>,
    /// The next of them. Negative if there is none.
    start: i64,
    /// Nodes that come back, with their IDs because a slot can go to another node, by time.
    down: VecDeque<(i64, Vec<(NodeId, i64)>)>,
    /// When the control has to run next. Negative for never.
    next: Rc<Cell<i64>>,
}

impl MassCrash {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let name = format!("{prefix}.fraction");
        let fraction = sim.config.get_double(&name)?;
        if !(0.0..=1.0).contains(&fraction) {
            return Err(SimError::illegal_parameter(name, "must be from 0 to 1"));
        }
        let mut scheduler = sim.scheduler(prefix, is_cycle_driven(sim))?;
        let mut starts: Box<dyn FnMut() -> i64> = Box::new(move || scheduler.get_next());
        let start = starts();
        Ok(MassCrash {
            fraction,
            downtime: match sim.config.contains(&format!("{prefix}.downtime")) {
                true => Some(time(prefix, "downtime", 1, sim)?),
                false => None,
            },
            rng: own_rng(prefix, sim),
            starts,
            start,
            down: VecDeque::new(),
            next: Rc::new(Cell::new(start)),
        })
    }

    fn crash<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<()> {
        let mut up: Vec<_> = sim.network.nodes().iter().copied().filter(|&node| sim.network.is_up(node)).collect();
        let count = java_round(self.fraction * up.len() as f64) as usize;
        for i in 0..count {
            let left = up.len() - i;
            up.swap(i, i + self.rng.next_int_bound(left as i32) as usize);
        }
        up.truncate(count);
        if let Some(downtime) = self.downtime {
            let nodes = up.iter().map(|&node| (node, sim.network.id(node))).collect();
            self.down.push_back((sim.time().saturating_add(downtime), nodes));
        }
        // a hook can have changed the later ones
        for node in up {
            match self.downtime {
                _ if !sim.network.is_up(node) => {}
                Some(_) => sim.set_up(node, false)?,
                None => remove(node, sim)?,
            }
        }
        Ok(())
    }
}

/// The times that a control sets itself while it runs. Negative for no more.
fn follow(next: &Rc<Cell<i64>>) -> Option<Box<dyn Iterator<Item = i64>>> {
    let next = Rc::clone(next);
    Some(Box::new(std::iter::from_fn(move || Some(next.get()).filter(|&time| time >= 0))))
}

fn is_cycle_driven<R: SimRng>(sim: &Sim<R>) -> bool {
    Engine::of(|name| sim.config.contains(name)) == Some(Engine::CycleDriven)
}

/// Whether the node is still the one with this ID, and down.
fn is_down<R: SimRng>(node: NodeId, id: i64, sim: &Sim<R>) -> bool {
    sim.network.id(node) == id && sim.network.fail_state(node) == FailState::Down
}

impl<R: SimRng> Control<R> for MassCrash {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if sim.state.phase == POST_SIMULATION {
            return Ok(false);
        }
        let now = sim.time();
        while self.down.front().is_some_and(|&(time, _)| time <= now) {
            let (_, nodes) = self.down.pop_front().unwrap_or_default();
            for (node, id) in nodes {
                if is_down(node, id, sim) {
                    sim.set_up(node, true)?;
                }
            }
        }
        if (0..=now).contains(&self.start) {
            self.start = (self.starts)();
            self.crash(sim)?;
        }
        let back = self.down.front().map(|&(time, _)| time);
        let start = Some(self.start).filter(|&start| start >= 0);
        self.next.set(back.into_iter().chain(start).min().unwrap_or(-1));
        Ok(false)
    }

    fn schedule(&mut self, _: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
        follow(&self.next)
    }
}

/// Random events that take a given time on average, looked at now and then.
struct Repeated {
    prefix: String,
    rng: JavaRandom,
    /// The time of the last run.
    last: Option<i64>,
}

impl Repeated {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let at = format!("{prefix}.at");
        if sim.config.contains(&at) {
            return Err(SimError::illegal_parameter(at, "has no effect, because the first run changes nothing. Set step"));
        }
        Ok(Repeated { prefix: prefix.to_string(), rng: own_rng(prefix, sim), last: None })
    }

    /// The time since the last run.
    fn elapsed(&mut self, now: i64) -> i64 {
        now - self.last.replace(now).unwrap_or(now)
    }

    /// Those of `0..count` that an event with this mean time happens to. Draws once per event, not
    /// for each of `count`.
    fn choose(&mut self, count: usize, elapsed: i64, name: &str, mean: i64) -> SimResult<Vec<usize>> {
        if elapsed > mean {
            let name = format!("{}.{name}", self.prefix);
            return Err(SimError::illegal_parameter(name, format!("must be at least the step of the control, {elapsed}")));
        }
        let mut chosen = Vec::new();
        if elapsed == 0 {
            return Ok(chosen);
        }
        let not = (-(elapsed as f64 / mean as f64)).ln_1p();
        let mut i = 0.0;
        loop {
            // how many are left out before the next one
            i += ((-self.rng.next_double()).ln_1p() / not).floor();
            if i >= count as f64 {
                return Ok(chosen);
            }
            chosen.push(i as usize);
            i += 1.0;
        }
    }
}

/// See the [module](self).
pub struct RandomDepartures {
    lifetime: i64,
    repeated: Repeated,
}

impl RandomDepartures {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(RandomDepartures { lifetime: time(prefix, "lifetime", 1, sim)?, repeated: Repeated::new(prefix, sim)? })
    }
}

impl<R: SimRng> Control<R> for RandomDepartures {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if sim.state.phase == POST_SIMULATION {
            return Ok(false);
        }
        let elapsed = self.repeated.elapsed(sim.time());
        let chosen = self.repeated.choose(sim.network.size(), elapsed, "lifetime", self.lifetime)?;
        let nodes: Vec<_> = chosen.into_iter().map(|i| sim.network.get(i)).collect();
        for node in nodes {
            if sim.network.fail_state(node) != FailState::Dead {
                remove(node, sim)?;
            }
        }
        Ok(false)
    }
}

/// See the [module](self).
pub struct RandomOutages {
    uptime: i64,
    downtime: i64,
    repeated: Repeated,
    /// The nodes it took down, with their IDs because a slot can go to another node.
    down: Vec<(NodeId, i64)>,
    scheduler: Scheduler,
    /// When the control has to run next. Negative for never.
    next: Rc<Cell<i64>>,
}

impl RandomOutages {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut scheduler = sim.scheduler(prefix, is_cycle_driven(sim))?;
        Ok(RandomOutages {
            uptime: time(prefix, "uptime", 1, sim)?,
            downtime: time(prefix, "downtime", 1, sim)?,
            repeated: Repeated::new(prefix, sim)?,
            down: Vec::new(),
            next: Rc::new(Cell::new(scheduler.get_next())),
            scheduler,
        })
    }
}

impl<R: SimRng> Control<R> for RandomOutages {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if sim.state.phase == POST_SIMULATION {
            return Ok(false);
        }
        let elapsed = self.repeated.elapsed(sim.time());
        self.down.retain(|&(node, id)| is_down(node, id, sim));
        let back = self.repeated.choose(self.down.len(), elapsed, "downtime", self.downtime)?;
        let active = self.scheduler.active(sim.time());
        let fail = match active {
            true => self.repeated.choose(sim.network.size(), elapsed, "uptime", self.uptime)?,
            false => Vec::new(),
        };
        let fail = fail.into_iter().map(|i| sim.network.get(i)).filter(|&node| sim.network.is_up(node));
        let fail: Vec<_> = fail.collect();
        // from the end, so that the positions of the others stay
        let back: Vec<_> = back.into_iter().rev().map(|i| self.down.swap_remove(i)).collect();
        for (node, id) in back {
            if is_down(node, id, sim) {
                sim.set_up(node, true)?;
            }
        }
        for node in fail {
            if sim.network.is_up(node) {
                self.down.push((node, sim.network.id(node)));
                sim.set_up(node, false)?;
            }
        }
        // it starts over if it is asked again after its end
        let next = if active { self.scheduler.get_next() } else { -1 };
        self.next.set(match next {
            time if time < 0 && !self.down.is_empty() => sim.time().saturating_add(self.scheduler.step),
            time => time,
        });
        Ok(false)
    }

    fn schedule(&mut self, _: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
        follow(&self.next)
    }
}

/// See the [module](self).
pub struct DelayedFailureDetector {
    delay: i64,
    max_delay: i64,
    seed: i64,
    /// By slot: when the node went down or left. `UP` if it did not.
    since: Vec<i64>,
}

const UP: i64 = i64::MIN;

impl DelayedFailureDetector {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let delay = time(prefix, "delay", 0, sim)?;
        let max = format!("{prefix}.maxdelay");
        let max_delay = sim.config.get_long_or(&max, delay)?;
        if max_delay < delay {
            return Err(SimError::illegal_parameter(max, "cannot be smaller than delay"));
        }
        let seed = own_rng(prefix, sim).last_seed();
        Ok(DelayedFailureDetector { delay, max_delay, seed, since: vec![UP] })
    }

    /// Whether `node` takes `peer` for down.
    pub fn suspects(&self, node: NodeId, peer: NodeId, now: i64, network: &Network) -> bool {
        let since = self.since[peer.slot()];
        if network.is_up(peer) {
            return false;
        }
        if since == UP {
            return true;
        }
        let range = (self.max_delay - self.delay) as u128 + 1;
        let random = hash(self.seed, [network.id(node), network.id(peer), since].map(|value| value as u64));
        now - since >= self.delay + (u128::from(random) * range >> 64) as i64
    }

    fn failed(&mut self, node: NodeId, now: i64) {
        let since = &mut self.since[node.slot()];
        if *since == UP {
            *since = now;
        }
    }
}

impl<R: SimRng> Protocol<R> for DelayedFailureDetector {
    fn java_class(&self) -> &'static str {
        "failures.DelayedFailureDetector"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.since.push(self.since[from.slot()]);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.since[to.slot()] = self.since[from.slot()];
    }

    fn on_down(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        self.failed(node, sim.time());
        Ok(())
    }

    fn on_up(&mut self, node: NodeId, _: Pid, _: &mut Sim<R>) -> SimResult<()> {
        self.since[node.slot()] = UP;
        Ok(())
    }

    fn on_death(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        self.failed(node, sim.time());
        Ok(())
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }
}
