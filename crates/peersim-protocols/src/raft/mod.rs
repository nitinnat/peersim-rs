//! The Raft consensus algorithm, event-driven.
//!
//! It follows D. Ongaro and J. Ousterhout, "In Search of an Understandable Consensus Algorithm"
//! (USENIX ATC 2014, extended version), and chapters 3, 9 and 10 of D. Ongaro, "Consensus:
//! Bridging Theory and Practice" (Stanford University, 2014). The servers of a cluster elect a
//! leader, which gets the commands of clients and copies them to the logs of the others. An entry
//! is committed when a majority has stored it.
//!
//! ```text
//! peersim crates/peersim-protocols/configs/raft.txt
//! peersim crates/peersim-protocols/configs/raft_faults.txt
//! ```
//!
//! The first example is the experiment on election timeouts in section 9.3 of the paper. The
//! second one checks the safety of Raft under crashes, partitions and lost messages.
//!
//! # `Raft`
//!
//! The protocol. Times are in the unit of the transport.
//!
//! | Parameter | Meaning | Default |
//! | --- | --- | --- |
//! | `transport` | Any transport | |
//! | `mintimeout`, `maxtimeout` | The range of the election timeouts, both ends included | `maxtimeout` is twice `mintimeout` |
//! | `heartbeat` | The time between two heartbeats of a leader | half of `mintimeout` |
//! | `write` | How long a server takes to write to its stable storage, before it answers | 0 |
//! | `batch` | The most entries in a message | 100 |
//!
//! It is a [`LocalProtocol`], so it also runs in time windows (`simulation.threads=1`).
//!
//! `RaftInit` is an initializer with the parameters `protocol` and `size`. It splits the network
//! into independent clusters of `size` servers, from 1 to 64, and starts them. The last cluster is
//! smaller if the network size is no multiple of `size`. Many clusters in one network give many
//! samples in one run. Nodes that are added later belong to no cluster and do nothing.
//!
//! # Load and faults
//!
//! These are controls. They act on every cluster by itself.
//!
//! | Component | Parameters and effect |
//! | --- | --- |
//! | `RaftCommands` | `protocol`, `count` (default 1). Clients send `count` commands to random servers that are up. A server that does not lead hands a command on to the leader that it knows. A command that finds no leader is lost, as clients do not try again. |
//! | `RaftCrash` | `protocol`, `mintime`, `maxtime` (default `mintime`), `target` (`leader` or `any`, default `leader`), `servers` (default 1), `share` (default 1), `uneven`. Crashes `servers` servers, which start again after a random time from `mintime` to `maxtime`. |
//! | `RaftPartition` | `protocol`, `mintime`, `maxtime`, `target`, `share`. Cuts the leader off from all others, or splits the cluster into two random sides, for a random time from `mintime` to `maxtime`. A cluster that is still split stays as it is. |
//!
//! With `target leader`, clusters without a leader are left out, and the other servers that crash
//! are random ones. `share` is the probability that a run of the control concerns a cluster.
//!
//! With `uneven` the leader crashes as in the experiment of the paper: it sends a last round of
//! heartbeats that carries a different number of new entries to each server, says nothing more,
//! and crashes at a random time within the heartbeat interval. About half of the others then
//! cannot become leader, and all timeouts start together.
//!
//! A server that crashes keeps its term, its vote and its log. It loses the rest, which includes
//! how much is committed. The same happens with any other control that uses [`Sim::set_up`], such as
//! `RandomOutages` and `MassCrash`. A node that is removed from the network is a server that never
//! comes back. For the observers, both are crashes too.
//!
//! # Measuring
//!
//! | Component | Output |
//! | --- | --- |
//! | `RaftObserver` | How long clusters were without a leader since its last run |
//! | `RaftFailovers` | One line for each time that this happened, for a distribution |
//! | `RaftCommits` | The commands that were committed since its last run |
//! | `RaftChecker` | None. Ends the run with an error when a safety property does not hold |
//!
//! All have the parameter `protocol`. The observers print their name, the time and these values,
//! separated by spaces. The names are those of the columns in a table written with `--results`.
//!
//! `RaftObserver` counts a failover when a server wins the election after a crash or the removal of
//! the leader, or after a partition that left it without a majority. The time without a leader goes
//! from the fault to the victory. If the partition ends first and the leader hears from a majority
//! again, nothing is counted.
//!
//! | Column | Value |
//! | --- | --- |
//! | `failovers` | Failovers that ended |
//! | `downtime` | Mean time without a leader |
//! | `downtime_median`, `downtime_p95`, `downtime_max` | Its median, 95th percentile and maximum |
//! | `elections` | Mean number of times that a server became a candidate |
//! | `terms` | Mean number of terms until there was a leader. More than 1 means that votes were split, or that candidates had an old log |
//! | `other` | Leaders that were replaced without a fault, because another server started an election |
//! | `leaderless` | Clusters that have no leader now |
//!
//! `RaftFailovers` prints the columns `cluster`, `start`, `downtime`, `elections`, `terms` and
//! `fault`, which is 0 for those that `RaftObserver` counts under `other`.
//!
//! `RaftCommits` prints:
//!
//! | Column | Value |
//! | --- | --- |
//! | `submitted` | Commands that clients sent |
//! | `committed` | Commands that a leader committed |
//! | `latency` | Mean time from the client's request until then |
//! | `latency_median`, `latency_p95`, `latency_max` | Its median, 95th percentile and maximum |
//!
//! `RaftChecker` keeps a history of every cluster and compares every election, every entry that a
//! server stores, commits or applies with it. The run fails at once when two servers win the same
//! term (election safety), two logs have the same entry but differ before it (log matching), a
//! leader lacks an entry that was committed in an earlier term (leader completeness), or two
//! servers apply different entries at the same index (state machine safety). In each run of the
//! control it forgets the part of the history that no server can contradict any more. The state
//! machine of a server is a hash of all commands that it has applied.
//!
//! # Differences from the paper
//!
//! - Changes of the cluster membership are left out, and so are read-only requests, and the
//!   sessions with which clients repeat a command safely.
//! - Logs are compacted without snapshots. The leader tells how far the logs of all servers agree,
//!   and every server forgets the committed entries up to there. Nobody can need them again, so
//!   there is no `InstallSnapshot`. The logs of a cluster grow while one of its servers is down.
//! - A leader has at most one message with entries under way to a server and sends what has come in
//!   since then after the answer, or with the next heartbeat. The dissertation calls the
//!   alternative pipelining.
//! - A new leader starts its term with an entry without a command, as in section 8.
//! - A server that refuses entries names the first index of the conflicting term, as in the end of
//!   section 5.3.
//! - Candidates repeat their requests after every heartbeat interval.
//! - Writes to stable storage delay the answers only, and do not wait for each other. The leader and
//!   the candidate write while the others do, as in section 10.2.1 of the dissertation. A cluster
//!   of one server has no others to hide that, so its server waits for its own write before it wins
//!   an election or commits an entry.
//! - The extensions of the dissertation against disruptive servers (Pre-Vote, and a leader that
//!   gives up when it reaches no majority) are left out.

