//! Message loss beyond `UnreliableTransport`, which PeerSim does not have.

use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{CdProtocol, Control, Event, Pid, Protocol, Transport};
use crate::sim::{Sim, SimRng};
use crate::stream::{NodeRng, Position};
use peersim_javarand::RandomSource;
use std::collections::{BTreeMap, HashMap};
use std::fs;

/// Loses and duplicates messages, counts them, and hands the rest to another transport. Without
/// any of the options it only counts, which makes the traffic of any transport visible.
///
/// ```text
/// protocol.net FaultyTransport
/// protocol.net.transport udp
/// protocol.net.drop 0.01
/// control.net TrafficObserver
/// control.net.protocol net
/// ```
///
/// | Parameter | Meaning |
/// | --- | --- |
/// | `transport` | The transport below |
/// | `drop` | The probability that a message is lost, 0 by default |
/// | `maxdrop` | Gives each link a fixed probability of its own, uniform between `drop` and this |
/// | `links` | A file with the probability of single links, one `from to probability` per line. Nodes count from 0 in the order they are created, which are their IDs in the first experiment. `#` starts a comment |
/// | `burst.start` | The probability that a burst starts on a link after a message. No bursts without it |
/// | `burst.stop` | The probability that the burst ends after a message |
/// | `burst.drop` | The probability that a message is lost in a burst, 1 by default |
/// | `duplicate` | The probability that a message that is not lost arrives twice, each time after a delay of its own. Its type needs [`Event::clone_event`] |
///
/// A link has a direction. Bursts follow the model of Gilbert and Elliott: every link is in one of
/// two states, and moves between them once per message sent over it, not with time. The share of
/// messages sent in a burst is `burst.start / (burst.start + burst.stop)`, also from the first
/// message on, and a burst lasts for `1 / burst.stop` messages on average. If two protocols use
/// the transport, each has bursts of its own.
///
/// The random numbers are separate from those of the simulation: with all probabilities at 0 a run
/// is the same as without this transport. In time windows that needs a name that sorts after those
/// of the other protocols (or `order.protocol`), because the random numbers of a protocol there
/// depend on its position. The faults depend on the seed, the
/// positions of the transport and of the protocol that sends, the sender and what it has sent
/// before.
///
/// With bursts, memory grows with the number of links used.
pub struct FaultyTransport {
    pid: Pid,
    pub(crate) over: Pid,
    pub(crate) model: Model,
    /// By the protocol that sends, then by slot.
    senders: Vec<Vec<Sender>>,
}

pub(crate) struct Model {
    seed: i64,
    /// Of the transport.
    pid: u8,
    drop: f64,
    maxdrop: f64,
    /// By the IDs of both ends.
    links: HashMap<(i64, i64), f64>,
    burst: Option<Burst>,
    duplicate: f64,
}

struct Burst {
    start: f64,
    stop: f64,
    drop: f64,
}

/// What a node has sent so far.
#[derive(Clone)]
pub(crate) struct Sender {
    position: Position,
    /// Whether a burst is on, by the ID of the other end.
    bursts: BTreeMap<i64, bool>,
}

impl Sender {
    pub const NEW: Sender = Sender {
        position: Position { id: -1, draws: 0 },
        bursts: BTreeMap::new(),
    };
}

pub(crate) enum Fate {
    Lost,
    Once,
    Twice,
}

fn happens(rng: &mut NodeRng, probability: f64) -> bool {
    probability > 0.0 && rng.next_double() < probability
}

impl Model {
    fn drop_of(&self, from: i64, to: i64) -> f64 {
        if !self.links.is_empty() {
            if let Some(&drop) = self.links.get(&(from, to)) {
                return drop;
            }
        }
        if self.maxdrop == self.drop {
            return self.drop;
        }
        // another key than for the messages
        let position = Position { id: from, draws: to as u64 * 4 };
        let share = NodeRng::new(!self.seed, self.pid, position).next_double();
        self.drop + share * (self.maxdrop - self.drop)
    }

