//! What an outside observer of a cluster knows. No server uses it.

use super::log::Log;
use peersim_core::{SimError, SimResult};
use std::collections::{BTreeMap, VecDeque};

/// A leader that was lost, and its successor.
#[derive(Clone, Copy, Debug)]
pub struct Failover {
    pub cluster: u32,
    /// When the leader was lost, or replaced if it did not notice.
    pub start: i64,
    /// From then until a server won an election.
    pub downtime: i64,
    /// How often a server became a candidate in this time.
    pub elections: u32,
    /// How much later the term of the new leader is.
    pub terms: u32,
    /// Whether [`Faults`](super::Faults) took the leader away. Otherwise it gave up its role.
    pub fault: bool,
}

/// The failovers that not all observers have seen.
#[derive(Default)]
pub struct Failovers {
    unseen: VecDeque<Failover>,
    /// How many came before these.
    forgotten: usize,
    /// How many each observer has seen.
    seen: Vec<usize>,
}

impl Failovers {
    /// The number of a new observer, for [`read`](Self::read).
    pub fn observe(&mut self) -> usize {
        self.seen.push(self.forgotten);
        self.seen.len() - 1
    }

    pub fn push(&mut self, failover: Failover) {
        if !self.seen.is_empty() {
            self.unseen.push_back(failover);
        }
    }

    /// What is new for the observer.
    pub fn read(&mut self, observer: usize) -> Vec<Failover> {
        let new = self.unseen.range(self.seen[observer] - self.forgotten..).copied().collect();
        self.seen[observer] = self.forgotten + self.unseen.len();
        let all = self.seen.iter().min().map_or(0, |seen| seen - self.forgotten);
        self.unseen.drain(..all);
        self.forgotten += all;
        new
    }
}

#[derive(Default)]
pub struct Record {
    /// The last one elected, with its term.
    leader: Option<(u32, u8)>,
    outage: Option<Outage>,
    /// The end of the entries that a leader has committed.
    pub committed: u64,
    pub check: Option<Box<Check>>,
}

struct Outage {
    start: i64,
    elections: u32,
    fault: bool,
    /// After the end of a partition: a bit for each server that the leader has heard from.
    heard: Option<u64>,
}

impl Record {
    pub fn has_leader(&self) -> bool {
        self.leader.is_some() && self.outage.is_none()
    }

    pub fn campaign(&mut self) {
        if let Some(outage) = &mut self.outage {
            outage.elections += 1;
        }
    }

    /// `server` cannot lead any more, if it did.
    pub fn lost(&mut self, server: u8, time: i64, fault: bool) {
        if self.is_last_leader(server) {
            let new = Outage { start: time, elections: 0, fault, heard: None };
            self.outage.get_or_insert(new).heard = None;
        }
    }

    /// `server` is gone, at a time that is not known.
    pub fn removed(&mut self, server: u8) {
        self.lost(server, i64::MAX, false);
    }

    /// The servers can reach each other again.
    pub fn healed(&mut self) {
        if let Some(outage) = &mut self.outage {
            outage.heard = Some(0);
        }
    }

    /// `leader` hears from `server`. After a partition it leads again once a majority has answered.
    pub fn heard(&mut self, leader: u8, server: u8, majority: u32) {
        let known = self.is_last_leader(leader);
        if let Some(heard) = self.outage.as_mut().filter(|_| known).and_then(|outage| outage.heard.as_mut()) {
            *heard |= 1 << leader | 1 << server;
            if heard.count_ones() >= majority {
                self.outage = None;
            }
        }
    }

    fn is_last_leader(&self, server: u8) -> bool {
        self.leader.is_some_and(|(_, leader)| leader == server)
    }

    /// Gives the change if there was a leader before.
    pub fn won(&mut self, cluster: u32, term: u32, server: u8, time: i64) -> Option<Failover> {
        // a server can still win an election that is older than the last leader
        if self.leader.is_some_and(|(last, _)| last >= term) {
            return None;
        }
        let (before, _) = self.leader.replace((term, server))?;
        // in time windows, a leader can report that it gave up later than this before
        let outage = self.outage.take().filter(|outage| outage.start <= time).unwrap_or(Outage { start: time, elections: 1, fault: false, heard: None });
        Some(Failover {
            cluster,
            start: outage.start,
            downtime: time - outage.start,
            elections: outage.elections,
            terms: term - before,
            fault: outage.fault,
        })
    }
}