mod controls;
mod log;
mod record;
#[cfg(test)]
mod tests;

use crate::kademlia::{int_in, positive_time};
use log::Log;
use peersim_core::*;
use record::Record;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub use controls::{Checker, Commands, Commits, Failovers, Faults, Init, Observer};
pub use log::{Command, Entry};
pub use record::Failover;

pub(crate) fn register<R: SimRng>(registry: &mut Registry<R>) {
    registry.protocol("protocols.raft.Raft", |prefix, sim| {
        Ok(Box::new(Local::new(Raft::new(prefix, sim)?, Node::default())))
    });
    registry.control("protocols.raft.RaftInit", |prefix, sim| Ok(Box::new(Init::new(prefix, sim)?)));
    registry.control("protocols.raft.RaftCommands", |prefix, sim| Ok(Box::new(Commands::new(prefix, sim)?)));
    registry.control("protocols.raft.RaftCrash", |prefix, sim| Ok(Box::new(Faults::crash(prefix, sim)?)));
    registry.control("protocols.raft.RaftPartition", |prefix, sim| Ok(Box::new(Faults::partition(prefix, sim)?)));
    registry.control("protocols.raft.RaftObserver", |prefix, sim| Ok(Box::new(Observer::new(prefix, sim)?)));
    registry.control("protocols.raft.RaftFailovers", |prefix, sim| Ok(Box::new(Failovers::new(prefix, sim)?)));
    registry.control("protocols.raft.RaftCommits", |prefix, sim| Ok(Box::new(Commits::new(prefix, sim)?)));
    registry.control("protocols.raft.RaftChecker", |prefix, sim| Ok(Box::new(Checker::new(prefix, sim)?)));
}

