//! `peersim.core`: `IdleProtocol` and `OverlayGraph`.

use super::neighbor_lists::NeighborLists;
use crate::error::{throw, SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::protocol::{CdProtocol, Linkable, Pid, Protocol};
use crate::sim::{Protocols, Sim, SimRng, State};

/// A static list of neighbours per node.
pub struct IdleProtocol {
    neighbors: NeighborLists,
    compat_1_0_5: bool,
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
            neighbors: NeighborLists::new(capacity as u32),
            compat_1_0_5: sim.compat_1_0_5,
        })
    }
}

impl<R: SimRng> Protocol<R> for IdleProtocol {
    fn java_class(&self) -> &'static str {
        "peersim.core.IdleProtocol"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.neighbors.push_clone(from);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.neighbors.clone_into(from, to);
    }

    fn node_refs(&self, node: NodeId, visit: &mut dyn FnMut(NodeId)) {
        self.neighbors.iter(node).for_each(visit);
    }

    fn prefetch(&self, node: NodeId) {
        self.neighbors.prefetch(node);
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn on_kill(&mut self, node: NodeId) {
        self.neighbors.clear(node);
        self.neighbors.set_capacity(node, None);
    }

    fn linkable(&self) -> Option<&dyn Linkable> {
        Some(self)
    }

    fn shared_linkable(&self) -> Option<&(dyn Linkable + Sync)> {
        Some(self)
    }

    fn linkable_mut(&mut self) -> Option<&mut dyn Linkable> {
        Some(self)
    }
}

impl Linkable for IdleProtocol {
    #[inline]
    fn degree(&self, node: NodeId, _: &Network) -> usize {
        self.neighbors.len(node)
    }

    #[inline]
    fn neighbor(&self, node: NodeId, i: usize, _: &Network) -> NodeId {
        if self.neighbors.capacity(node).is_none() {
            throw(SimError::null_pointer(
                "Cannot load from object array because \"this.neighbors\" is null",
            ));
        }
        self.neighbors.get(node, i)
    }

    fn add_neighbor(
        &mut self,
        node: NodeId,
        neighbor: NodeId,
        _: &Network,
        _: &State,
    ) -> SimResult<bool> {
        if self.neighbors.contains(node, neighbor) {
            return Ok(false);
        }
        let Some(capacity) = self.neighbors.capacity(node) else {
            return Err(SimError::null_pointer(NULL_NEIGHBORS));
        };
        let (len, capacity) = (self.neighbors.len(node), capacity as usize);
        if len == capacity {
            // grows by half in 1.0.5, and so never from 0 or 1
            let mut capacity = 3 * capacity / 2;
            if !self.compat_1_0_5 {
                capacity = capacity.max(len + 1);
            } else if len == capacity {
                return Err(SimError::index_out_of_bounds(len as i64, capacity));
            }
            self.neighbors.set_capacity(node, Some(capacity as u32));
        }
        self.neighbors.push(node, neighbor);
        Ok(true)
    }

    fn contains(&self, node: NodeId, neighbor: NodeId, _: &Network) -> bool {
        self.neighbors.contains(node, neighbor)
    }

    fn pack(&mut self, node: NodeId) {
        if self.neighbors.capacity(node).is_none() {
            throw(SimError::null_pointer(NULL_NEIGHBORS));
        }
        self.neighbors.set_capacity(node, Some(self.neighbors.len(node) as u32));
        self.neighbors.shrink(node);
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
        let degree = linkable.degree(node, network);
        if !network.is_up(node) {
            return Ok(Vec::new());
        }
        Ok((0..degree)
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

    fn shared_linkable(&self) -> Option<&(dyn Linkable + Sync)> {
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
