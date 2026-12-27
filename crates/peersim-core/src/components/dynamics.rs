//! `peersim.dynamics`: the `WireGraph` family, `DynamicNetwork`, `RandNI` and `StarNI`.

use super::java_round;
use super::wave3_graph::overlay::{catch, throw, OverlayWire};
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, NodeInitializer, Pid};
use crate::sim::{Sim, SimRng};
use peersim_graph::Graph;

/// The parameters every `WireGraph` subclass reads.
pub struct WireGraph {
    pid: Option<Pid>,
    pack: bool,
    undir: bool,
}

impl WireGraph {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let protocol = format!("{prefix}.protocol");
        Ok(WireGraph {
            pid: if sim.config.contains(&protocol) {
                Some(sim.config.get_pid(&protocol)? as Pid)
            } else {
                None
            },
            pack: sim.config.contains(&format!("{prefix}.pack")),
            undir: sim.config.contains(&format!("{prefix}.undir"))
                | sim.config.contains(&format!("{prefix}.undirected")),
        })
    }

    /// `WireGraph.execute` around the subclass's `wire`, which gets the generator as well.
    pub fn execute<R: SimRng>(
        &self,
        sim: &mut Sim<R>,
        wire: impl FnOnce(&mut OverlayWire<R>, &mut R) -> SimResult<()>,
    ) -> SimResult<bool> {
        let Some(pid) = self.pid else {
            return Err(SimError::runtime(
                "Neither a protocol, nor a graph is specified.",
            ));
        };
        if sim.network.java_size() == 0 {
            return Ok(false);
        }
        let (mut graph, rng) = OverlayWire::split(sim, pid, !self.undir);
        catch(|| wire(&mut graph, rng))??;
        if self.pack {
            let linkable = sim.protocols.linkable_mut(pid)?;
            for &node in sim.network.nodes() {
                linkable.pack(node);
            }
        }
        Ok(false)
    }
}

/// What a `WireGraph` subclass adds: its own parameters, read after the shared ones, and
/// its `wire`.
pub trait Wiring: Sized {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self>;
    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()>;
}

/// A `WireGraph` subclass as a control.
pub struct Wire<W> {
    base: WireGraph,
    wiring: W,
}

impl<W: Wiring> Wire<W> {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Wire {
            base: WireGraph::new(prefix, sim)?,
            wiring: W::new(prefix, sim)?,
        })
    }
}

impl<R: SimRng, W: Wiring> Control<R> for Wire<W> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        self.base.execute(sim, |g, rng| self.wiring.wire(g, rng))
    }
}

fn int<R: SimRng>(prefix: &str, parameter: &str, sim: &Sim<R>) -> SimResult<i32> {
    Ok(sim.config.get_int(&format!("{prefix}.{parameter}"))?)
}

/// Gives every node `k` random out-links.
pub type WireKOut = Wire<KOut>;
pub struct KOut(i32);

impl Wiring for KOut {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        int(prefix, "k", sim).map(KOut)
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()> {
        peersim_graph::wire_k_out(g, self.0, rng);
        Ok(())
    }
}

/// Gives every node links to and from `k` random nodes, whatever `undir` says. All such graphs are
/// (almost) equally likely. See [`peersim_graph::wire_regular_random`].
pub type WireRegularRandom = Wire<RegularRandom>;
pub struct RegularRandom {
    k: i32,
    parameter: String,
}

impl Wiring for RegularRandom {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(RegularRandom {
            k: int(prefix, "k", sim)?,
            parameter: format!("{prefix}.k"),
        })
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()> {
        peersim_graph::wire_regular_random(g, self.k, rng)
            .map_err(|message| SimError::illegal_parameter(&self.parameter, message))
    }
}

pub struct RingLattice(i32);

impl Wiring for RingLattice {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        int(prefix, "k", sim).map(RingLattice)
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, _: &mut R) -> SimResult<()> {
        peersim_graph::wire_ring_lattice(g, self.0);
        Ok(())
    }
}

/// Watts-Strogatz.
pub struct Ws {
    k: i32,
    beta: f64,
}

impl Wiring for Ws {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(Ws {
            k: int(prefix, "k", sim)?,
            beta: sim.config.get_double(&format!("{prefix}.beta"))?,
        })
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()> {
        peersim_graph::wire_ws(g, self.k, self.beta, rng);
        Ok(())
    }
}

/// Barabasi-Albert.
pub struct ScaleFreeBA(i32);

impl Wiring for ScaleFreeBA {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        int(prefix, "k", sim).map(ScaleFreeBA)
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()> {
        peersim_graph::try_wire_scale_free_ba(g, self.0, rng).map_err(|size| {
            SimError::java("java.lang.NegativeArraySizeException", size.to_string())
        })
    }
}

