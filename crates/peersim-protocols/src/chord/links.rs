//! What a node knows of the ring.

use peersim_core::NodeId;

/// How far `to` is from `from` in the direction of the ring.
pub(super) fn distance(from: u64, to: u64) -> u64 {
    to.wrapping_sub(from)
}

/// Whether `id` lies between the other two, which do not count. From a node to itself is the
/// whole ring.
pub(super) fn between(from: u64, id: u64, to: u64) -> bool {
    id != from && distance(from, id) <= distance(from, to).wrapping_sub(1)
}

/// The next node of a lookup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hop {
    pub node: NodeId,
    /// It is the successor of the key, and not only closer to it.
    pub last: bool,
}

#[derive(Clone, Default)]
pub(super) struct Links {
    pub predecessor: Option<NodeId>,
    /// Empty if the node is alone in its ring.
    pub successors: Vec<NodeId>,
    /// By number. Finger `i` is the successor of the ID 2^i after that of the node. Those that
    /// are the first successor anyway are left out.
    pub fingers: Vec<(u8, NodeId)>,
    /// The last other node of the ring, if it has failed and left this one alone.
    pub lost: Option<NodeId>,
}

impl Links {
    /// The number of the first finger that is not the first successor.
    pub fn first_finger(own: u64, successor: u64) -> u8 {
        (64 - distance(own, successor).leading_zeros()) as u8
    }

    /// Replaces the successors by those `nodes` that are in the order of the ring.
    pub fn set_successors(
        &mut self,
        nodes: impl IntoIterator<Item = NodeId>,
        most: usize,
        own: u64,
        key: impl Fn(NodeId) -> u64,
    ) {
        let mut last = 0;
        self.successors = nodes
            .into_iter()
            .take_while(|&node| {
                let before = std::mem::replace(&mut last, distance(own, key(node)));
                last > before
            })
            .take(most)
            .collect();
    }

    pub fn set_finger(&mut self, i: u8, node: NodeId) {
        match self.fingers.binary_search_by_key(&i, |f| f.0) {
            Ok(at) => self.fingers[at].1 = node,
            Err(at) => self.fingers.insert(at, (i, node)),
        }
    }

    /// Where a lookup of `target` goes from here. `None` if all nodes that could follow are in `avoid`.
    pub fn next(&self, own: NodeId, target: u64, avoid: &[NodeId], key: impl Fn(NodeId) -> u64) -> Option<Hop> {
        let own_key = key(own);
        if self.successors.is_empty() || target == own_key {
            return Some(Hop { node: own, last: true });
        }
        let usable = |node: &NodeId| !avoid.contains(node);
        let to_target = distance(own_key, target);
        if let Some(successor) = self.successors.iter().copied().find(usable) {
            if to_target <= distance(own_key, key(successor)) {
                return Some(Hop { node: successor, last: true });
            }
        }
        let fingers = self.fingers.iter().map(|&(_, node)| node);
        let known = self.successors.iter().copied().chain(fingers).filter(usable);
        let (_, node) = known
            .map(|node| (distance(own_key, key(node)), node))
            .filter(|&(ahead, _)| ahead < to_target)
            .max_by_key(|&(ahead, _)| ahead)?;
        Some(Hop { node, last: false })
    }

    /// Forgets a node that does not answer. If it was the last successor, another known node
    /// takes its place.
    pub fn remove(&mut self, node: NodeId) {
        self.fingers.retain(|&(_, finger)| finger != node);
        self.predecessor = self.predecessor.filter(|&predecessor| predecessor != node);
        if self.successors != [node] {
            self.successors.retain(|&successor| successor != node);
        } else {
            self.successors = self.fingers.first().map(|f| f.1).or(self.predecessor).into_iter().collect();
            self.lost = Some(node).filter(|_| self.successors.is_empty());
        }
    }

    pub fn visit(&self, visit: &mut dyn FnMut(NodeId)) {
        self.predecessor.into_iter().chain(self.lost).for_each(&mut *visit);
        self.successors.iter().copied().for_each(&mut *visit);
        self.fingers.iter().for_each(|f| visit(f.1));
    }
}
