use crate::network::NodeId;
use peersim_kernel::prefetch::prefetch;

/// Words before the neighbors in a row: the length and the Java capacity.
const HEADER: usize = 2;
/// A cache line. Rows start on a multiple of `STEP` in it, so that the shortest ones never
/// cross into the next.
const LINE: usize = 16;
const STEP: usize = 8;
/// Limits what the short lists can waste when an eighth of the nodes have very long ones.
const MAX_WIDTH: usize = 64;
const NULL: u32 = u32::MAX;

/// The neighbor lists of all nodes in one table with a row per slot, so that the length and
/// the neighbors are read from adjacent memory. A list that does not fit its row is in
/// `spilled`, and the row holds its index there.
pub(super) struct NeighborLists {
    /// The rows, with `LINE` words around them for the alignment.
    words: Vec<u32>,
    /// Where the first row starts.
    start: usize,
    width: usize,
    can_widen: bool,
    spilled: Vec<Vec<u32>>,
    /// Unused entries of `spilled`.
    free: Vec<u32>,
}

impl NeighborLists {
    /// One empty list, the prototype's.
    pub fn new(capacity: u32) -> Self {
        let mut lists = NeighborLists {
            words: vec![0; LINE],
            start: 0,
            width: STEP,
            can_widen: true,
            spilled: Vec::new(),
            free: Vec::new(),
        };
        lists.resize(STEP);
        lists.set_capacity(NodeId::PROTOTYPE, Some(capacity));
        lists
    }

    #[inline]
    fn row(&self, node: NodeId) -> usize {
        self.start + node.slot() * self.width
    }

    /// Starts loading the row, but not a list outside of it.
    #[inline]
    pub fn prefetch(&self, node: NodeId) {
        let row = self.row(node);
        for i in (0..self.width).step_by(LINE) {
            prefetch(&self.words, row + i);
        }
    }

    fn nodes(&self) -> usize {
        (self.words.len() - LINE) / self.width
    }

    /// Makes room for `words` words of rows and keeps the rows there are.
    fn resize(&mut self, words: usize) {
        let rows = self.start..self.start + self.words.len() - LINE;
        self.words.resize(words + LINE, 0);
        // a larger allocation can have another alignment
        self.start = self.words.as_ptr().align_offset(4 * LINE) % LINE;
        if self.start != rows.start {
            self.words.copy_within(rows, self.start);
        }
    }

    #[inline]
    fn slice(&self, node: NodeId) -> &[u32] {
        let row = &self.words[self.row(node)..][..self.width];
        let len = row[0] as usize;
        if len <= self.width - HEADER {
            &row[HEADER..][..len]
        } else {
            &self.spilled[row[HEADER] as usize]
        }
    }

    #[inline]
    pub fn len(&self, node: NodeId) -> usize {
        self.words[self.row(node)] as usize
    }

    #[inline]
    pub fn get(&self, node: NodeId, i: usize) -> NodeId {
        NodeId(self.slice(node)[i])
    }

    pub fn iter(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.slice(node).iter().map(|&n| NodeId(n))
    }

    pub fn contains(&self, node: NodeId, neighbor: NodeId) -> bool {
        self.slice(node).contains(&neighbor.0)
    }

    /// Length of the Java array, `None` if it is null.
    #[inline]
    pub fn capacity(&self, node: NodeId) -> Option<u32> {
        Some(self.words[self.row(node) + 1]).filter(|&c| c != NULL)
    }

    pub fn set_capacity(&mut self, node: NodeId, capacity: Option<u32>) {
        let row = self.row(node);
        self.words[row + 1] = capacity.unwrap_or(NULL);
    }

    pub fn push(&mut self, node: NodeId, neighbor: NodeId) {
        let (start, len) = (self.row(node), self.len(node));
        let row = &mut self.words[start..][..self.width];
        row[0] += 1;
        if let Some(entry) = row[HEADER..].get_mut(len) {
            *entry = neighbor.0;
        } else if len > self.width - HEADER {
            self.spilled[row[HEADER] as usize].push(neighbor.0);
        } else {
            let list = [&row[HEADER..], &[neighbor.0]].concat();
            self.words[start + HEADER] = self.spill(list);
            if self.can_widen && 8 * (self.spilled.len() - self.free.len()) > self.nodes() {
                self.widen();
            }
        }
    }

    /// Frees what a list outside the rows has allocated beyond its length.
    pub fn shrink(&mut self, node: NodeId) {
        if self.len(node) > self.width - HEADER {
            let index = self.words[self.row(node) + HEADER];
            self.spilled[index as usize].shrink_to_fit();
        }
    }

    pub fn clear(&mut self, node: NodeId) {
        let start = self.row(node);
        if self.len(node) > self.width - HEADER {
            let index = self.words[start + HEADER];
            self.spilled[index as usize] = Vec::new();
            self.free.push(index);
        }
        self.words[start] = 0;
    }