/// Dorogovtsev-Mendes: a clique, then every new node joins both ends of `k` random edges.
pub struct ScaleFreeDM {
    k: i32,
    compat_1_0_5: bool,
}

/// `links[len*2] = from; links[len*2+1] = to; len++` on an `int[size]`.
fn push_link(links: &mut Vec<(i32, i32)>, size: usize, from: i32, to: i32) {
    if 2 * links.len() >= size {
        throw(SimError::index_out_of_bounds(2 * links.len() as i64, size));
    }
    links.push((from, to));
}

impl Wiring for ScaleFreeDM {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(ScaleFreeDM {
            k: int(prefix, "k", sim)?,
            compat_1_0_5: sim.compat_1_0_5,
        })
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()> {
        let k = self.k;
        let nodes = g.size();
        let size = 4i32.wrapping_mul(k).wrapping_mul(nodes);
        if size < 0 {
            return Err(SimError::java(
                "java.lang.NegativeArraySizeException",
                size.to_string(),
            ));
        }
        let size = size as usize;
        let mut links = Vec::with_capacity(size / 2);
        let clique = k.max(3);
        for i in 0..clique {
            for j in 0..clique {
                if i != j {
                    g.set_edge(i, j);
                    g.set_edge(j, i);
                    // the original records each of these edges twice
                    if i < j || self.compat_1_0_5 {
                        push_link(&mut links, size, i, j);
                    }
                }
            }
        }
        for i in clique..nodes {
            let known = links.len();
            for _ in 0..k {
                if self.compat_1_0_5 {
                    // links j to m, which it already is, instead of to i
                    let (m, j) = links[rng.next_int_bound(links.len() as i32) as usize];
                    g.set_edge(i, m);
                    g.set_edge(m, i);
                    g.set_edge(j, m);
                    g.set_edge(m, j);
                    push_link(&mut links, size, i, m);
                    push_link(&mut links, size, j, m);
                    continue;
                }
                let (m, j) = links[rng.next_int_bound(known as i32) as usize];
                for end in [m, j] {
                    if !links[known..].contains(&(i, end)) {
                        g.set_edge(i, end);
                        g.set_edge(end, i);
                        push_link(&mut links, size, i, end);
                    }
                }
            }
        }
        Ok(())
    }
}

pub struct Star;

impl Wiring for Star {
    fn new<R: SimRng>(_: &str, _: &Sim<R>) -> SimResult<Self> {
        Ok(Star)
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, _: &mut R) -> SimResult<()> {
        peersim_graph::wire_star(g);
        Ok(())
    }
}

pub struct RegRootedTree(i32);

impl Wiring for RegRootedTree {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        int(prefix, "k", sim).map(RegRootedTree)
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, _: &mut R) -> SimResult<()> {
        peersim_graph::wire_reg_rooted_tree(g, self.0);
        Ok(())
    }
}

/// Reads a neighbour list: per line a node and up to `k` of its neighbours.
pub struct FromFile {
    file: String,
    k: i32,
}

/// `Integer.parseInt`.
fn parse_int(token: &str) -> SimResult<i32> {
    token.parse().map_err(|_| {
        SimError::java(
            "java.lang.NumberFormatException",
            format!("For input string: \"{token}\""),
        )
    })
}

impl Wiring for FromFile {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(FromFile {
            file: sim.config.get_string(&format!("{prefix}.file"))?,
            k: sim.config.get_int_or(&format!("{prefix}.k"), i32::MAX)?,
        })
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, _: &mut R) -> SimResult<()> {
        let bytes = std::fs::read(&self.file).map_err(|e| {
            SimError::runtime(format!(
                "java.io.FileNotFoundException: {} ({e})",
                self.file
            ))
        })?;
        let size = g.size();
        let mut was_out_of_range = false;
        for line in String::from_utf8_lossy(&bytes).split(['\n', '\r']) {
            if line.starts_with('#') {
                continue;
            }
            let mut tokens = line
                .split([' ', '\t', '\x0C'])
                .filter(|token| !token.is_empty());
            let Some(from) = tokens.next() else { continue };
            let from = parse_int(from)?;
            if from < 0 || from >= size {
                was_out_of_range = true;
                continue;
            }
            for token in tokens.take(self.k.max(0) as usize) {
                let to = parse_int(token)?;
                if to < 0 || to >= size {
                    was_out_of_range = true;
                } else {
                    g.set_edge(from, to);
                }
            }
        }
        if was_out_of_range {
            eprintln!(
                "WireFromFile warning: in {} some nodes were out of range and so ignored.",
                self.file
            );
        }
        Ok(())
    }
}

