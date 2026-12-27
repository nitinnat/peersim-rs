//! `peersim.core.Network` and the node part of `GeneralNode`.

use crate::error::{SimError, SimResult};
use peersim_javarand::RandomSource;
use peersim_kernel::prefetch::prefetch;
pub use peersim_trace::FailState;

/// A node. It stays valid, and keeps naming the same node, while the node moves around in
/// the [`Network`] and after the node is removed, like a Java `Node` reference. Protocol
/// columns are indexed by [`NodeId::slot`]. The slot of a dead node that nothing refers to
/// any more can go to a new node; see `Sim::reuse_slots`. Every experiment starts over, so a
/// `NodeId` means nothing in the next one. The order is that of the slots, not of creation.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct NodeId(pub(crate) u32);

impl NodeId {
    /// `Network.prototype`.
    pub const PROTOTYPE: NodeId = NodeId(0);

    /// The key for what a component keeps per node. It stays the same for as long as the node
    /// exists, unlike [`Network::index`].
    #[inline(always)]
    pub fn slot(self) -> usize {
        self.0 as usize
    }
}

/// Fewer loose nodes than this are not worth a collection.
const MIN_LOOSE: usize = 1024;

#[derive(Debug)]
pub struct Network {
    /// Network position to node, `Network.node[0..len]`.
    order: Vec<NodeId>,
    capacity: usize,
    /// By slot: `GeneralNode.index`.
    index: Vec<i32>,
    /// By slot: `GeneralNode.failstate`.
    fail: Vec<FailState>,
    /// By slot: `GeneralNode.ID`.
    ids: Vec<i64>,
    /// Slots of nodes that nothing refers to.
    free: Vec<NodeId>,
    /// Nodes held outside the columns and the queue.
    pinned: Vec<NodeId>,
    /// Nodes killed or cloned but not added since the last collection, and how many make the
    /// next one worth its cost.
    loose: usize,
    collect_at: usize,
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
            ids: Vec::new(),
            free: Vec::new(),
            pinned: Vec::new(),
            loose: 0,
            collect_at: MIN_LOOSE,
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
        self.ids.clear();
        self.free.clear();
        self.pinned.clear();
        self.loose = 0;
        self.collect_at = MIN_LOOSE;
        self.capacity = capacity;
    }

    /// The node part of `new GeneralNode` and of `GeneralNode.clone`.
    pub(crate) fn new_slot(&mut self) -> NodeId {
        let id = self.next_id;
        self.next_id += 1;
        self.loose += 1;
        if let Some(node) = self.free.pop() {
            self.index[node.slot()] = -1;
            self.fail[node.slot()] = FailState::Ok;
            self.ids[node.slot()] = id;
            return node;
        }
        let node = NodeId(self.index.len() as u32);
        self.index.push(-1);
        self.fail.push(FailState::Ok);
        self.ids.push(id);
        node
    }

    /// `Object.clone` copies these fields too.
    pub(crate) fn copy_fields(&mut self, from: NodeId, to: NodeId) {
        self.index[to.slot()] = self.index[from.slot()];
        self.fail[to.slot()] = self.fail[from.slot()];
    }

    /// Keeps the slot of `node` from being reused until [`Network::unpin`] or the end of the
    /// experiment, for a component that remembers the node between calls.
    pub fn pin(&mut self, node: NodeId) {
        self.pinned.push(node);
    }

    /// Takes back one [`Network::pin`].
    pub fn unpin(&mut self, node: NodeId) {
        if let Some(i) = self.pinned.iter().position(|&n| n == node) {
            self.pinned.swap_remove(i);
        }
    }

    pub(crate) fn mark_dead(&mut self, node: NodeId) {
        self.index[node.slot()] = -1;
        self.fail[node.slot()] = FailState::Dead;
        self.loose += 1;
    }

    #[inline]
    pub(crate) fn collection_due(&self) -> bool {
        self.loose >= self.collect_at
    }

    /// Frees the slots of nodes that cannot be reached from `roots`, the pinned nodes or the
    /// nodes in the network. `refs` visits the nodes that the state of a node refers to.
    pub(crate) fn collect(
        &mut self,
        roots: Vec<NodeId>,
        refs: impl Fn(NodeId, &mut dyn FnMut(NodeId)),
    ) {
        let mut reached = vec![false; self.slots()];
        let mut pending = Vec::new();
        let mut visit = |node: NodeId, pending: &mut Vec<NodeId>| {
            if !std::mem::replace(&mut reached[node.slot()], true) {
                pending.push(node);
            }
        };
        let work = self.slots().max(roots.len());
        for &node in roots.iter().chain(&self.pinned).chain(&self.order) {
            visit(node, &mut pending);
        }
        while let Some(node) = pending.pop() {
            refs(node, &mut |n| visit(n, &mut pending));
        }
        self.free = (0..self.slots() as u32)
            .rev()
            .map(NodeId)
            .filter(|n| !reached[n.slot()])
            .collect();
        self.loose = 0;
        self.collect_at = (work - self.free.len()).max(MIN_LOOSE);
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

    /// Number of slots, the prototype's included: the length every protocol column has.
    pub fn slots(&self) -> usize {
        self.index.len()
    }

    /// Changes with every new node.
    pub(crate) fn created(&self) -> i64 {
        self.next_id
    }

    #[inline]
    pub fn id(&self, node: NodeId) -> i64 {
        self.ids[node.slot()]
    }

    /// `Node.getIndex`: the position in the network, -1 for the prototype, for a dead node
    /// and for a clone of these. A clone keeps the index of its original until it is added.
    ///
    /// **The index of a node changes** when [`Sim::remove_node`](crate::Sim::remove_node) moves
    /// the last node into the place of the removed one, and when the network is shuffled or
    /// sorted. Use [`NodeId::slot`] to keep data per node.
    #[inline]
    pub fn index(&self, node: NodeId) -> i32 {
        self.index[node.slot()]
    }

    #[inline]
    pub fn fail_state(&self, node: NodeId) -> FailState {
        self.fail[node.slot()]
    }

    #[inline]
    pub(crate) fn prefetch(&self, node: NodeId) {
        prefetch(&self.fail, node.slot());
    }

    #[inline]
    pub fn is_up(&self, node: NodeId) -> bool {
        self.fail[node.slot()] == FailState::Ok
    }

    /// `setFailState` for `OK` and `DOWN`, without telling the protocols. `Sim::set_up` does the
    /// same and runs their hooks. Killing a node needs the protocols as well; see `Sim::kill`.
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
        self.loose = self.loose.saturating_sub(1);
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