/// The history of a cluster, to check the safety properties of the paper (figure 3) at every
/// step. It is right whatever the order in which two servers report what they do independently
/// of each other.
#[derive(Default)]
pub struct Check {
    /// By term: the leader, and the index and term of the last entry when it was elected.
    leaders: BTreeMap<u32, (u8, u64, u32)>,
    /// Every entry that was ever in a log, by index and term: the digest of the log up to it,
    /// and the term of the entry before.
    entries: BTreeMap<(u64, u32), (u64, u32)>,
    /// By index: the term of the entry that was applied and the digest.
    applied: BTreeMap<u64, (u32, u64)>,
    /// By the term of the leader: the last entry that it committed.
    commits: BTreeMap<u32, (u64, u32)>,
}

fn violated(property: &str, what: String) -> SimError {
    SimError::runtime(format!("Raft violates {property}: {what}"))
}

impl Check {
    pub fn elected(&mut self, term: u32, server: u8, log: &Log) -> SimResult<()> {
        let elected = (server, log.last(), log.last_term());
        if let Some((other, ..)) = self.leaders.insert(term, elected) {
            return Err(violated("election safety", format!("servers {other} and {server} both won term {term}")));
        }
        let Some((&by, &(index, entry))) = self.commits.range(..term).max_by_key(|(_, &(index, _))| index) else {
            return Ok(());
        };
        if index > log.base() && log.term(index) != Some(entry) {
            return Err(incomplete(term, server, index, by));
        }
        Ok(())
    }

    /// The entry `index` is now in the log of a server.
    pub fn stored(&mut self, server: u8, index: u64, log: &Log) -> SimResult<()> {
        let (Some(term), Some(before), Some(digest)) = (log.term(index), log.term(index - 1), log.digest(index)) else {
            return Ok(());
        };
        let &mut (known, _) = self.entries.entry((index, term)).or_insert((digest, before));
        if known != digest {
            return Err(violated(
                "log matching",
                format!("another log has entry {index} of term {term} as well, and differs from that of server {server} before it"),
            ));
        }
        Ok(())
    }

    /// A server applies the entry `index`.
    pub fn applied(&mut self, server: u8, index: u64, log: &Log) -> SimResult<()> {
        let (Some(term), Some(digest)) = (log.term(index), log.digest(index)) else {
            return Ok(());
        };
        let &mut (known, other) = self.applied.entry(index).or_insert((term, digest));
        if other != digest {
            return Err(violated(
                "state machine safety",
                format!("server {server} applies entry {index} of term {term}, and another server applied that of term {known}"),
            ));
        }
        Ok(())
    }

    /// The leader of `term` has committed all entries up to `index`.
    pub fn committed(&mut self, term: u32, index: u64, log: &Log) -> SimResult<()> {
        let Some(entry) = log.term(index) else {
            return Ok(());
        };
        self.commits.insert(term, (index, entry));
        for (&later, &(server, last, last_term)) in self.leaders.range(term + 1..) {
            // follows the log that the later leader had
            let (mut at, mut at_term) = (last, last_term);
            while at > index {
                let Some(&(_, before)) = self.entries.get(&(at, at_term)) else {
                    break;
                };
                at -= 1;
                at_term = before;
            }
            if (at, at_term) != (index, entry) {
                return Err(incomplete(later, server, index, term));
            }
        }
        Ok(())
    }

    /// Forgets what no server can contradict any more: all have at least the term `term`, and all
    /// have applied and discarded the entries up to `base`.
    pub fn forget(&mut self, term: u32, base: u64) {
        self.leaders = self.leaders.split_off(&term);
        self.entries = self.entries.split_off(&(base + 1, 0));
        self.applied = self.applied.split_off(&(base + 1));
        let later = self.commits.split_off(&term);
        let last = std::mem::replace(&mut self.commits, later).into_iter().max_by_key(|&(_, (index, _))| index);
        self.commits.extend(last);
    }

    #[cfg(test)]
    pub fn size(&self) -> usize {
        self.leaders.len() + self.entries.len() + self.applied.len() + self.commits.len()
    }
}

fn incomplete(term: u32, server: u8, index: u64, by: u32) -> SimError {
    violated(
        "leader completeness",
        format!("server {server}, the leader of term {term}, lacks entry {index}, which was committed in term {by}"),
    )
}
