//! `peersim.core.OverlayGraph` as a [`peersim_graph::Graph`], and the undirected views
//! `GraphObserver` builds on it.
//!
//! `Graph` methods cannot return errors, so what Java throws from inside one travels as an
//! unwinding [`SimError`]: run graph code inside [`catch`].

pub use crate::error::{catch, throw};
use crate::error::SimError;
use crate::network::{Network, NodeId};
use crate::protocol::{Linkable, Pid};
use crate::sim::{Protocols, Sim, SimRng, State};
use peersim_graph::Graph;

fn null_pointer() -> SimError {
    SimError::Java {
        class: "java.lang.NullPointerException",
        message: None,
    }
}

fn unsupported_operation() -> ! {
    throw(SimError::Java {
        class: "java.lang.UnsupportedOperationException",
        message: None,
    })
}

/// `Network.node[i]`: the array has the network's capacity and is null past its size.
pub(super) fn node(network: &Network, i: i32) -> NodeId {
    if i < 0 || i as usize >= network.capacity() {
        throw(SimError::index_out_of_bounds(i.into(), network.capacity()));
    }
    if i as usize >= network.size() {
        throw(null_pointer());
    }
    network.get(i as usize)
}

/// The read side of `OverlayGraph`. The protocol is cast to `Linkable` on each use, as in
/// the original, so a protocol that is no `Linkable` fails only when an edge is looked at.
pub struct Overlay<'a, R: SimRng> {
    protocols: &'a Protocols<R>,
    network: &'a Network,
    pid: Pid,
}

impl<'a, R: SimRng> Overlay<'a, R> {
    pub fn new(sim: &'a Sim<R>, pid: Pid) -> Self {
        Overlay {
            protocols: &sim.protocols,
            network: &sim.network,
            pid,
        }
    }

    fn linkable(&self) -> &'a dyn Linkable {
        self.protocols.linkable(self.pid).unwrap_or_else(|e| throw(e))
    }

    /// Number of neighbours whatever their state.
    pub fn full_degree(&self, i: i32) -> i32 {
        let node = node(self.network, i);
        if !self.network.is_up(node) {
            return 0;
        }
        self.linkable().degree(node, self.network) as i32
    }

    fn up_neighbours(&self, from: NodeId, degree: usize) -> impl Iterator<Item = NodeId> + 'a {
        let (network, linkable) = (self.network, self.linkable());
        (0..degree)
            .map(move |k| linkable.neighbor(from, k, network))
            .filter(move |&n| network.is_up(n))
    }
}

impl<R: SimRng> Graph for Overlay<'_, R> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        let (from, to) = (node(self.network, i), node(self.network, j));
        self.linkable().contains(from, to, self.network)
            && self.network.is_up(to)
            && self.network.is_up(from)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        let node = node(self.network, i);
        // the original asks for the degree of a down node too, which throws if it was killed
        let degree = self.linkable().degree(node, self.network);
        if !self.network.is_up(node) {
            return Vec::new();
        }
        self.up_neighbours(node, degree)
            .map(|n| self.network.index(n))
            .collect()
    }

    fn size(&self) -> i32 {
        self.network.java_size()
    }

    fn directed(&self) -> bool {
        true
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unreachable!("observers do not wire; wiring goes through OverlayWire")
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported_operation()
    }

    fn degree(&self, i: i32) -> i32 {
        let node = node(self.network, i);
        if !self.network.is_up(node) {
            return 0;
        }
        self.up_neighbours(node, self.linkable().degree(node, self.network)).count() as i32
    }
}

/// `OverlayGraph` for wiring: `set_edge` adds links, in both directions unless `directed`.
pub struct OverlayWire<'a, R: SimRng> {
    pub protocols: &'a mut Protocols<R>,
    pub network: &'a Network,
    state: &'a State,
    pid: Pid,
    directed: bool,
}

impl<'a, R: SimRng> OverlayWire<'a, R> {
    /// The graph, and the generator next to it for the wiring methods that draw.
    pub fn split(sim: &'a mut Sim<R>, pid: Pid, directed: bool) -> (Self, &'a mut R) {
        let graph = OverlayWire {
            protocols: &mut sim.protocols,
            network: &sim.network,
            state: &sim.state,
            pid,
            directed,
        };
        (graph, &mut sim.rng)
    }

