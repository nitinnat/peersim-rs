use super::record::Check;
use super::{Cluster, Command, Failover, Message, Node, Raft, MAX_SIZE};
use crate::kademlia::{int_in, positive_time};
use crate::observe;
use peersim_core::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

fn pid_of<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Pid> {
    Ok(sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid)
}

fn protocol<R: SimRng>(sim: &Sim<R>, pid: Pid) -> SimResult<&Raft> {
    Ok(sim.protocols.column::<Local<Raft>>(pid)?.protocol())
}

/// The place, node and state of each server in a cluster that is not removed.
fn servers<R: SimRng>(sim: &Sim<R>, pid: Pid, cluster: usize) -> SimResult<Vec<(u8, NodeId, &Node)>> {
    let column = sim.protocols.column::<Local<Raft>>(pid)?;
    let members = column.protocol().clusters()[cluster].members.iter().enumerate();
    let left = members.filter(|&(_, &node)| sim.network.fail_state(node) != FailState::Dead);
    Ok(left.map(|(i, &node)| (i as u8, node, column.node(node))).collect())
}

/// `RaftInit`: makes the clusters and starts the servers.
pub struct Init {
    pid: Pid,
    size: usize,
}

impl Init {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Init {
            pid: pid_of(prefix, sim)?,
            size: int_in(prefix, "size", 0, 1..=MAX_SIZE as i32, sim)? as usize,
        })
    }
}

impl<R: SimRng> Control<R> for Init {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let clusters: Vec<_> = sim.network.nodes().chunks(self.size).map(Cluster::new).collect();
        for (cluster, members) in sim.network.nodes().to_vec().chunks(self.size).enumerate() {
            for (me, &node) in members.iter().enumerate() {
                let state = sim.protocols.column_mut::<Local<Raft>>(self.pid)?.node_mut(node);
                *state = Node { cluster: Some(cluster as u32), me: me as u8, reach: u64::MAX, ..Node::default() };
                sim.network.pin(node);
                sim.add_event(0, Box::new(Message::Start), node, self.pid)?;
            }
        }
        if protocol(sim, self.pid)?.clusters.set(clusters).is_err() {
            return Err(SimError::illegal_argument("RaftInit can run only once for a protocol"));
        }
        Ok(false)
    }
}

/// `RaftCommands`: the clients.
pub struct Commands {
    pid: Pid,
    count: usize,
}

impl Commands {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Commands {
            pid: pid_of(prefix, sim)?,
            count: int_in(prefix, "count", 1, 0..=i32::MAX, sim)? as usize,
        })
    }
}

impl<R: SimRng> Control<R> for Commands {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for cluster in 0..protocol(sim, self.pid)?.clusters().len() {
            for _ in 0..self.count {
                let submitted = sim.time();
                let mut results = protocol(sim, self.pid)?.results();
                let id = results.submitted;
                results.submitted += 1;
                drop(results);
                if let Some(&(_, node)) = random_up(1, cluster, None, self.pid, sim)?.first() {
                    let command = Message::Command(Command { id, submitted });
                    sim.add_event(0, Box::new(command), node, self.pid)?;
                }
            }
        }
        Ok(false)
    }
}

/// `count` random servers of a cluster that are up, `first` among them.
fn random_up<R: SimRng>(
    count: usize,
    cluster: usize,
    first: Option<u8>,
    pid: Pid,
    sim: &mut Sim<R>,
) -> SimResult<Vec<(u8, NodeId)>> {
    let mut up: Vec<_> = servers(sim, pid, cluster)?
        .into_iter()
        .filter(|&(_, node, _)| sim.network.is_up(node))
        .map(|(server, node, _)| (server, node))
        .collect();
    let count = count.min(up.len());
    for i in 0..count {
        let first = first.filter(|_| i == 0).and_then(|first| up.iter().position(|&(server, _)| server == first));
        let chosen = first.unwrap_or_else(|| i + sim.rng.next_int_bound((up.len() - i) as i32) as usize);
        up.swap(i, chosen);
    }
    up.truncate(count);
    Ok(up)
}

/// The leader of the latest term among the servers of a cluster that are up.
fn leader<R: SimRng>(sim: &Sim<R>, pid: Pid, cluster: usize) -> SimResult<Option<(u8, NodeId)>> {
    let servers = servers(sim, pid, cluster)?.into_iter();
    let leaders = servers.filter(|&(_, node, state)| sim.network.is_up(node) && state.is_leader());
    Ok(leaders.max_by_key(|(.., state)| state.term).map(|(server, node, _)| (server, node)))
}

enum Kind {
    Crash { servers: usize, uneven: bool },
    Partition,
}

