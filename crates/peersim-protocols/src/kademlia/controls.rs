use super::table::Digits;
use super::{int_in, positive_time, Kademlia, Message};
use crate::observe;
use peersim_core::*;
use std::collections::BinaryHeap;

pub(crate) fn pid_of<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Pid> {
    Ok(sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid)
}

fn protocol<R: SimRng>(sim: &Sim<R>, pid: Pid) -> SimResult<&Kademlia> {
    Ok(sim.protocols.column::<Local<Kademlia>>(pid)?.protocol())
}

/// The nodes that are up with their keys, in the order of the keys.
fn sorted_nodes<R: SimRng>(sim: &Sim<R>, pid: Pid) -> SimResult<Vec<(u64, NodeId)>> {
    let kademlia = protocol(sim, pid)?;
    let up = sim.network.nodes().iter().filter(|&&node| sim.network.is_up(node));
    let mut nodes: Vec<_> = up.map(|&node| (kademlia.key(node, &sim.network), node)).collect();
    nodes.sort_unstable();
    Ok(nodes)
}

/// Every bucket of the node with the ID `own` that has nodes, with all these nodes.
fn buckets<'a>(
    digits: Digits,
    own: u64,
    sorted: &'a [(u64, NodeId)],
) -> impl Iterator<Item = (u16, &'a [(u64, NodeId)])> {
    // the nodes that share `level` digits with `own`
    let mut near = sorted;
    let b = digits.0;
    let mut start = 0;
    std::iter::from_fn(move || {
        if near.len() < 2 || start >= 64 {
            return None;
        }
        let bits = start;
        start += b;
        let digit = move |key: u64| key << bits >> (64 - b);
        let part = move |nodes: &'a [(u64, NodeId)], value: u64| {
            let nodes = &nodes[nodes.partition_point(|&(key, _)| digit(key) < value)..];
            &nodes[..nodes.partition_point(|&(key, _)| digit(key) == value)]
        };
        let all = near;
        near = part(all, digit(own));
        Some((1..1 << b).filter_map(move |difference| {
            let nodes = part(all, digit(own) ^ difference);
            Some((digits.bucket(own ^ nodes.first()?.0)?, nodes))
        }))
    })
    .flatten()
}

/// `KademliaInit`: fills the tables from what only the simulator knows.
pub struct Init {
    pid: Pid,
}

impl Init {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Init { pid: pid_of(prefix, sim)? })
    }
}

impl<R: SimRng> Control<R> for Init {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let sorted = sorted_nodes(sim, self.pid)?;
        let &Kademlia { k, digits, refresh, .. } = protocol(sim, self.pid)?;
        let mut contacts = Vec::new();
        for &(own, node) in &sorted {
            contacts.clear();
            for (bucket, nodes) in buckets(digits, own, &sorted) {
                let start = contacts.len();
                // Floyd's choice of k different ones
                for last in nodes.len().saturating_sub(k)..nodes.len() {
                    let contact = if nodes.len() <= k {
                        (bucket, nodes[last].1)
                    } else {
                        let drawn = (bucket, nodes[sim.rng.next_int_bound(last as i32 + 1) as usize].1);
                        if contacts[start..].contains(&drawn) {
                            (bucket, nodes[last].1)
                        } else {
                            drawn
                        }
                    };
                    contacts.push(contact);
                }
            }
            let delay = refresh.map(|period| sim.rng.next_long_bound(period));
            let time = sim.time();
            let state = sim.protocols.column_mut::<Local<Kademlia>>(self.pid)?.node_mut(node);
            state.table.fill(contacts.iter().copied());
            if let Some(delay) = delay {
                state.next_refresh = time.saturating_add(delay);
                sim.add_event(delay, Box::new(Message::Refresh), node, self.pid)?;
            }
        }
        Ok(false)
    }
}

/// `KademliaJoin`, for all nodes or a new one.
pub struct Join {
    pid: Pid,
    contacts: usize,
    within: i64,
}