/// `WireByMethod`: the wiring method is looked up by name, in Java through reflection. The
/// methods known here are all that the classpath of PeerSim 1.0.5 has with an accepted
/// signature (conformance/fuzz/tools/WiringMethods.java lists them): those of
/// `peersim.graph.GraphFactory`, the default class, and two that are no wiring methods.
pub enum ByMethod {
    /// `GraphAlgorithms.clustering(Graph, int)`.
    Clustering(i32),
    /// `Thread.holdsLock(Object)`, which `ProcessManager` inherits.
    HoldsLock,
    RingLattice(i32),
    Ws(i32, f64),
    KOut(i32),
    Star,
    RegRootedTree(i32),
    Hypercube,
    ScaleFreeBA(i32),
}

const GRAPH_FACTORY: &str = "peersim.graph.GraphFactory";

impl Wiring for ByMethod {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        // whatever the lookup throws is rethrown wrapped in a RuntimeException
        let wrapped = |e: SimError| match e {
            SimError::Config(_) => SimError::runtime(e.to_string()),
            e => e,
        };
        let class_key = format!("{prefix}.class");
        let class = if sim.config.is_checking()
            && (sim.compat_1_0_5 || sim.config.contains(&class_key))
        {
            match sim.class_name(&class_key) {
                Err(SimError::Config(e)) => sim.config.check_result(Err(e), String::new())?,
                result => result?,
            }
        } else if sim.config.contains(&class_key) {
            sim.class_name(&class_key).map_err(wrapped)?
        } else {
            GRAPH_FACTORY.to_string()
        };
        let method = sim.config.get_string_or(&format!("{prefix}.method"), "wire");
        if class.is_empty() {
            return Err(SimError::runtime(
                "java.lang.NullPointerException: Cannot invoke \"java.lang.Class.getMethods()\" because \"<parameter1>\" is null",
            ));
        }
        let no_such_method = |message: String| {
            SimError::runtime(format!("java.lang.NoSuchMethodException: {message}"))
        };
        let arg = |i: u32| int(prefix, &format!("arg{i}"), sim);
        match (class.as_str(), method.as_str()) {
            (GRAPH_FACTORY, _) => {}
            ("peersim.graph.GraphAlgorithms", "clustering") => {
                return Ok(ByMethod::Clustering(arg(1)?))
            }
            ("peersim.rangesim.ProcessManager", "holdsLock") => return Ok(ByMethod::HoldsLock),
            // no other class has a method that is accepted; the message is the one for a
            // name the class does not have
            _ => {
                let simple = class.rsplit(['.', '$']).next().unwrap_or_default();
                return Err(no_such_method(format!(
                    "No method {method} in class {simple}"
                )));
            }
        }
        Ok(match method.as_str() {
            "wireRingLattice" => ByMethod::RingLattice(arg(1)?),
            "wireWS" => ByMethod::Ws(
                arg(1)?,
                sim.config.get_double(&format!("{prefix}.arg2"))?,
            ),
            "wireKOut" => ByMethod::KOut(arg(1)?),
            "wireStar" => ByMethod::Star,
            "wireRegRootedTree" => ByMethod::RegRootedTree(arg(1)?),
            "wireHypercube" => ByMethod::Hypercube,
            "wireScaleFreeBA" => ByMethod::ScaleFreeBA(arg(1)?),
            // the public methods GraphFactory has besides: `main` and those of Object
            "wait" => {
                return Err(no_such_method(
                    "Multiple methods called wait in class GraphFactory".into(),
                ))
            }
            "equals" => {
                return Err(no_such_method(
                    "equals of class GraphFactory is not a valid graph wiring method; \
                     it is not static"
                        .into(),
                ))
            }
            "main" | "toString" | "hashCode" | "getClass" | "notify" | "notifyAll" => {
                return Err(no_such_method(format!(
                    "{method} of class GraphFactory is not a valid graph wiring method, \
                     it has to have peersim.graph.Graph as first argument type"
                )))
            }
            _ => {
                return Err(no_such_method(format!(
                    "No method {method} in class GraphFactory"
                )))
            }
        })
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, rng: &mut R) -> SimResult<()> {
        // an exception of the reflective call is rethrown wrapped
        catch(|| match *self {
            ByMethod::Clustering(i) => {
                if g.directed() {
                    throw(SimError::illegal_argument("graph is directed"));
                }
                peersim_graph::clustering(g, i, true);
            }
            ByMethod::HoldsLock => {}
            ByMethod::RingLattice(k) => peersim_graph::wire_ring_lattice(g, k),
            ByMethod::Ws(k, p) => peersim_graph::wire_ws(g, k, p, rng),
            ByMethod::KOut(k) => peersim_graph::wire_k_out(g, k, rng),
            ByMethod::Star => peersim_graph::wire_star(g),
            ByMethod::RegRootedTree(k) => peersim_graph::wire_reg_rooted_tree(g, k),
            ByMethod::Hypercube => peersim_graph::wire_hypercube(g),
            ByMethod::ScaleFreeBA(k) => {
                if let Err(error) = ScaleFreeBA(k).wire(g, rng) {
                    throw(error);
                }
            }
        })
        .map_err(|_| SimError::runtime("java.lang.reflect.InvocationTargetException"))
    }
}