enum Action {
    Crash { cluster: usize, servers: Vec<(u8, NodeId)> },
    Restart(NodeId),
    Heal { cluster: usize },
}

/// `RaftCrash` and `RaftPartition`. It sets its own schedule, because a fault ends at a time of
/// its own.
pub struct Faults {
    pid: Pid,
    kind: Kind,
    leader: bool,
    share: f64,
    min_time: i64,
    max_time: i64,
    /// The configured times.
    starts: Box<dyn FnMut() -> i64>,
    /// The next of them. Negative if there is none.
    start: i64,
    /// By time and a number that makes the key unique.
    pending: BTreeMap<(i64, u64), Action>,
    added: u64,
    /// When the control has to run next. Negative for never.
    next: Rc<Cell<i64>>,
}

impl Faults {
    fn new<R: SimRng>(prefix: &str, kind: Kind, sim: &Sim<R>) -> SimResult<Self> {
        let min_time = positive_time(&format!("{prefix}.mintime"), sim)?;
        let max = format!("{prefix}.maxtime");
        let max_time = sim.config.get_long_or(&max, min_time)?;
        if max_time < min_time {
            return Err(SimError::illegal_parameter(max, "cannot be smaller than mintime"));
        }
        let target = format!("{prefix}.target");
        let leader = match sim.config.get_string_or(&target, "leader").as_str() {
            "leader" => true,
            "any" => false,
            _ => return Err(SimError::illegal_parameter(target, "must be leader or any")),
        };
        let share = format!("{prefix}.share");
        let probability = sim.config.get_double_or(&share, 1.0)?;
        if !(0.0..=1.0).contains(&probability) {
            return Err(SimError::illegal_parameter(share, "must be from 0 to 1"));
        }
        let mut scheduler = sim.scheduler(prefix, false)?;
        let mut starts: Box<dyn FnMut() -> i64> = Box::new(move || scheduler.get_next());
        let start = starts();
        Ok(Faults {
            pid: pid_of(prefix, sim)?,
            kind,
            leader,
            share: probability,
            min_time,
            max_time,
            starts,
            start,
            pending: BTreeMap::new(),
            added: 0,
            next: Rc::new(Cell::new(start)),
        })
    }

    pub fn crash<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let servers = int_in(prefix, "servers", 1, 1..=MAX_SIZE as i32, sim)? as usize;
        let uneven = sim.config.contains(&format!("{prefix}.uneven"));
        let faults = Self::new(prefix, Kind::Crash { servers, uneven }, sim)?;
        if uneven && !faults.leader {
            return Err(SimError::illegal_parameter(format!("{prefix}.uneven"), "needs target leader"));
        }
        Ok(faults)
    }

    pub fn partition<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Self::new(prefix, Kind::Partition, sim)
    }

    fn later(&mut self, time: i64, action: Action) {
        self.pending.insert((time, self.added), action);
        self.added += 1;
    }

    /// When a fault that starts now ends.
    fn end<R: SimRng>(&self, sim: &mut Sim<R>) -> i64 {
        let random = sim.rng.next_long_bound(self.max_time - self.min_time + 1);
        sim.time().saturating_add(self.min_time + random)
    }

    fn strike<R: SimRng>(&mut self, cluster: usize, sim: &mut Sim<R>) -> SimResult<()> {
        let leader = leader(sim, self.pid, cluster)?;
        if self.leader && leader.is_none() {
            return Ok(());
        }
        let leader = leader.filter(|_| self.leader);
        match self.kind {
            Kind::Crash { servers, uneven } => {
                let servers = random_up(servers, cluster, leader.map(|(server, _)| server), self.pid, sim)?;
                let mut time = sim.time();
                if let Some((_, node)) = leader.filter(|_| uneven) {
                    sim.add_event(0, Box::new(Message::LastBroadcast), node, self.pid)?;
                    let heartbeat = protocol(sim, self.pid)?.heartbeat;
                    time += 1 + sim.rng.next_long_bound(heartbeat);
                }
                self.later(time, Action::Crash { cluster, servers });
                Ok(())
            }
            Kind::Partition => self.cut(cluster, leader, sim),
        }
    }

    fn cut<R: SimRng>(&mut self, cluster: usize, leader: Option<(u8, NodeId)>, sim: &mut Sim<R>) -> SimResult<()> {
        let servers = servers(sim, self.pid, cluster)?;
        if servers.iter().any(|(.., state)| state.reach != u64::MAX) {
            return Ok(());
        }
        let members: Vec<_> = servers.iter().map(|&(server, node, _)| (server, node)).collect();
        let side = match leader {
            Some((server, _)) => 1 << server,
            None => sim.rng.next_long() as u64,
        };
        let side_of = |server: u8| if side >> server & 1 == 1 { side } else { !side };
        for &(server, node) in &members {
            sim.protocols.column_mut::<Local<Raft>>(self.pid)?.node_mut(node).reach = side_of(server);
        }
        let cluster_state = &protocol(sim, self.pid)?.clusters()[cluster];
        let majority = cluster_state.members.len() / 2 + 1;
        let up = members.iter().filter(|&&(_, node)| sim.network.is_up(node));
        let mut record = cluster_state.record();
        for &(server, _) in &members {
            if up.clone().filter(|&&(other, _)| side_of(server) >> other & 1 == 1).count() < majority {
                record.lost(server, sim.time(), true);
            }
        }
        drop(record);
        let end = self.end(sim);
        self.later(end, Action::Heal { cluster });
        Ok(())
    }

    fn act<R: SimRng>(&mut self, action: Action, sim: &mut Sim<R>) -> SimResult<()> {
        match action {
            Action::Crash { cluster, servers } => {
                for (server, node) in servers {
                    if !sim.network.is_up(node) {
                        continue;
                    }
                    sim.network.set_up(node, false)?;
                    let time = sim.time();
                    let column = sim.protocols.column_mut::<Local<Raft>>(self.pid)?;
                    column.node_mut(node).crash();
                    if !column.protocol().follows("storage") {
                        column.node_mut(node).voted = None;
                    }
                    column.protocol().clusters()[cluster].record().lost(server, time, true);
                    let end = self.end(sim);
                    self.later(end, Action::Restart(node));
                }
            }
            Action::Restart(node) => {
                if sim.network.fail_state(node) == FailState::Down {
                    sim.network.set_up(node, true)?;
                    sim.add_event(0, Box::new(Message::Start), node, self.pid)?;
                }
            }
            Action::Heal { cluster } => {
                let members: Vec<_> = servers(sim, self.pid, cluster)?.iter().map(|&(_, node, _)| node).collect();
                for node in members {
                    sim.protocols.column_mut::<Local<Raft>>(self.pid)?.node_mut(node).reach = u64::MAX;
                }
                if let Some((server, _)) = leader(sim, self.pid, cluster)? {
                    protocol(sim, self.pid)?.clusters()[cluster].record().regained(server);
                }
            }
        }
        Ok(())
    }
}

