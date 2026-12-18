//! `peersim.core.Network` and the node part of `GeneralNode`.

use crate::error::{SimError, SimResult};
use javarand::RandomSource;
pub use pstrace::FailState;

/// A node. It stays valid, and keeps naming the same node, while the node moves around in
/// the [`Network`] and after the node is removed, like a Java `Node` reference. Protocol
/// columns are indexed by [`NodeId::slot`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct NodeId(u32);

impl NodeId {
    /// `Network.prototype`.
    pub const PROTOTYPE: NodeId = NodeId(0);

    #[inline(always)]
    pub fn slot(self) -> usize {
        self.0 as usize
    }
}

/// Slots are handed out in creation order and are not reused within an experiment, so a
/// node's Java ID is its slot plus the ID of the experiment's prototype.
#[derive(Debug)]
pub struct Network {
    /// Network position to node, `Network.node[0..len]`.
    order: Vec<NodeId>,
    capacity: usize,
    /// By slot: `GeneralNode.index`.
    index: Vec<i32>,
    /// By slot: `GeneralNode.failstate`.
    fail: Vec<FailState>,
    id_base: i64,
    /// `GeneralNode.counterID`, which outlives experiments.
    next_id: i64,
    /// Java sets len before cloning. A negative len can persist with an explicit capacity.
    declared: Option<i32>,
}

impl Default for Network {
    fn default() -> Self {
        Network {
            order: Vec::new(),
            capacity: 0,
            index: Vec::new(),
            fail: Vec::new(),
            id_base: -1,
            next_id: -1,
            declared: None,
        }
    }
}

impl Network {
    /// Forgets all nodes; the next [`Network::new_slot`] is the prototype's.
    pub(crate) fn clear(&mut self, capacity: usize) {
        self.order.clear();
        self.index.clear();
        self.fail.clear();
        self.capacity = capacity;
        self.id_base = self.next_id;
    }

    /// The node part of `new GeneralNode` and of `GeneralNode.clone`.
    pub(crate) fn new_slot(&mut self) -> NodeId {
        let node = NodeId(self.index.len() as u32);
        self.index.push(-1);
        self.fail.push(FailState::Ok);
        self.next_id += 1;
        node
    }

    pub(crate) fn mark_dead(&mut self, node: NodeId) {
        self.index[node.slot()] = -1;
        self.fail[node.slot()] = FailState::Dead;
    }

    #[inline]
    pub fn size(&self) -> usize {
        self.declared.map_or(self.order.len(), |n| n.max(0) as usize)
    }

    pub fn java_size(&self) -> i32 {
        self.declared.unwrap_or(self.order.len() as i32)
    }

    pub(crate) fn declare_size(&mut self, size: Option<i32>) {
        self.declared = size;
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// `Network.get`. Panics past the end, where Java gives `null` or throws.
    #[inline]
    pub fn get(&self, index: usize) -> NodeId {
        self.order[index]
    }

    /// `Network.get(index)` where the result is used at once: the array has the network's
    /// capacity and is null past its size.
    pub fn at(&self, index: i64) -> SimResult<NodeId> {
        if index < 0 || index >= self.capacity as i64 {
            return Err(SimError::index_out_of_bounds(index, self.capacity));
        }
        self.order
            .get(index as usize)
            .copied()
            .ok_or_else(|| SimError::null_pointer("Network.get gave null"))
    }

    /// The nodes in network order.
    pub fn nodes(&self) -> &[NodeId] {
        &self.order
    }

    /// Number of slots in use, the prototype's included: the length every protocol column has.
    pub fn slots(&self) -> usize {
        self.index.len()
    }

    #[inline]
    pub fn id(&self, node: NodeId) -> i64 {
        self.id_base + node.0 as i64
    }

    /// `Node.getIndex`: the position in the network, -1 for the prototype, for a dead node
    /// and for a clone that was not added yet.
    #[inline]
    pub fn index(&self, node: NodeId) -> i32 {
        self.index[node.slot()]
    }

    #[inline]
    pub fn fail_state(&self, node: NodeId) -> FailState {
        self.fail[node.slot()]
    }

    #[inline]
    pub fn is_up(&self, node: NodeId) -> bool {
        self.fail[node.slot()] == FailState::Ok
    }

    /// `setFailState` for `OK` and `DOWN`. Killing a node needs the protocols as well; see
    /// `Sim::kill`.
    pub fn set_up(&mut self, node: NodeId, up: bool) -> SimResult<()> {
        let state = &mut self.fail[node.slot()];
        if *state == FailState::Dead {
            return Err(SimError::java(
                "java.lang.IllegalStateException",
                "Cannot change fail state: node is already DEAD",
            ));
        }
        *state = if up { FailState::Ok } else { FailState::Down };
        Ok(())
    }

    pub fn add(&mut self, node: NodeId) -> SimResult<()> {
        if let Some(index) = self.declared.filter(|&n| n < 0) {
            return Err(SimError::index_out_of_bounds(index.into(), self.capacity));
        }
        if self.order.len() == self.capacity {
            self.capacity = 3 * self.capacity / 2 + 1;
        }
        self.index[node.slot()] = self.order.len() as i32;
        self.order.push(node);
        Ok(())
    }

    pub(crate) fn pop(&mut self) -> Option<NodeId> {
        self.order.pop()
    }

    pub fn swap(&mut self, i: usize, j: usize) {
        self.order.swap(i, j);
        self.index[self.order[j].slot()] = j as i32;
        self.index[self.order[i].slot()] = i as i32;
    }

    pub fn shuffle<R: RandomSource + ?Sized>(&mut self, rng: &mut R) {
        for i in (2..=self.order.len()).rev() {
            self.swap(i - 1, rng.next_int_bound(i as i32) as usize);
        }
    }

    /// `Network.sort`; like `Arrays.sort` on objects it is stable.
    pub fn sort_by(&mut self, compare: impl FnMut(&NodeId, &NodeId) -> std::cmp::Ordering) {
        self.order.sort_by(compare);
        for (i, node) in self.order.iter().enumerate() {
            self.index[node.slot()] = i as i32;
        }
    }
}