/// The protocol, in a [`Local`]. See the [module](self).
pub struct Raft {
    min_timeout: i64,
    max_timeout: i64,
    heartbeat: i64,
    write: i64,
    batch: usize,
    clusters: OnceLock<Vec<Cluster>>,
    results: Mutex<Results>,
    #[cfg(test)]
    broken: String,
}

pub struct Cluster {
    members: Box<[NodeId]>,
    record: Mutex<Record>,
}

/// What the observers report.
#[derive(Default)]
pub struct Results {
    pub failovers: record::Failovers,
    pub submitted: u64,
    /// How many commands were committed how long after they were submitted.
    pub latencies: BTreeMap<i64, u64>,
}

/// The state of a server.
#[derive(Clone, Default)]
pub struct Node {
    /// `None` for a node without a cluster.
    cluster: Option<u32>,
    /// The place of the server in the cluster.
    me: u8,
    /// A bit for each server that partitions let it reach.
    reach: u64,
    // on stable storage
    term: u32,
    voted: Option<u8>,
    log: Log,
    // lost in a crash
    role: Role,
    leader: Option<u8>,
    /// All entries up to here are applied as well.
    commit: u64,
    /// When there is something to do: for a leader the next heartbeat, for a candidate the next
    /// request, for a follower the next election.
    deadline: i64,
    /// The time of the only timer that counts. If it is not in the future, there is none.
    wake: i64,
}

#[derive(Clone, Default)]
enum Role {
    #[default]
    Follower,
    Candidate {
        /// A bit for each server that has voted for this one, and one for each that has answered.
        votes: u64,
        answers: u64,
        timeout: i64,
    },
    Leader {
        /// By place in the cluster. That of the leader itself is used only if it is alone.
        peers: Box<[Peer]>,
        /// It has sent its last messages before a crash.
        silent: bool,
    },
}

/// What a leader knows about another server.
#[derive(Clone)]
struct Peer {
    /// The next entry to send.
    next: u64,
    /// The log is the same up to here.
    matched: u64,
    /// The number of the last message.
    sent: u32,
    /// Whether that had entries and was not answered.
    waiting: bool,
}

#[derive(Clone)]
pub enum Message {
    /// Starts a server, for the first time or after a crash.
    Start,
    Timer,
    /// From a client.
    Command(Command),
    /// See the [module](self) on `uneven`.
    LastBroadcast,
    /// An answer that waited for the stable storage.
    Written { to: u8, rpc: Rpc },
    Rpc(Rpc),
}

#[derive(Clone)]
pub struct Rpc {
    from: u8,
    term: u32,
    body: Body,
}

#[derive(Clone)]
enum Body {
    RequestVote { last: u64, last_term: u32 },
    Vote { granted: bool },
    Append {
        number: u32,
        /// The index and term of the entry before `entries`.
        before: u64,
        before_term: u32,
        entries: Box<[Entry]>,
        commit: u64,
        /// The logs of all servers are the same up to here.
        everywhere: u64,
    },
    Appended {
        number: u32,
        /// Up to where the log is that of the leader, or else where to go on.
        matched: Result<u64, u64>,
    },
    Command(Command),
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Start => "protocols.raft.Start",
            Message::Timer => "protocols.raft.Timer",
            Message::Command(_) => "protocols.raft.Command",
            Message::LastBroadcast => "protocols.raft.LastBroadcast",
            Message::Written { .. } => "protocols.raft.Written",
            Message::Rpc(rpc) => match rpc.body {
                Body::RequestVote { .. } => "protocols.raft.RequestVote",
                Body::Vote { .. } => "protocols.raft.Vote",
                Body::Append { .. } => "protocols.raft.AppendEntries",
                Body::Appended { .. } => "protocols.raft.Appended",
                Body::Command(_) => "protocols.raft.Forward",
            },
        }
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