impl<R: SimRng> Control<R> for Faults {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let now = sim.time();
        if (0..=now).contains(&self.start) {
            self.start = (self.starts)();
            for cluster in 0..protocol(sim, self.pid)?.clusters().len() {
                if sim.rng.next_double() < self.share {
                    self.strike(cluster, sim)?;
                }
            }
        }
        while let Some(first) = self.pending.first_entry().filter(|first| first.key().0 <= now) {
            let action = first.remove();
            self.act(action, sim)?;
        }
        let pending = self.pending.first_key_value().map(|(&(time, _), _)| time);
        let start = Some(self.start).filter(|&start| start >= 0);
        self.next.set(pending.into_iter().chain(start).min().unwrap_or(-1));
        Ok(false)
    }

    fn schedule(&mut self) -> Option<Box<dyn Iterator<Item = i64>>> {
        let next = Rc::clone(&self.next);
        Some(Box::new(std::iter::from_fn(move || Some(next.get()).filter(|&time| time >= 0))))
    }
}

/// Sorted values with how often each occurs.
#[derive(Default)]
struct Distribution {
    values: BTreeMap<i64, u64>,
}

impl Distribution {
    fn count(&self) -> u64 {
        self.values.values().sum()
    }

    fn mean(&self) -> Value {
        let sum: i128 = self.values.iter().map(|(&value, &count)| i128::from(value) * i128::from(count)).sum();
        Value::from(sum as f64 / self.count() as f64)
    }

    /// The value that the share `p` is not larger than.
    fn percentile(&self, p: f64) -> Value {
        let rank = (p * self.count() as f64).ceil() as u64;
        let mut seen = 0;
        let mut values = self.values.iter();
        let found = values.find(|(_, &count)| {
            seen += count;
            seen >= rank
        });
        found.map_or(f64::NAN.into(), |(&value, _)| value.into())
    }
}

fn mean(values: impl Iterator<Item = u32>, count: usize) -> Value {
    Value::from(values.map(f64::from).sum::<f64>() / count as f64)
}

/// `RaftObserver`: the time without a leader.
pub struct Observer {
    prefix: String,
    pid: Pid,
    /// The number of this observer.
    observer: usize,
}

