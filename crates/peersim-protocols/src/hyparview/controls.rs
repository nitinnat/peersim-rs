use super::{Broadcast, HyParView, Message};
use crate::kademlia::{int_in, positive_time, random_up};
use crate::observe;
use peersim_core::*;

fn pid_of<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Pid> {
    crate::pid_of::<HyParView, R>(prefix, "HyParView", sim)
}

fn protocol<R: SimRng>(sim: &Sim<R>, pid: Pid) -> SimResult<&HyParView> {
    Ok(sim.protocols.column::<Local<HyParView>>(pid)?.protocol())
}

/// `HyParViewJoin`, for all nodes or a new one.
pub struct Join {
    pid: Pid,
    contacts: usize,
    single: bool,
    within: i64,
}

impl Join {
    pub fn all<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let within = positive_time(&format!("{prefix}.within"), sim)?;
        Ok(Join { within, ..Self::one(prefix, sim)? })
    }

    pub fn one<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let single = sim.config.contains(&format!("{prefix}.single"));
        Ok(Join {
            pid: pid_of(prefix, sim)?,
            contacts: if single { 0 } else { int_in(prefix, "contacts", 3, 1..=i32::MAX, sim)? as usize },
            single,
            within: 0,
        })
    }

    /// Lets `node` join through some of the first `known` nodes of the network.
    fn join<R: SimRng>(&self, node: NodeId, known: usize, delay: i64, sim: &mut Sim<R>) -> SimResult<()> {
        let contacts = if self.single {
            let mut nodes = sim.network.nodes()[..known].iter().copied();
            nodes.find(|&node| sim.network.is_up(node)).into_iter().collect()
        } else {
            (0..self.contacts).filter_map(|_| random_up(known, sim)).collect()
        };
        sim.add_event(delay, Box::new(Message::Start { contacts, tries: 0 }), node, self.pid)
    }
}

impl<R: SimRng> Control<R> for Join {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.size();
        for i in 0..size {
            let delay = (i128::from(self.within) * i as i128 / size as i128) as i64;
            self.join(sim.network.get(i), i, delay, sim)?;
        }
        Ok(false)
    }
}

impl<R: SimRng> NodeInitializer<R> for Join {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        self.join(node, sim.network.size(), 0, sim)
    }
}

/// `HyParViewKeepalive`: lets nodes notice that a neighbor is down without sending to it.
pub struct Keepalive {
    pid: Pid,
}

impl Keepalive {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Keepalive { pid: pid_of(prefix, sim)? })
    }
}

impl<R: SimRng> Control<R> for Keepalive {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let column = sim.protocols.column::<Local<HyParView>>(self.pid)?;
        let timeout = column.protocol().timeout;
        let mut broken = Vec::new();
        for &node in sim.network.nodes().iter().filter(|&&node| sim.network.is_up(node)) {
            let down = column.node(node).active.iter().filter(|&&peer| !sim.network.is_up(peer));
            broken.extend(down.map(|&peer| (node, peer)));
        }
        for (node, peer) in broken {
            sim.add_event(timeout, Box::new(Message::Broken { peer }), node, self.pid)?;
        }
        Ok(false)
    }
}

/// `HyParViewBroadcasts`: the workload.
pub struct Broadcasts {
    pid: Pid,
    count: usize,
    single: bool,
    /// The last one, if `single`. It is pinned.
    sender: Option<NodeId>,
}

impl Broadcasts {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Broadcasts {
            pid: pid_of(prefix, sim)?,
            count: int_in(prefix, "count", 1, 0..=i32::MAX, sim)? as usize,
            single: sim.config.contains(&format!("{prefix}.single")),
            sender: None,
        })
    }

    fn sender<R: SimRng>(&mut self, sim: &mut Sim<R>) -> Option<NodeId> {
        if let Some(sender) = self.sender.filter(|&sender| sim.network.is_up(sender)) {
            return Some(sender);
        }
        let sender = random_up(sim.network.size(), sim);
        if self.single {
            self.sender.into_iter().for_each(|old| sim.network.unpin(old));
            sender.into_iter().for_each(|new| sim.network.pin(new));
            self.sender = sender;
        }
        sender
    }
}

