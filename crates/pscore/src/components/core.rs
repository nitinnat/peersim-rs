//! `peersim.core`: `IdleProtocol` and `OverlayGraph`.

use crate::error::{throw, SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::protocol::{CdProtocol, Linkable, Pid, Protocol};
use crate::sim::{Protocols, Sim, SimRng, State};

/// A static list of neighbours per node.
pub struct IdleProtocol {
    neighbors: Vec<Vec<NodeId>>,
    compat_1_0_5: bool,
    /// Length of the Java array. In 1.0.5 it grows by half and so never grows from 0 or 1. `None`
    /// after `onKill`, which sets the array to null.
    capacity: Vec<Option<usize>>,
}

const NULL_NEIGHBORS: &str = "Cannot read the array length because \"this.neighbors\" is null";

impl IdleProtocol {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let capacity = sim.config.get_int_or(&format!("{prefix}.capacity"), 10)?;
        if capacity < 0 {
            return Err(SimError::java(
                "java.lang.NegativeArraySizeException",
                capacity.to_string(),
            ));
        }
        Ok(IdleProtocol {
            neighbors: vec![Vec::new()],
            compat_1_0_5: sim.compat_1_0_5,
            capacity: vec![Some(capacity as usize)],
        })
    }
}

impl<R: SimRng> Protocol<R> for IdleProtocol {
    fn java_class(&self) -> &'static str {
        "peersim.core.IdleProtocol"
    }

    fn clone_node(&mut self, from: NodeId) {
        let list = self.neighbors[from.slot()].clone();
        self.neighbors.push(list);
        self.capacity.push(self.capacity[from.slot()]);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.neighbors[to.slot()] = self.neighbors[from.slot()].clone();
        self.capacity[to.slot()] = self.capacity[from.slot()];
    }

    fn node_refs(&self, node: NodeId, visit: &mut dyn FnMut(NodeId)) {
        self.neighbors[node.slot()].iter().for_each(|&n| visit(n));
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn on_kill(&mut self, node: NodeId) {
        self.neighbors[node.slot()] = Vec::new();
        self.capacity[node.slot()] = None;
    }

    fn linkable(&self) -> Option<&dyn Linkable> {
        Some(self)
    }

    fn linkable_mut(&mut self) -> Option<&mut dyn Linkable> {
        Some(self)
    }
}

impl Linkable for IdleProtocol {
    #[inline]
    fn degree(&self, node: NodeId, _: &Network) -> usize {
        self.neighbors[node.slot()].len()
    }

    #[inline]
    fn neighbor(&self, node: NodeId, i: usize, _: &Network) -> NodeId {
        if self.capacity[node.slot()].is_none() {
            throw(SimError::null_pointer(
                "Cannot load from object array because \"this.neighbors\" is null",
            ));
        }
        self.neighbors[node.slot()][i]
    }

    fn add_neighbor(
        &mut self,
        node: NodeId,
        neighbor: NodeId,
        _: &Network,
        _: &State,
    ) -> SimResult<bool> {
        let list = &mut self.neighbors[node.slot()];
        if list.contains(&neighbor) {
            return Ok(false);
        }
        let Some(capacity) = &mut self.capacity[node.slot()] else {
            return Err(SimError::null_pointer(NULL_NEIGHBORS));
        };
        if list.len() == *capacity {
            *capacity = 3 * *capacity / 2;
            if !self.compat_1_0_5 {
                *capacity = (*capacity).max(list.len() + 1);
            } else if list.len() == *capacity {
                return Err(SimError::index_out_of_bounds(list.len() as i64, *capacity));
            }
        }
        list.push(neighbor);
        Ok(true)
    }

    fn contains(&self, node: NodeId, neighbor: NodeId, _: &Network) -> bool {
        self.neighbors[node.slot()].contains(&neighbor)
    }

    fn pack(&mut self, node: NodeId) {
        let Some(capacity) = &mut self.capacity[node.slot()] else {
            throw(SimError::null_pointer(NULL_NEIGHBORS));
        };
        *capacity = self.neighbors[node.slot()].len();
        self.neighbors[node.slot()].shrink_to_fit();
    }
}

