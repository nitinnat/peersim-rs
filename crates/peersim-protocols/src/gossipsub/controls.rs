use super::results::Totals;
use super::{GossipSub, Link, Message};
use crate::kademlia::{int_in, positive_time};
use crate::observe;
use peersim_core::*;
use std::collections::BTreeMap;

fn pid_of<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Pid> {
    crate::pid_of::<GossipSub, R>(prefix, "GossipSub or FloodSub", sim)
}

/// `GossipSubJoin`, for all nodes or a new one.
pub struct Join {
    pid: Pid,
    subscribers: f64,
    within: i64,
}

impl Join {
    pub fn all<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let name = format!("{prefix}.within");
        let within = if sim.config.contains(&name) { positive_time(&name, sim)? } else { 0 };
        Ok(Join { within, ..Self::one(prefix, sim)? })
    }

    pub fn one<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Join {
            pid: pid_of(prefix, sim)?,
            subscribers: super::share(prefix, "subscribers", 1.0, sim)?,
            within: 0,
        })
    }

    fn join<R: SimRng>(&self, node: NodeId, delay: i64, sim: &mut Sim<R>) -> SimResult<()> {
        let subscribe = self.subscribers == 1.0 || sim.rng.next_double() < self.subscribers;
        sim.add_event(delay, Box::new(Message::Join { subscribe }), node, self.pid)
    }
}

impl<R: SimRng> Control<R> for Join {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.size();
        for i in 0..size {
            let delay = (i128::from(self.within) * i as i128 / size as i128) as i64;
            self.join(sim.network.get(i), delay, sim)?;
        }
        Ok(false)
    }
}

impl<R: SimRng> NodeInitializer<R> for Join {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        self.join(node, 0, sim)
    }
}

/// A random node among the first `among` that is up and has joined.
fn random_joined<R: SimRng>(pid: Pid, among: usize, sim: &mut Sim<R>) -> SimResult<Option<NodeId>> {
    let among = among.min(sim.network.size());
    if among == 0 {
        return Ok(None);
    }
    let drawn = sim.network.get(sim.rng.next_int_bound(among as i32) as usize);
    let column = sim.protocols.column::<Local<GossipSub>>(pid)?;
    let joined = |node: &NodeId| sim.network.is_up(*node) && column.node(*node).joined;
    if joined(&drawn) {
        return Ok(Some(drawn));
    }
    let nodes: Vec<_> = sim.network.nodes()[..among].iter().copied().filter(joined).collect();
    if nodes.is_empty() {
        return Ok(None);
    }
    Ok(Some(nodes[sim.rng.next_int_bound(nodes.len() as i32) as usize]))
}

/// `GossipSubPublish`: the workload.
pub struct Publish {
    pid: Pid,
    count: usize,
    publishers: usize,
}

impl Publish {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Publish {
            pid: pid_of(prefix, sim)?,
            count: int_in(prefix, "count", 1, 0..=i32::MAX, sim)? as usize,
            publishers: int_in(prefix, "publishers", i32::MAX, 1..=i32::MAX, sim)? as usize,
        })
    }
}

impl<R: SimRng> Control<R> for Publish {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for _ in 0..self.count {
            let Some(source) = random_joined(self.pid, self.publishers, sim)? else {
                break;
            };
            let column = sim.protocols.column::<Local<GossipSub>>(self.pid)?;
            let nodes = sim.network.nodes().iter().copied();
            let expected = nodes
                .filter(|&node| node != source && sim.network.is_up(node) && column.node(node).subscribed)
                .map(NodeId::slot);
            let mut results = column.protocol().results();
            results.settle(sim.time(), column.protocol().deadline, &sim.network);
            let id = results.publish(sim.time(), expected);
            drop(results);
            sim.add_event(0, Box::new(Message::Publish { id }), source, self.pid)?;
        }
        Ok(false)
    }
}

/// `GossipSubSwitch`: nodes that subscribe and unsubscribe.
pub struct Switch {
    pid: Pid,
    count: usize,
}

impl Switch {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Switch {
            pid: pid_of(prefix, sim)?,
            count: int_in(prefix, "count", 1, 0..=i32::MAX, sim)? as usize,
        })
    }
}

impl<R: SimRng> Control<R> for Switch {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for _ in 0..self.count {
            let Some(node) = random_joined(self.pid, usize::MAX, sim)? else {
                break;
            };
            sim.add_event(0, Box::new(Message::Switch), node, self.pid)?;
        }
        Ok(false)
    }
}

/// `GossipSubObserver`: delivery, latency, hops, duplicates and control messages.
pub struct Observer {
    prefix: String,
    pid: Pid,
    before: Totals,
}