impl<R: SimRng> Control<R> for Broadcasts {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let start = sim.time();
        let column = sim.protocols.column_mut::<Local<HyParView>>(self.pid)?;
        let mut nodes = 0;
        for &node in sim.network.nodes() {
            if sim.network.is_up(node) {
                nodes += 1;
            } else {
                column.node_mut(node).since = start.saturating_add(1);
            }
        }
        for _ in 0..self.count {
            let Some(sender) = self.sender(sim) else {
                break;
            };
            let mut broadcasts = protocol(sim, self.pid)?.broadcasts();
            let id = broadcasts.len() as u32;
            broadcasts.push(Broadcast {
                start,
                nodes,
                reached: 0,
                last_hop: 0,
                end: start,
                payload: 0,
                control: 0,
            });
            drop(broadcasts);
            sim.add_event(0, Box::new(Message::Broadcast { id }), sender, self.pid)?;
        }
        Ok(false)
    }
}

/// `HyParViewObserver`: reliability, hops, latency and cost of the broadcasts.
pub struct Observer {
    prefix: String,
    pid: Pid,
    settle: i64,
    /// Broadcasts that it has reported.
    done: usize,
}

impl Observer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Observer {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
            settle: positive_time(&format!("{prefix}.settle"), sim)?,
            done: 0,
        })
    }
}

fn ratio(sum: f64, count: usize) -> Value {
    (sum / count as f64).into()
}

impl<R: SimRng> Control<R> for Observer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let before = sim.time() - self.settle;
        let all = protocol(sim, self.pid)?.broadcasts();
        let count = all[self.done..].partition_point(|b| b.start <= before);
        let settled = &all[self.done..][..count];
        let mean = |value: fn(&Broadcast) -> f64| ratio(settled.iter().map(value).sum(), count);
        let reliability = |b: &Broadcast| b.reached as f64 / b.nodes as f64;
        let spread: Vec<_> = settled.iter().filter(|b| b.reached > 1).collect();
        let redundancy = spread.iter().map(|b| b.payload as f64 / (b.reached - 1) as f64 - 1.0).sum();
        let columns = [
            ("broadcasts", count.into()),
            ("reliability", mean(|b| b.reached as f64 / b.nodes as f64)),
            ("worst", settled.iter().map(reliability).min_by(f64::total_cmp).unwrap_or(f64::NAN).into()),
            ("complete", mean(|b| f64::from(b.reached == b.nodes))),
            ("last_hop", mean(|b| f64::from(b.last_hop))),
            ("latency", mean(|b| (b.end - b.start) as f64)),
            ("redundancy", ratio(redundancy, spread.len())),
            ("control_messages", mean(|b| b.control as f64)),
        ];
        self.done += count;
        drop(all);
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}

/// `HyParViewOverlay`: the state of the views.
pub struct Overlay {
    prefix: String,
    pid: Pid,
}

impl Overlay {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Overlay {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
        })
    }
}

impl<R: SimRng> Control<R> for Overlay {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let column = sim.protocols.column::<Local<HyParView>>(self.pid)?;
        let is_up = |node: &&NodeId| sim.network.is_up(**node);
        let (mut nodes, mut full, mut isolated) = (0, 0, 0);
        let (mut active, mut active_up, mut mutual) = (0, 0, 0);
        let (mut passive, mut passive_up) = (0, 0);
        for node in sim.network.nodes().iter().filter(is_up) {
            let state = column.node(*node);
            let up = state.active.iter().filter(is_up).count();
            nodes += 1;
            full += usize::from(state.active.len() == column.protocol().active);
            isolated += usize::from(up == 0);
            active += state.active.len();
            active_up += up;
            let knows = |peer: &&NodeId| column.node(**peer).active.contains(node);
            mutual += state.active.iter().filter(is_up).filter(knows).count();
            passive += state.passive.len();
            passive_up += state.passive.iter().filter(is_up).count();
        }
        let share = |part: usize, all: usize| ratio(part as f64, all);
        let columns = [
            ("nodes", nodes.into()),
            ("active", share(active, nodes)),
            ("full", share(full, nodes)),
            ("isolated", isolated.into()),
            ("live", share(active_up, active)),
            ("mutual", share(mutual, active_up)),
            ("passive", share(passive, nodes)),
            ("passive_live", share(passive_up, passive)),
        ];
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}