/// `peersim.core.OverlayGraph`: the network seen as a graph over network positions, with the
/// links of one `Linkable` protocol as edges. Nodes that are not up have no edges.
#[derive(Clone, Copy, Debug)]
pub struct OverlayGraph {
    pub pid: Pid,
    /// If false, `set_edge` adds the reverse link as well.
    pub wire_directed: bool,
}

impl OverlayGraph {
    pub fn new(pid: Pid) -> Self {
        OverlayGraph {
            pid,
            wire_directed: true,
        }
    }

    pub fn set_edge<R: SimRng>(&self, sim: &mut Sim<R>, i: usize, j: usize) -> SimResult<bool> {
        let (from, to) = (sim.network.get(i), sim.network.get(j));
        let linkable = sim.protocols.linkable_mut(self.pid)?;
        if !self.wire_directed {
            linkable.add_neighbor(to, from, &sim.network, &sim.state)?;
        }
        linkable.add_neighbor(from, to, &sim.network, &sim.state)
    }

    pub fn is_edge<R: SimRng>(&self, sim: &Sim<R>, i: usize, j: usize) -> SimResult<bool> {
        let (from, to) = (sim.network.get(i), sim.network.get(j));
        Ok(sim
            .protocols
            .linkable(self.pid)?
            .contains(from, to, &sim.network)
            && sim.network.is_up(to)
            && sim.network.is_up(from))
    }

    /// The network positions of the neighbours of `i` that are up, in link order.
    pub fn neighbours<R: SimRng>(
        &self,
        protocols: &Protocols<R>,
        network: &Network,
        i: usize,
    ) -> SimResult<Vec<i32>> {
        let node = network.get(i);
        let linkable = protocols.linkable(self.pid)?;
        if !network.is_up(node) {
            return Ok(Vec::new());
        }
        Ok((0..linkable.degree(node, network))
            .map(|k| linkable.neighbor(node, k, network))
            .filter(|&n| network.is_up(n))
            .map(|n| network.index(n))
            .collect())
    }

    /// Number of neighbours that are up.
    pub fn degree<R: SimRng>(&self, sim: &Sim<R>, i: usize) -> SimResult<usize> {
        let node = sim.network.get(i);
        if !sim.network.is_up(node) {
            return Ok(0);
        }
        let linkable = sim.protocols.linkable(self.pid)?;
        Ok((0..linkable.degree(node, &sim.network))
            .filter(|&k| sim.network.is_up(linkable.neighbor(node, k, &sim.network)))
            .count())
    }

    /// Number of neighbours whatever their state.
    pub fn full_degree<R: SimRng>(&self, sim: &Sim<R>, i: usize) -> SimResult<usize> {
        let node = sim.network.get(i);
        if !sim.network.is_up(node) {
            return Ok(0);
        }
        Ok(sim.protocols.linkable(self.pid)?.degree(node, &sim.network))
    }
}

/// `OracleIdleProtocol`: every node has the whole network as neighbours, itself included.
pub struct OracleIdleProtocol;

impl<R: SimRng> Protocol<R> for OracleIdleProtocol {
    fn java_class(&self) -> &'static str {
        "peersim.core.OracleIdleProtocol"
    }

    fn clone_node(&mut self, _from: NodeId) {}

    fn clone_into(&mut self, _from: NodeId, _to: NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn linkable(&self) -> Option<&dyn Linkable> {
        Some(self)
    }

    fn linkable_mut(&mut self) -> Option<&mut dyn Linkable> {
        Some(self)
    }
}

impl Linkable for OracleIdleProtocol {
    fn degree(&self, _: NodeId, network: &Network) -> usize {
        network.size()
    }

    fn neighbor(&self, _: NodeId, i: usize, network: &Network) -> NodeId {
        network.get(i)
    }

    fn add_neighbor(&mut self, _: NodeId, _: NodeId, _: &Network, _: &State) -> SimResult<bool> {
        Err(SimError::Java {
            class: "java.lang.UnsupportedOperationException",
            message: None,
        })
    }

    fn contains(&self, _: NodeId, neighbor: NodeId, network: &Network) -> bool {
        network.index(neighbor) >= 0
    }

    fn pack(&mut self, _: NodeId) {}
}