impl Observer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let pid = pid_of(prefix, sim)?;
        let observer = protocol(sim, pid)?.results().failovers.observe();
        Ok(Observer { prefix: prefix.to_string(), pid, observer })
    }
}

impl<R: SimRng> Control<R> for Observer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let raft = protocol(sim, self.pid)?;
        let leaderless = raft.clusters().iter().filter(|cluster| !cluster.record().has_leader()).count();
        let new = raft.results().failovers.read(self.observer);
        let failovers: Vec<Failover> = new.iter().copied().filter(|failover| failover.fault).collect();
        let mut downtimes = Distribution::default();
        for failover in &failovers {
            *downtimes.values.entry(failover.downtime).or_default() += 1;
        }
        let columns = [
            ("failovers", failovers.len().into()),
            ("downtime", downtimes.mean()),
            ("downtime_median", downtimes.percentile(0.5)),
            ("downtime_p95", downtimes.percentile(0.95)),
            ("downtime_max", downtimes.percentile(1.0)),
            ("elections", mean(failovers.iter().map(|failover| failover.elections), failovers.len())),
            ("terms", mean(failovers.iter().map(|failover| failover.terms), failovers.len())),
            ("other", (new.len() - failovers.len()).into()),
            ("leaderless", leaderless.into()),
        ];
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}

/// `RaftFailovers`: a line for each change of the leader.
pub struct Failovers {
    prefix: String,
    pid: Pid,
    /// The number of this observer.
    observer: usize,
}

impl Failovers {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let pid = pid_of(prefix, sim)?;
        let observer = protocol(sim, pid)?.results().failovers.observe();
        Ok(Failovers { prefix: prefix.to_string(), pid, observer })
    }
}

impl<R: SimRng> Control<R> for Failovers {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut new = protocol(sim, self.pid)?.results().failovers.read(self.observer);
        new.sort_by_key(|failover| (failover.start + failover.downtime, failover.cluster));
        for failover in new {
            let columns = [
                ("cluster", failover.cluster.into()),
                ("start", failover.start.into()),
                ("downtime", failover.downtime.into()),
                ("elections", failover.elections.into()),
                ("terms", failover.terms.into()),
                ("fault", i32::from(failover.fault).into()),
            ];
            observe(sim, &self.prefix, columns);
        }
        Ok(false)
    }
}

/// `RaftCommits`: how fast commands are committed.
pub struct Commits {
    prefix: String,
    pid: Pid,
    submitted: u64,
    seen: BTreeMap<i64, u64>,
}

impl Commits {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Commits { prefix: prefix.to_string(), pid: pid_of(prefix, sim)?, submitted: 0, seen: BTreeMap::new() })
    }
}

impl<R: SimRng> Control<R> for Commits {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let results = protocol(sim, self.pid)?.results();
        let submitted = results.submitted;
        let all = results.latencies.clone();
        drop(results);
        let before = |latency| self.seen.get(latency).copied().unwrap_or(0);
        let new = all.iter().map(|(latency, count)| (*latency, count - before(latency)));
        let latencies = Distribution { values: new.filter(|&(_, count)| count > 0).collect() };
        let columns = [
            ("submitted", (submitted - self.submitted).into()),
            ("committed", latencies.count().into()),
            ("latency", latencies.mean()),
            ("latency_median", latencies.percentile(0.5)),
            ("latency_p95", latencies.percentile(0.95)),
            ("latency_max", latencies.percentile(1.0)),
        ];
        self.submitted = submitted;
        self.seen = all;
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}

/// `RaftChecker`: switches the checks of the safety properties on.
pub struct Checker {
    pid: Pid,
}

impl Checker {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let pid = pid_of(prefix, sim)?;
        let clusters = protocol(sim, pid)?.clusters();
        if clusters.is_empty() && sim.network.size() > 0 {
            return Err(SimError::illegal_parameter(format!("{prefix}.protocol"), "needs a RaftInit"));
        }
        for cluster in clusters {
            cluster.record().check.get_or_insert_with(Box::<Check>::default);
        }
        Ok(Checker { pid })
    }
}

impl<R: SimRng> Control<R> for Checker {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for (i, cluster) in protocol(sim, self.pid)?.clusters().iter().enumerate() {
            let servers = servers(sim, self.pid, i)?;
            // a cluster whose servers are all gone does nothing
            let term = servers.iter().map(|(.., state)| state.term).min().unwrap_or(u32::MAX);
            let base = servers.iter().map(|(.., state)| state.log.base()).min().unwrap_or(u64::MAX - 1);
            if let Some(check) = &mut cluster.record().check {
                check.forget(term, base);
            }
        }
        Ok(false)
    }
}