    /// Appends a copy of the list of `from`.
    pub fn push_clone(&mut self, from: NodeId) {
        let to = NodeId(self.nodes() as u32);
        self.resize((to.slot() + 1) * self.width);
        self.copy(from, to);
    }

    pub fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.clear(to);
        self.copy(from, to);
    }

    fn copy(&mut self, from: NodeId, to: NodeId) {
        let (source, target) = (self.row(from), self.row(to));
        self.words.copy_within(source..source + self.width, target);
        if self.len(from) > self.width - HEADER {
            self.words[target + HEADER] = self.spill(self.slice(from).to_vec());
        }
    }

    fn spill(&mut self, list: Vec<u32>) -> u32 {
        if let Some(index) = self.free.pop() {
            self.spilled[index as usize] = list;
            return index;
        }
        self.spilled.push(list);
        self.spilled.len() as u32 - 1
    }

    /// Widens the rows until nine tenths of the lists fit. That is more than it takes to call
    /// this, so that a few lists that keep growing do not widen the rows step by step.
    #[cold]
    fn widen(&mut self) {
        let (old, nodes) = (self.width, self.nodes());
        let mut width = old;
        while 10 * self.spilled.iter().filter(|l| l.len() > width - HEADER).count() > nodes {
            width += STEP;
        }
        self.can_widen = width <= MAX_WIDTH;
        if !self.can_widen {
            return;
        }
        self.resize(nodes * width);
        self.width = width;
        for node in (0..nodes).rev() {
            let (from, row) = (self.start + node * old, self.start + node * width);
            self.words.copy_within(from..from + old, row);
            let len = self.words[row] as usize;
            if len > old - HEADER && len <= width - HEADER {
                let index = self.words[row + HEADER];
                let list = std::mem::take(&mut self.spilled[index as usize]);
                self.words[row + HEADER..][..len].copy_from_slice(&list);
                self.free.push(index);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peersim_javarand::{JavaRandom, RandomSource};

    #[test]
    fn matches_a_vec_per_node() {
        let mut rng = JavaRandom::new(1);
        for longest in [6, 20, 60, 90] {
            let mut lists = NeighborLists::new(10);
            let mut model = vec![(Vec::new(), Some(10))];
            for step in 0..20_000 {
                let mut pick = || rng.next_int_bound(model.len() as i32) as usize;
                let (from, to) = (pick(), pick());
                let (source, target) = (NodeId(from as u32), NodeId(to as u32));
                match rng.next_int_bound(100) {
                    0 => {
                        lists.push_clone(source);
                        model.push(model[from].clone());
                    }
                    1 if from != to => {
                        lists.clone_into(source, target);
                        model[to] = model[from].clone();
                    }
                    2 => {
                        lists.clear(target);
                        lists.set_capacity(target, None);
                        model[to] = (Vec::new(), None);
                    }
                    _ if model[to].0.len() < longest || step % 50 == 0 => {
                        lists.push(target, NodeId(step));
                        lists.set_capacity(target, Some(step));
                        model[to].0.push(NodeId(step));
                        model[to].1 = Some(step);
                    }
                    _ => {}
                }
                for node in [from, to, model.len() - 1] {
                    let (id, (list, capacity)) = (NodeId(node as u32), &model[node]);
                    assert_eq!(lists.len(id), list.len());
                    assert!(lists.iter(id).eq(list.iter().copied()));
                    assert_eq!(lists.capacity(id), *capacity);
                }
            }
            for (node, (list, _)) in model.iter().enumerate() {
                assert!(lists.iter(NodeId(node as u32)).eq(list.iter().copied()));
            }
            assert!(lists.width > STEP || longest == 6);
            assert_eq!(lists.words.as_ptr().wrapping_add(lists.start) as usize % 64, 0);
        }
    }

    #[test]
    fn a_few_long_lists_do_not_widen_the_rows() {
        let mut lists = NeighborLists::new(10);
        for _ in 1..100 {
            lists.push_clone(NodeId::PROTOTYPE);
        }
        let mut fill = |nodes: std::ops::RangeInclusive<u32>, len| {
            for node in nodes {
                (0..len).for_each(|n| lists.push(NodeId(node), NodeId(n)));
            }
            (lists.width, lists.spilled.len() - lists.free.len())
        };
        assert_eq!(fill(1..=9, 1000), (STEP, 9));
        assert_eq!(fill(10..=12, 14), (STEP, 12));
        assert_eq!(fill(13..=30, 14), (2 * STEP, 9));
        assert_eq!(fill(31..=40, 100), (2 * STEP, 19));
        assert!(lists.iter(NodeId(9)).eq((0..1000).map(NodeId)));
        lists.shrink(NodeId(9));
        let index = lists.words[lists.row(NodeId(9)) + HEADER];
        assert_eq!(lists.spilled[index as usize].capacity(), 1000);
        lists.clear(NodeId(9));
        lists.clone_into(NodeId(1), NodeId(9));
        assert_eq!(lists.get(NodeId(9), 999), NodeId(999));
        assert_eq!(lists.spilled.len() - lists.free.len(), 19);
    }
}