    /// Decides on the next message for protocol `pid`.
    pub fn fate(&self, sender: &mut Sender, pid: Pid, from: i64, to: i64) -> Fate {
        if sender.position.id != from {
            // far enough apart for the streams of two protocols never to meet
            let draws = (pid as u64) << 50;
            *sender = Sender { position: Position { id: from, draws }, ..Sender::NEW };
        }
        let mut rng = NodeRng::new(self.seed, self.pid, sender.position);
        let mut drop = None;
        if let Some(burst) = &self.burst {
            let share = burst.start / (burst.start + burst.stop);
            let on = sender.bursts.entry(to).or_insert_with(|| happens(&mut rng, share));
            if *on {
                drop = Some(burst.drop);
            }
            *on = if *on { !happens(&mut rng, burst.stop) } else { happens(&mut rng, burst.start) };
        }
        let fate = if happens(&mut rng, drop.unwrap_or_else(|| self.drop_of(from, to))) {
            Fate::Lost
        } else if happens(&mut rng, self.duplicate) {
            Fate::Twice
        } else {
            Fate::Once
        };
        sender.position = rng.position();
        fate
    }
}

fn is_probability(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

/// `first` is the ID of the first node.
fn read_links(name: &str, path: &str, first: i64) -> SimResult<HashMap<(i64, i64), f64>> {
    let text = fs::read_to_string(path)
        .map_err(|error| SimError::illegal_parameter(name, format!("{path}: {error}")))?;
    let mut links = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default();
        let fields: Vec<_> = line.split_whitespace().collect();
        let link = match fields[..] {
            [] => continue,
            [from, to, drop] => from.parse::<i64>().ok().zip(to.parse::<i64>().ok()).zip(drop.parse().ok()),
            _ => None,
        };
        let Some(((from, to), drop)) = link.filter(|&(_, drop)| is_probability(drop)) else {
            return Err(SimError::illegal_parameter(
                name,
                format!("{path}, line {}: must be two nodes and a probability", i + 1),
            ));
        };
        links.insert((first + from, first + to), drop);
    }
    Ok(links)
}

impl FaultyTransport {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let check = |name: String, value: f64| {
            if is_probability(value) {
                Ok(value)
            } else {
                Err(SimError::illegal_parameter(name, "must be between 0 and 1"))
            }
        };
        let probability = |name: &str, default: f64| {
            let name = format!("{prefix}.{name}");
            let value = sim.config.get_double_or(&name, default)?;
            check(name, value)
        };
        let pid = sim.state.pid;
        let transport = format!("{prefix}.transport");
        let over = sim.config.get_pid(&transport)? as Pid;
        if over == pid {
            return Err(SimError::illegal_parameter(transport, "is this transport itself"));
        }
        let drop = probability("drop", 0.0)?;
        let maxdrop = probability("maxdrop", drop)?;
        if maxdrop < drop {
            return Err(SimError::illegal_parameter(format!("{prefix}.maxdrop"), "is smaller than drop"));
        }
        let links = format!("{prefix}.links");
        let links = match sim.config.get_optional_string(&links) {
            // IDs go on counting in the next experiment, from the prototype
            Some(path) => read_links(&links, &path, sim.network.id(NodeId::PROTOTYPE) + 1)?,
            None => HashMap::new(),
        };
        let burst = if sim.config.contains(&format!("{prefix}.burst.start")) {
            let positive = |name: &str| {
                let name = format!("{prefix}.burst.{name}");
                match check(name.clone(), sim.config.get_double(&name)?)? {
                    0.0 => Err(SimError::illegal_parameter(name, "must be above 0")),
                    value => Ok(value),
                }
            };
            Some(Burst {
                start: positive("start")?,
                stop: positive("stop")?,
                drop: probability("burst.drop", 1.0)?,
            })
        } else {
            None
        };
        Ok(FaultyTransport {
            pid,
            over,
            model: Model {
                seed: sim.rng.last_seed(),
                pid: pid as u8,
                drop,
                maxdrop,
                links,
                burst,
                duplicate: probability("duplicate", 0.0)?,
            },
            senders: Vec::new(),
        })
    }

    /// The probability that a message from the node with the ID `from` to the one with the ID
    /// `to` is lost outside of bursts.
    pub fn drop_of(&self, from: i64, to: i64) -> f64 {
        self.model.drop_of(from, to)
    }

    /// Sets what [`drop_of`](Self::drop_of) gives. Controls can call this at any time.
    pub fn set_drop(&mut self, from: i64, to: i64, drop: f64) -> SimResult<()> {
        if !is_probability(drop) {
            return Err(SimError::illegal_argument(format!("{drop} is not a probability")));
        }
        self.model.links.insert((from, to), drop);
        Ok(())
    }

    /// By slot, for the messages of protocol `pid`.
    pub(crate) fn senders(&mut self, pid: Pid) -> &mut Vec<Sender> {
        if self.senders.len() <= pid {
            self.senders.resize(pid + 1, Vec::new());
        }
        &mut self.senders[pid]
    }
}