impl Observer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Observer {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
            before: Totals::default(),
        })
    }
}

/// How often each value was added since `before`.
struct Distribution(Vec<(i64, u64)>);

impl Distribution {
    fn since(before: &BTreeMap<i64, u64>, now: &BTreeMap<i64, u64>) -> Self {
        let added = now.iter().map(|(&value, &count)| (value, count - before.get(&value).unwrap_or(&0)));
        Distribution(added.filter(|&(_, count)| count > 0).collect())
    }

    fn mean(&self) -> Value {
        let count: u64 = self.0.iter().map(|&(_, count)| count).sum();
        let sum: f64 = self.0.iter().map(|&(value, count)| value as f64 * count as f64).sum();
        (sum / count as f64).into()
    }

    /// The value that the share `p` is not larger than.
    fn percentile(&self, p: f64) -> Value {
        let count: u64 = self.0.iter().map(|&(_, count)| count).sum();
        let rank = (p * count as f64).ceil() as u64;
        let mut seen = 0;
        let found = self.0.iter().find(|&&(_, count)| {
            seen += count;
            seen >= rank
        });
        found.map_or(f64::NAN.into(), |&(value, _)| value.into())
    }
}

impl<R: SimRng> Control<R> for Observer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let gossipsub = sim.protocols.column::<Local<GossipSub>>(self.pid)?.protocol();
        let mut results = gossipsub.results();
        results.settle(sim.time(), gossipsub.deadline, &sim.network);
        let now = results.totals.clone();
        drop(results);
        let before = std::mem::replace(&mut self.before, now.clone());
        let ratio = |part: fn(&Totals) -> u64, of: fn(&Totals) -> u64| {
            Value::from((part(&now) - part(&before)) as f64 / (of(&now) - of(&before)) as f64)
        };
        let hops = Distribution::since(&before.hops, &now.hops);
        let latency = Distribution::since(&before.latencies, &now.latencies);
        let columns = [
            ("messages", ((now.messages - before.messages) as i64).into()),
            ("delivery", ratio(|t| t.delivered, |t| t.expected)),
            ("complete", ratio(|t| t.complete, |t| t.messages)),
            ("hops", hops.mean()),
            ("max_hops", hops.percentile(1.0)),
            ("latency", latency.mean()),
            ("latency_median", latency.percentile(0.5)),
            ("latency_p99", latency.percentile(0.99)),
            ("max_latency", latency.percentile(1.0)),
            ("duplicates", ratio(|t| t.duplicates, |t| t.delivered)),
            ("pulled", ratio(|t| t.pulled, |t| t.delivered)),
            ("grafts", ratio(|t| t.grafts, |t| t.heartbeats)),
            ("prunes", ratio(|t| t.prunes, |t| t.heartbeats)),
            ("ihaves", ratio(|t| t.ihaves, |t| t.heartbeats)),
            ("iwants", ratio(|t| t.iwants, |t| t.heartbeats)),
        ];
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}

/// `GossipSubMesh`: connections and mesh links.
pub struct Mesh {
    prefix: String,
    pid: Pid,
}

impl Mesh {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Mesh {
            prefix: prefix.to_string(),
            pid: pid_of(prefix, sim)?,
        })
    }
}

impl<R: SimRng> Control<R> for Mesh {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let column = sim.protocols.column::<Local<GossipSub>>(self.pid)?;
        let (mut subscribers, mut connections, mut links, mut mutual) = (0, 0, 0, 0);
        let (mut min, mut max) = (usize::MAX, 0);
        for &node in sim.network.nodes() {
            let state = column.node(node);
            if !sim.network.is_up(node) || !state.subscribed {
                continue;
            }
            subscribers += 1;
            connections += state.peers.iter().filter(|peer| peer.connected).count();
            let mesh = state.peers.iter().filter(|peer| peer.link == Link::Mesh);
            let degree = mesh.clone().count();
            links += degree;
            min = min.min(degree);
            max = max.max(degree);
            let has = |peer: NodeId| {
                sim.network.is_up(peer)
                    && column.node(peer).peers.iter().any(|back| back.node == node && back.link == Link::Mesh)
            };
            mutual += mesh.filter(|peer| has(peer.node)).count();
        }
        let ratio = |a: usize, b: usize| Value::from(a as f64 / b as f64);
        let columns = [
            ("subscribers", subscribers.into()),
            ("connections", ratio(connections, subscribers)),
            ("degree", ratio(links, subscribers)),
            ("min_degree", min.min(max).into()),
            ("max_degree", max.into()),
            ("mutual", ratio(mutual, links)),
        ];
        observe(sim, &self.prefix, columns);
        Ok(false)
    }
}