/// Adds or removes nodes.
pub struct DynamicNetwork<R: SimRng> {
    add: f64,
    /// The part of a node that rounding has left out so far, negative if it added too much.
    carry: f64,
    compat_1_0_5: bool,
    substitute: bool,
    minsize: i32,
    maxsize: i32,
    inits: Vec<Box<dyn NodeInitializer<R>>>,
}

impl<R: SimRng> DynamicNetwork<R> {
    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let add = sim.config.get_double(&format!("{prefix}.add"))?;
        let substitute = sim.config.contains(&format!("{prefix}.substitute"));
        let inits = sim.new_node_initializers(&format!("{prefix}.init"))?;
        Ok(DynamicNetwork {
            add,
            carry: 0.0,
            compat_1_0_5: sim.compat_1_0_5,
            substitute,
            inits,
            maxsize: sim
                .config
                .get_int_or(&format!("{prefix}.maxsize"), i32::MAX)?,
            minsize: sim.config.get_int_or(&format!("{prefix}.minsize"), 0)?,
        })
    }
}

impl<R: SimRng> Control<R> for DynamicNetwork<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let add = self.add;
        let size = sim.network.java_size();
        if add == 0.0 {
            return Ok(false);
        }
        if !self.substitute
            && ((self.maxsize <= size && add > 0.0) || (self.minsize >= size && add < 0.0))
        {
            return Ok(false);
        }
        let exact = self.carry
            + if add.abs() < 1.0 {
                add.abs() * f64::from(size)
            } else {
                add.abs()
            };
        let mut rounded = java_round(exact);
        if !self.compat_1_0_5 {
            self.carry = exact - rounded as f64;
            if self.substitute {
                rounded = rounded.min(size.into());
            }
        }
        let (mut toadd, mut toremove) = (0, 0);
        if add > 0.0 {
            toadd = rounded as i32;
            if !self.substitute && toadd > self.maxsize.wrapping_sub(size) {
                toadd = self.maxsize.wrapping_sub(size);
            }
            if self.substitute {
                toremove = toadd;
            }
        } else if add < 0.0 {
            toremove = rounded as i32;
            if !self.substitute && toremove > size - self.minsize {
                toremove = size - self.minsize;
            }
            if self.substitute {
                toadd = toremove;
            }
        }
        for _ in 0..toremove {
            let size = sim.network.java_size();
            let victim = sim.rng.next_int_bound(size) as usize;
            sim.remove_node(victim)?;
        }
        for _ in 0..toadd {
            let node = sim.clone_node(NodeId::PROTOTYPE)?;
            for init in &mut self.inits {
                init.initialize(node, sim)?;
            }
            sim.network.add(node)?;
        }
        Ok(false)
    }
}

/// Links a new node to `k` random nodes.
pub struct RandNI {
    pid: Pid,
    k: i32,
    pack: bool,
}

impl RandNI {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(RandNI {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
            k: sim.config.get_int(&format!("{prefix}.k"))?,
            pack: sim.config.contains(&format!("{prefix}.pack")),
        })
    }
}

impl<R: SimRng> NodeInitializer<R> for RandNI {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        let size = sim.network.size();
        if size == 0 {
            return Ok(());
        }
        let linkable = sim.protocols.linkable_mut(self.pid)?;
        for _ in 0..self.k {
            let r = sim.rng.next_int_bound(size as i32) as usize;
            linkable.add_neighbor(node, sim.network.get(r), &sim.network, &sim.state)?;
        }
        if self.pack {
            linkable.pack(node);
        }
        Ok(())
    }
}

/// Links a new node to one fixed node, the first of the network that is up.
pub struct StarNI {
    pid: Pid,
    pack: bool,
    center: Option<NodeId>,
}

impl StarNI {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(StarNI {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
            pack: sim.config.contains(&format!("{prefix}.pack")),
            center: None,
        })
    }
}

impl<R: SimRng> NodeInitializer<R> for StarNI {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        if sim.network.size() == 0 {
            return Ok(());
        }
        let mut i = 0;
        let old = self.center;
        while self.center.is_none_or(|c| !sim.network.is_up(c)) && i < sim.network.size() {
            self.center = Some(sim.network.get(i));
            i += 1;
        }
        let Some(center) = self.center else {
            return Ok(());
        };
        if old != self.center {
            old.into_iter().for_each(|n| sim.network.unpin(n));
            sim.network.pin(center);
        }
        let linkable = sim.protocols.linkable_mut(self.pid)?;
        linkable.add_neighbor(node, center, &sim.network, &sim.state)?;
        if self.pack {
            linkable.pack(node);
        }
        Ok(())
    }
}