impl<R: SimRng> Protocol<R> for FaultyTransport {
    fn java_class(&self) -> &'static str {
        "peersim.transport.FaultyTransport"
    }

    fn clone_node(&mut self, _from: NodeId) {}

    fn clone_into(&mut self, _from: NodeId, _to: NodeId) {}

    fn on_kill(&mut self, node: NodeId) {
        for sender in self.senders.iter_mut().filter_map(|senders| senders.get_mut(node.slot())) {
            sender.bursts.clear();
        }
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        Some(self)
    }

    fn counts_traffic(&self) -> bool {
        true
    }
}

impl<R: SimRng> Transport<R> for FaultyTransport {
    fn send(
        &mut self,
        src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        sim.count_sent(self.pid, msg.as_ref());
        let senders = self.senders(pid);
        if senders.len() <= src.slot() {
            senders.resize(sim.network.slots(), Sender::NEW);
        }
        let sender = &mut self.senders[pid][src.slot()];
        match self.model.fate(sender, pid, sim.network.id(src), sim.network.id(dest)) {
            Fate::Lost => {
                sim.count_lost(self.pid, src, dest, msg.as_ref(), pid);
                Ok(())
            }
            Fate::Once => sim.send(self.over, src, dest, msg, pid),
            Fate::Twice => {
                let copy = msg.duplicate()?;
                sim.count_duplicated(self.pid, msg.as_ref());
                sim.send(self.over, src, dest, msg, pid)?;
                sim.send(self.over, src, dest, copy, pid)
            }
        }
    }

    fn latency(&mut self, src: NodeId, dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        sim.latency(self.over, src, dest)
    }
}

/// Prints and reports the [`Traffic`](crate::Traffic) of the transport `protocol` since the start:
/// the time, then the number and total size of the messages `sent`, `lost` and `duplicated`.
pub struct TrafficObserver {
    prefix: String,
    pid: Pid,
}

impl TrafficObserver {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let name = format!("{prefix}.protocol");
        let pid = sim.config.get_pid(&name)? as Pid;
        if sim.traffic(pid).is_none() {
            let class = sim.protocols.get(pid)?.java_class();
            return Err(SimError::illegal_parameter(
                name,
                format!("{class} counts no messages. A FaultyTransport over a transport does"),
            ));
        }
        Ok(TrafficObserver { prefix: prefix.to_string(), pid })
    }
}