impl Join {
    pub fn all<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let within = positive_time(&format!("{prefix}.within"), sim)?;
        Ok(Join { within, ..Self::one(prefix, sim)? })
    }

    pub fn one<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Join {
            pid: pid_of(prefix, sim)?,
            contacts: int_in(prefix, "contacts", 3, 1..=i32::MAX, sim)? as usize,
            within: 0,
        })
    }

    /// Lets `node` join through some of the first `known` nodes of the network.
    fn join<R: SimRng>(&self, node: NodeId, known: usize, delay: i64, sim: &mut Sim<R>) -> SimResult<()> {
        let contacts = (0..self.contacts).filter_map(|_| random_up(known, sim)).collect();
        sim.add_event(delay, Box::new(Message::Join { contacts }), node, self.pid)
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

/// A random node among the first `known` ones that is up.
pub(crate) fn random_up<R: SimRng>(known: usize, sim: &mut Sim<R>) -> Option<NodeId> {
    if known == 0 {
        return None;
    }
    let start = sim.rng.next_int_bound(known as i32) as usize;
    let nodes = &sim.network.nodes()[..known];
    let (before, after) = nodes.split_at(start);
    after.iter().chain(before).copied().find(|&node| sim.network.is_up(node))
}

/// `KademliaLookups`: the workload.
pub struct Lookups {
    pid: Pid,
    count: usize,
    replicas: usize,
}

impl Lookups {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Lookups {
            pid: pid_of(prefix, sim)?,
            count: int_in(prefix, "count", 1, 0..=i32::MAX, sim)? as usize,
            replicas: int_in(prefix, "replicas", 1, 1..=i32::MAX, sim)? as usize,
        })
    }
}

impl<R: SimRng> Control<R> for Lookups {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for _ in 0..self.count {
            let Some(source) = random_up(sim.network.size(), sim) else {
                break;
            };
            let target = sim.rng.next_long() as u64;
            let kademlia = protocol(sim, self.pid)?;
            let mut closest = BinaryHeap::new();
            for &node in sim.network.nodes() {
                if node == source || !sim.network.is_up(node) {
                    continue;
                }
                let found = (kademlia.key(node, &sim.network) ^ target, node);
                if closest.len() < self.replicas {
                    closest.push(found);
                } else if let Some(mut farthest) = closest.peek_mut().filter(|farthest| found < **farthest) {
                    *farthest = found;
                }
            }
            let replicas = closest.into_iter().map(|(_, node)| node).collect();
            sim.add_event(0, Box::new(Message::Lookup { target, replicas }), source, self.pid)?;
        }
        Ok(false)
    }
}

/// `KademliaObserver`: hops, latency, cost and success of the lookups.
pub struct Observer {
    prefix: String,
    pid: Pid,
    ended: usize,
    given_up: usize,
}

impl Observer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Observer {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
            ended: 0,
            given_up: 0,
        })
    }
}

/// The value that the share `p` of `sorted` is not larger than.
pub(crate) fn percentile(sorted: &[i64], p: f64) -> Value {
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.saturating_sub(1)).map_or(f64::NAN.into(), |&value| value.into())
}

impl<R: SimRng> Control<R> for Observer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let results = protocol(sim, self.pid)?.results();
        let ended = &results.ended[self.ended..];
        let mean = |sum: f64, count: usize| Value::from(sum / count as f64);
        let found: Vec<_> = ended.iter().filter_map(|o| o.found).collect();
        let mut latency: Vec<_> = found.iter().map(|f| f.latency).collect();
        latency.sort_unstable();
        let columns = [
            ("lookups", ended.len().into()),
            ("given_up", (results.given_up - self.given_up).into()),
            ("success", mean(found.len() as f64, ended.len())),
            ("hops", mean(found.iter().map(|f| f64::from(f.hops)).sum(), found.len())),
            ("max_hops", found.iter().map(|f| f.hops).max().map_or(f64::NAN.into(), Value::from)),
            ("latency", mean(latency.iter().map(|&l| l as f64).sum(), found.len())),
            ("latency_median", percentile(&latency, 0.5)),
            ("latency_p95", percentile(&latency, 0.95)),
            ("requests", mean(ended.iter().map(|o| f64::from(o.requests)).sum(), ended.len())),
            ("timeouts", mean(ended.iter().map(|o| f64::from(o.timeouts)).sum(), ended.len())),
        ];
        self.ended = results.ended.len();
        self.given_up = results.given_up;
        drop(results);
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}

/// `KademliaTables`: how current and how full the routing tables are.
pub struct Tables {
    prefix: String,
    pid: Pid,
}

impl Tables {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Tables {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
        })
    }
}

impl<R: SimRng> Control<R> for Tables {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let sorted = sorted_nodes(sim, self.pid)?;
        let column = sim.protocols.column::<Local<Kademlia>>(self.pid)?;
        let kademlia = column.protocol();
        let (mut contacts, mut up, mut possible) = (0, 0, 0);
        for &(own, node) in &sorted {
            for (_, contact) in column.node(node).table.nodes() {
                contacts += 1;
                up += usize::from(sim.network.is_up(contact));
            }
            possible += buckets(kademlia.digits, own, &sorted).map(|(_, nodes)| nodes.len().min(kademlia.k)).sum::<usize>();
        }
        let ratio = |a: usize, b: usize| Value::from(a as f64 / b as f64);
        let columns = [
            ("nodes", sorted.len().into()),
            ("contacts", ratio(contacts, sorted.len())),
            ("live", ratio(up, contacts)),
            ("filled", ratio(up, possible)),
        ];
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}