impl Raft {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let config = &sim.config;
        let min_timeout = positive_time(&format!("{prefix}.mintimeout"), sim)?;
        let at_least = |name: &str, default: i64, min: i64| {
            let name = format!("{prefix}.{name}");
            match config.get_long_or(&name, default)? {
                time if time >= min => Ok(time),
                _ => Err(SimError::illegal_parameter(name, format!("must be at least {min}"))),
            }
        };
        Ok(Raft {
            min_timeout,
            max_timeout: at_least("maxtimeout", min_timeout.saturating_mul(2), min_timeout)?,
            heartbeat: at_least("heartbeat", (min_timeout / 2).max(1), 1)?,
            write: at_least("write", 0, 0)?,
            batch: int_in(prefix, "batch", 100, 1..=i32::MAX, sim)? as usize,
            clusters: OnceLock::new(),
            results: Mutex::default(),
            #[cfg(test)]
            broken: config.get_string_or(&format!("{prefix}.broken"), ""),
        })
    }

    /// Whether the servers follow a rule, for the tests of the checker.
    #[inline(always)]
    fn follows(&self, _rule: &str) -> bool {
        #[cfg(test)]
        return self.broken != _rule;
        #[cfg(not(test))]
        true
    }

    pub fn results(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap()
    }

    fn clusters(&self) -> &[Cluster] {
        self.clusters.get().map_or(&[], Vec::as_slice)
    }

    fn cluster(&self, node: &Node) -> Option<&Cluster> {
        self.clusters().get(node.cluster? as usize)
    }

    fn members(&self, node: &Node) -> &[NodeId] {
        self.cluster(node).map_or(&[], |cluster| &cluster.members)
    }

    /// The places of the other servers.
    fn others(&self, node: &Node) -> impl Iterator<Item = u8> {
        let me = node.me;
        (0..self.members(node).len() as u8).filter(move |&other| other != me)
    }

    fn is_alone(&self, node: &Node) -> bool {
        self.members(node).len() == 1
    }

    fn majority(&self, node: &Node) -> u32 {
        self.members(node).len() as u32 / 2 + 1
    }

    fn record(&self, node: &Node) -> Option<MutexGuard<'_, Record>> {
        self.cluster(node).map(Cluster::record)
    }

    // ---- timers ----

    fn wake_at(&self, node: &mut Node, deadline: i64, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let now = ctx.time();
        // a node that was down can have missed it
        let deadline = deadline.max(now);
        node.deadline = deadline;
        // the timer sets itself again if the deadline is later
        if node.wake > now && node.wake <= deadline {
            return Ok(());
        }
        node.wake = deadline;
        ctx.send_self(deadline - now, Message::Timer)
    }

    fn timeout(&self, ctx: &mut impl LocalCtx<Message>) -> i64 {
        let random = ctx.rng().next_long_bound(self.max_timeout - self.min_timeout + 1);
        ctx.time().saturating_add(self.min_timeout + random)
    }

    fn await_leader(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let timeout = self.timeout(ctx);
        self.wake_at(node, timeout, ctx)
    }

    fn timer(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let now = ctx.time();
        if node.deadline > now {
            return self.wake_at(node, node.deadline, ctx);
        }
        match node.role {
            Role::Leader { .. } => {
                for other in self.others(node) {
                    self.send_entries(node, other, u64::MAX, ctx)?;
                }
                self.wake_at(node, now.saturating_add(self.heartbeat), ctx)
            }
            Role::Candidate { timeout, .. } if timeout > now => self.request_votes(node, ctx),
            _ => self.campaign(node, ctx),
        }
    }

    // ---- messages ----

    fn transmit(&self, node: &Node, to: u8, rpc: Rpc, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if node.reach >> to & 1 == 0 {
            return Ok(());
        }
        ctx.send(self.members(node)[usize::from(to)], Message::Rpc(rpc))
    }

    fn send(&self, node: &Node, to: u8, body: Body, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.transmit(node, to, Rpc { from: node.me, term: node.term, body }, ctx)
    }

    /// Sends an answer, after a write to the stable storage if there was something to write.
    fn answer(
        &self,
        node: &Node,
        to: u8,
        body: Body,
        written: bool,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        if !written || self.write == 0 {
            return self.send(node, to, body, ctx);
        }
        ctx.send_self(self.write, Message::Written { to, rpc: Rpc { from: node.me, term: node.term, body } })
    }

    /// Stands in for the answers of others in a cluster of one server, which has only its own write
    /// to wait for.
    fn answer_itself(&self, node: &mut Node, body: Body, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let rpc = Rpc { from: node.me, term: node.term, body };
        if self.write == 0 {
            return self.receive(node, rpc, ctx);
        }
        ctx.send_self(self.write, Message::Written { to: node.me, rpc })
    }

    fn receive(&self, node: &mut Node, rpc: Rpc, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let Body::Command(command) = rpc.body {
            return self.command(node, command, false, ctx);
        }
        let newer = rpc.term > node.term;
        if newer {
            node.term = rpc.term;
            node.voted = None;
            self.follow(node, None, ctx)?;
        }
        let current = rpc.term == node.term;
        match rpc.body {
            Body::RequestVote { last, last_term } => {
                let free = node.voted.is_none_or(|server| server == rpc.from) || !self.follows("vote");
                let up_to_date =
                    (last_term, last) >= (node.log.last_term(), node.log.last()) || !self.follows("restriction");
                let granted = current && free && up_to_date;
                if granted {
                    node.voted = Some(rpc.from);
                    self.await_leader(node, ctx)?;
                }
                self.answer(node, rpc.from, Body::Vote { granted }, newer || granted, ctx)
            }
            Body::Vote { granted } if current => {
                let needed = self.majority(node);
                let Role::Candidate { votes, answers, .. } = &mut node.role else {
                    return Ok(());
                };
                *answers |= 1 << rpc.from;
                *votes |= u64::from(granted) << rpc.from;
                if votes.count_ones() >= needed {
                    return self.lead(node, ctx);
                }
                Ok(())
            }
            Body::Append { number, before, before_term, entries, commit, everywhere } => {
                let mut matched = Err(0);
                if current {
                    self.follow(node, Some(rpc.from), ctx)?;
                    self.await_leader(node, ctx)?;
                    matched = self.store(node, before, before_term, &entries)?;
                    if let Ok(end) = matched {
                        self.commit(node, commit.min(end))?;
                        node.log.discard(everywhere.min(node.commit));
                    }
                }
                let written = newer || matched.is_ok() && !entries.is_empty();
                self.answer(node, rpc.from, Body::Appended { number, matched }, written, ctx)
            }
            Body::Appended { number, matched } if current => self.appended(node, rpc.from, number, matched, ctx),
            Body::Vote { .. } | Body::Appended { .. } | Body::Command(_) => Ok(()),
        }
    }

    // ---- elections ----

    /// Gives up any other role. The timer of a follower or candidate goes on.
    fn follow(&self, node: &mut Node, leader: Option<u8>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.leader = leader;
        match std::mem::take(&mut node.role) {
            Role::Follower => Ok(()),
            Role::Candidate { timeout, .. } => self.wake_at(node, timeout, ctx),
            Role::Leader { .. } => {
                if let Some(mut record) = self.record(node) {
                    record.lost(node.me, ctx.time(), false);
                }
                self.await_leader(node, ctx)
            }
        }
    }

    fn campaign(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.term += 1;
        node.voted = Some(node.me);
        node.leader = None;
        let own = 1 << node.me;
        node.role = Role::Candidate { votes: own, answers: own, timeout: self.timeout(ctx) };
        if let Some(mut record) = self.record(node) {
            record.campaign();
        }
        if self.is_alone(node) {
            return self.answer_itself(node, Body::Vote { granted: true }, ctx);
        }
        self.request_votes(node, ctx)
    }

    /// Asks the servers that have not answered yet.
    fn request_votes(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Role::Candidate { answers, timeout, .. } = node.role else {
            return Ok(());
        };
        for other in self.others(node).filter(|other| answers >> other & 1 == 0) {
            let body = Body::RequestVote { last: node.log.last(), last_term: node.log.last_term() };
            self.send(node, other, body, ctx)?;
        }
        self.wake_at(node, timeout.min(ctx.time().saturating_add(self.heartbeat)), ctx)
    }

    fn lead(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let (Some(cluster), Some(mut record)) = (node.cluster, self.record(node)) {
            if let Some(check) = &mut record.check {
                check.elected(node.term, node.me, &node.log)?;
            }
            let failover = record.won(cluster, node.term, node.me, ctx.time());
            if let Some(failover) = failover {
                self.results().failovers.push(failover);
            }
        }
        let peer = Peer { next: node.log.last() + 1, matched: 0, sent: 0, waiting: false };
        let peers = vec![peer; self.members(node).len()].into();
        node.role = Role::Leader { peers, silent: false };
        node.leader = Some(node.me);
        self.wake_at(node, ctx.time().saturating_add(self.heartbeat), ctx)?;
        self.lead_entry(node, None, ctx)
    }

    // ---- the log ----

    fn append(&self, node: &mut Node, entry: Entry) -> SimResult<()> {
        node.log.append(entry);
        match self.record(node).as_mut().and_then(|record| record.check.as_mut()) {
            Some(check) => check.stored(node.me, node.log.last(), &node.log),
            None => Ok(()),
        }
    }

    /// Appends an entry to the log of the leader and sends it to all that wait for nothing else.
    fn lead_entry(&self, node: &mut Node, command: Option<Command>, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.append(node, Entry { term: node.term, command })?;
        if self.is_alone(node) {
            let body = Body::Appended { number: 0, matched: Ok(node.log.last()) };
            return self.answer_itself(node, body, ctx);
        }
        self.advance_commit(node, ctx.time())?;
        for other in self.others(node) {
            if matches!(&node.role, Role::Leader { peers, .. } if !peers[usize::from(other)].waiting) {
                self.send_entries(node, other, u64::MAX, ctx)?;
            }
        }
        Ok(())
    }

    fn command(
        &self,
        node: &mut Node,
        command: Command,
        from_client: bool,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        match (&node.role, node.leader) {
            (Role::Leader { .. }, _) => self.lead_entry(node, Some(command), ctx),
            (_, Some(leader)) if from_client => self.send(node, leader, Body::Command(command), ctx),
            _ => Ok(()),
        }
    }

    /// Sends the entries that a server lacks, but none after `last`. It is a heartbeat if there
    /// are none.
    fn send_entries(&self, node: &mut Node, to: u8, last: u64, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Role::Leader { peers, silent: false } = &mut node.role else {
            return Ok(());
        };
        let everywhere = matched_by_all(peers, node.me);
        let peer = &mut peers[usize::from(to)];
        let before = peer.next - 1;
        let most = usize::try_from(last.saturating_sub(before)).unwrap_or(usize::MAX).min(self.batch);
        let entries = node.log.slice(peer.next, most);
        peer.sent = peer.sent.wrapping_add(1);
        peer.waiting = !entries.is_empty();
        let body = Body::Append {
            number: peer.sent,
            before,
            before_term: node.log.term(before).unwrap_or(0),
            entries,
            commit: node.commit,
            everywhere,
        };
        self.send(node, to, body, ctx)
    }

    /// Makes the log that of the leader, up to the last of `entries`. Returns the index of that
    /// one, or the index to go on with if the log differs before.
    fn store(&self, node: &mut Node, before: u64, before_term: u32, entries: &[Entry]) -> SimResult<Result<u64, u64>> {
        if before > node.log.last() {
            return Ok(Err(node.log.last() + 1));
        }
        // what is before the base is committed, so the leader has the same
        if before > node.log.base() && node.log.term(before) != Some(before_term) && self.follows("consistency") {
            return Ok(Err(node.log.start_of_term(before).max(node.commit + 1)));
        }
        let mut index = before;
        for &entry in entries {
            index += 1;
            if index <= node.log.base() {
                continue;
            }
            match node.log.term(index) {
                Some(term) if term == entry.term => continue,
                Some(_) => node.log.truncate(index),
                None => {}
            }
            self.append(node, entry)?;
        }
        Ok(Ok(index))
    }

    fn appended(
        &self,
        node: &mut Node,
        from: u8,
        number: u32,
        matched: Result<u64, u64>,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        let base = node.log.base();
        let Role::Leader { peers, .. } = &mut node.role else {
            return Ok(());
        };
        let peer = &mut peers[usize::from(from)];
        let latest = number == peer.sent;
        match matched {
            Ok(matched) => {
                peer.matched = peer.matched.max(matched);
                peer.next = peer.next.max(peer.matched + 1);
            }
            // also from an old answer, or none counts when a round trip is longer than a heartbeat
            Err(next) => peer.next = next.min(peer.next).max(peer.matched.max(base) + 1),
        }
        if latest {
            peer.waiting = false;
        }
        let more = from != node.me && !peer.waiting && peer.next <= node.log.last();
        if let Some(mut record) = self.record(node) {
            record.heard(node.me, from, self.majority(node));
        }
        self.advance_commit(node, ctx.time())?;
        if more {
            self.send_entries(node, from, u64::MAX, ctx)?;
        }
        Ok(())
    }

    /// Commits what a majority has stored, if the last of it is of the current term (section
    /// 5.4.2).
    fn advance_commit(&self, node: &mut Node, time: i64) -> SimResult<()> {
        let Role::Leader { peers, .. } = &node.role else {
            return Ok(());
        };
        let alone = self.is_alone(node);
        let everywhere = matched_by_all(peers, node.me).min(node.log.last());
        let mut matched = [0; MAX_SIZE];
        let matched = &mut matched[..peers.len()];
        for (i, matched) in matched.iter_mut().enumerate() {
            *matched = if i == usize::from(node.me) && !alone { node.log.last() } else { peers[i].matched };
        }
        matched.sort_unstable_by(|a, b| b.cmp(a));
        let index = matched[matched.len() / 2];
        let own_term = node.log.term(index) == Some(node.term) || !self.follows("own_term");
        if index > node.commit && own_term {
            if let Some(mut record) = self.record(node) {
                if let Some(check) = &mut record.check {
                    check.committed(node.term, index, &node.log)?;
                }
                let first = record.committed.max(node.commit) + 1;
                record.committed = record.committed.max(index);
                let commands = (first..=index).filter_map(|index| node.log.entry(index)?.command);
                let mut results = self.results();
                for command in commands {
                    *results.latencies.entry(time - command.submitted).or_default() += 1;
                }
            }
            self.commit(node, index)?;
        }
        node.log.discard(everywhere.min(node.commit));
        Ok(())
    }

    /// Applies the entries up to `index`.
    fn commit(&self, node: &mut Node, index: u64) -> SimResult<()> {
        if index <= node.commit {
            return Ok(());
        }
        if let Some(check) = self.record(node).as_mut().and_then(|record| record.check.as_mut()) {
            for index in node.commit + 1..=index {
                check.applied(node.me, index, &node.log)?;
            }
        }
        node.commit = index;
        Ok(())
    }

    /// Sends each server a different part of some new entries, and then nothing more.
    fn last_broadcast(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if !matches!(node.role, Role::Leader { .. }) {
            return Ok(());
        }
        let last = node.log.last();
        for _ in 2..self.members(node).len() {
            self.append(node, Entry { term: node.term, command: None })?;
        }
        for (more, other) in self.others(node).enumerate() {
            self.send_entries(node, other, last + more as u64, ctx)?;
        }
        if let Role::Leader { silent, .. } = &mut node.role {
            *silent = true;
        }
        self.wake_at(node, ctx.time().saturating_add(self.heartbeat), ctx)
    }
}