impl<R: SimRng> Control<R> for TrafficObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let traffic = sim.traffic(self.pid).unwrap_or_default();
        let columns = [
            ("sent", traffic.sent.messages),
            ("sent_size", traffic.sent.size),
            ("lost", traffic.lost.messages),
            ("lost_size", traffic.lost.size),
            ("duplicated", traffic.duplicated.messages),
            ("duplicated_size", traffic.duplicated.size),
        ];
        let numbers = columns.map(|(_, value)| value.to_string()).join(" ");
        sim.println(format_args!("{}: {} {numbers}", self.prefix, sim.time()));
        sim.report(&self.prefix, columns.map(|(name, value)| (name, value.into())));
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(seed: i64, drop: f64, burst: Burst) -> Model {
        Model { seed, pid: 1, drop, maxdrop: drop, links: HashMap::new(), burst: Some(burst), duplicate: 0.0 }
    }

    /// Whether each of `n` messages over one link is lost.
    fn losses(model: &Model, n: usize) -> Vec<bool> {
        let mut sender = Sender::NEW;
        (0..n).map(|_| matches!(model.fate(&mut sender, 2, 5, 9), Fate::Lost)).collect()
    }

    fn near(value: f64, expected: f64, error: f64) {
        assert!((value - expected).abs() < 4.0 * error, "{value}, expected {expected} with error {error}");
    }

    /// Gilbert, "Capacity of a burst-noise channel" (1960), and Elliott (1963): with `start` p,
    /// `stop` r and the loss g outside of bursts and b in them, p/(p+r) of the messages are in a
    /// burst, so (r g + p b)/(p+r) are lost. If all messages of a burst are lost and no others,
    /// the runs of lost messages are geometric with mean 1/r, and those between with mean 1/p.
    #[test]
    fn bursts_follow_the_model_of_gilbert_and_elliott() {
        const N: usize = 1_000_000;
        for (seed, (p, r, g, b)) in [
            (0.02, 0.25, 0.0, 1.0),
            (0.001, 0.05, 0.0, 1.0),
            (0.3, 0.9, 0.0, 1.0),
            (0.01, 0.1, 0.005, 0.6),
        ].into_iter().enumerate() {
            let lost = losses(&model(seed as i64, g, Burst { start: p, stop: r, drop: b }), N);
            let share = p / (p + r);
            let rate = (r * g + p * b) / (p + r);
            // two messages at distance k have the covariance (b - g)² share (1 - share) (1 - p - r)^k
            let memory: f64 = 1.0 - p - r;
            let between = (b - g).powi(2) * share * (1.0 - share) * 2.0 * memory / (1.0 - memory);
            let error = ((rate * (1.0 - rate) + between) / N as f64).sqrt();
            near(lost.iter().filter(|&&lost| lost).count() as f64 / N as f64, rate, error);

            if (g, b) == (0.0, 1.0) {
                let runs: Vec<_> = lost.chunk_by(|a, b| a == b).collect();
                // the first and the last one are cut off
                for (kind, stop) in [(true, r), (false, p)] {
                    let runs = runs[1..runs.len() - 1].iter().filter(|run| run[0] == kind);
                    let lengths: Vec<f64> = runs.map(|run| run.len() as f64).collect();
                    let n = lengths.len() as f64;
                    let deviation = (1.0 - stop).sqrt() / stop;
                    near(lengths.iter().sum::<f64>() / n, 1.0 / stop, deviation / n.sqrt());
                    let single = lengths.iter().filter(|&&length| length == 1.0).count() as f64;
                    near(single / n, stop, (stop * (1.0 - stop) / n).sqrt());
                }
            }
        }
    }

    #[test]
    fn a_new_link_can_be_in_a_burst() {
        const LINKS: i64 = 100_000;
        let model = model(7, 0.0, Burst { start: 0.02, stop: 0.08, drop: 1.0 });
        let mut sender = Sender::NEW;
        let lost = (0..LINKS).filter(|&to| matches!(model.fate(&mut sender, 2, 5, to), Fate::Lost)).count();
        near(lost as f64 / LINKS as f64, 0.2, (0.2 * 0.8 / LINKS as f64).sqrt());
    }

    #[test]
    fn the_streams_of_senders_and_protocols_differ() {
        let model = model(7, 0.5, Burst { start: 0.5, stop: 0.5, drop: 0.5 });
        let first = |pid, from| {
            let mut sender = Sender::NEW;
            (0..64).map(|_| matches!(model.fate(&mut sender, pid, from, 9), Fate::Lost)).collect::<Vec<_>>()
        };
        assert_eq!(first(2, 5), first(2, 5));
        assert_ne!(first(2, 5), first(3, 5));
        assert_ne!(first(2, 5), first(2, 6));
    }
}