    fn read(&self) -> Overlay<'_, R> {
        Overlay {
            protocols: self.protocols,
            network: self.network,
            pid: self.pid,
        }
    }

    fn add_neighbor(&mut self, from: NodeId, to: NodeId) -> bool {
        self.protocols
            .linkable_mut(self.pid)
            .and_then(|l| l.add_neighbor(from, to, self.network, self.state))
            .unwrap_or_else(|e| throw(e))
    }
}

impl<R: SimRng> Graph for OverlayWire<'_, R> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.read().is_edge(i, j)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        self.read().neighbours(i)
    }

    fn size(&self) -> i32 {
        self.network.java_size()
    }

    fn directed(&self) -> bool {
        true
    }

    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        if !self.directed {
            let (from, to) = (node(self.network, j), node(self.network, i));
            self.add_neighbor(from, to);
        }
        let (from, to) = (node(self.network, i), node(self.network, j));
        self.add_neighbor(from, to)
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported_operation()
    }

    fn degree(&self, i: i32) -> i32 {
        self.read().degree(i)
    }
}

/// What `ConstUndirGraph` and `FastUndirGraph` store when they are built: the incoming edges
/// that have no reverse and, for the fast one, the adjacency triangle. `GraphObserver` keeps
/// it between observers, so it can be older than the overlay it is combined with.
pub struct UndirSnapshot {
    incoming: Vec<Vec<i32>>,
    triangle: Option<Vec<Vec<u64>>>,
}

pub(crate) fn array_len(size: i32) -> usize {
    usize::try_from(size).unwrap_or_else(|_| {
        throw(SimError::java("java.lang.NegativeArraySizeException", size.to_string()))
    })
}

impl UndirSnapshot {
    pub fn new<G: Graph>(g: &G, fast: bool) -> Self {
        let max = array_len(g.size());
        let mut incoming = vec![Vec::new(); max];
        let mut triangle = fast.then(|| vec![Vec::new(); max]);
        for i in 0..max as i32 {
            for j in g.neighbours(i) {
                if !g.is_edge(j, i) {
                    incoming[j as usize].push(i);
                }
                if let Some(triangle) = &mut triangle {
                    let (row, bit) = (i.max(j) as usize, i.min(j) as usize);
                    let words = &mut triangle[row];
                    if words.len() <= bit / 64 {
                        words.resize(bit / 64 + 1, 0);
                    }
                    words[bit / 64] |= 1 << (bit % 64);
                }
            }
        }
        UndirSnapshot { incoming, triangle }
    }

    fn incoming(&self, i: i32) -> &[i32] {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.incoming.get(i))
            .unwrap_or_else(|| throw(SimError::index_out_of_bounds(i.into(), self.incoming.len())))
    }
}

/// A [`UndirSnapshot`] over the overlay as it is now.
pub struct UndirView<'a, R: SimRng> {
    pub g: Overlay<'a, R>,
    pub snapshot: &'a UndirSnapshot,
}

impl<R: SimRng> Graph for UndirView<'_, R> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        let Some(triangle) = &self.snapshot.triangle else {
            return self.g.is_edge(i, j) || self.g.is_edge(j, i);
        };
        let (row, bit) = (i.max(j), i.min(j));
        if row as usize >= triangle.len() || bit < 0 {
            throw(SimError::index_out_of_bounds(
                if bit < 0 { bit } else { row }.into(),
                triangle.len(),
            ));
        }
        triangle[row as usize]
            .get(bit as usize / 64)
            .is_some_and(|w| w >> (bit % 64) & 1 == 1)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        let mut result = self.g.neighbours(i);
        result.extend_from_slice(self.snapshot.incoming(i));
        result
    }

    fn size(&self) -> i32 {
        self.g.size()
    }

    fn directed(&self) -> bool {
        false
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported_operation()
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported_operation()
    }

    fn degree(&self, i: i32) -> i32 {
        self.g.degree(i) + self.snapshot.incoming(i).len() as i32
    }
}