/// The largest cluster, because sets of servers are the bits of a `u64`.
const MAX_SIZE: usize = 64;

fn matched_by_all(peers: &[Peer], me: u8) -> u64 {
    let others = peers.iter().enumerate().filter(|&(i, _)| i != usize::from(me));
    others.map(|(_, peer)| peer.matched).min().unwrap_or(u64::MAX)
}

impl Cluster {
    fn new(members: &[NodeId]) -> Self {
        Cluster { members: members.into(), record: Mutex::default() }
    }

    fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap()
    }
}

impl Node {
    fn is_leader(&self) -> bool {
        matches!(self.role, Role::Leader { .. })
    }

    /// Leaves what is on stable storage.
    fn crash(&mut self) {
        self.role = Role::Follower;
        self.leader = None;
        self.commit = self.log.base();
        self.deadline = 0;
        self.wake = 0;
    }
}

impl LocalProtocol for Raft {
    type Node = Node;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        "protocols.raft.Raft"
    }

    fn message(&self, node: &mut Node, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if node.cluster.is_none() {
            return Ok(());
        }
        match message {
            Message::Start => self.await_leader(node, ctx),
            Message::Timer if node.wake == ctx.time() => self.timer(node, ctx),
            Message::Timer => Ok(()),
            Message::Command(command) => self.command(node, command, true, ctx),
            Message::LastBroadcast => self.last_broadcast(node, ctx),
            Message::Written { to, rpc } if to == node.me => self.receive(node, rpc, ctx),
            Message::Written { to, rpc } => self.transmit(node, to, rpc, ctx),
            Message::Rpc(rpc) => self.receive(node, rpc, ctx),
        }
    }

    fn on_kill(&self, node: &mut Node) {
        *node = Node::default();
    }

    fn on_down(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.crash();
        if !self.follows("storage") {
            node.voted = None;
        }
        self.on_death(node, ctx)
    }

    fn on_up(&self, _: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        ctx.send_self(0, Message::Start)
    }

    fn on_death(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if let Some(mut record) = self.record(node) {
            record.lost(node.me, ctx.time(), true);
        }
        Ok(())
    }
}
