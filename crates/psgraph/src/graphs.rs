use std::collections::HashMap;
use std::hash::Hash;

use crate::jcoll::JavaHashSet;
use crate::Graph;

fn unsupported() -> ! {
    panic!("UnsupportedOperationException")
}

fn check_index(ok: bool) {
    if !ok {
        panic!("IndexOutOfBoundsException");
    }
}

/// The part of `java.util.BitSet` the package uses.
#[derive(Clone, Debug, Default)]
pub(crate) struct BitSet(Vec<u64>);

impl BitSet {
    pub(crate) fn get(&self, i: i32) -> bool {
        check_index(i >= 0);
        self.0
            .get(i as usize / 64)
            .is_some_and(|w| w >> (i % 64) & 1 == 1)
    }

    pub(crate) fn set(&mut self, i: i32) {
        check_index(i >= 0);
        let word = i as usize / 64;
        if word >= self.0.len() {
            self.0.resize(word + 1, 0);
        }
        self.0[word] |= 1 << (i % 64);
    }

    pub(crate) fn clear(&mut self, i: i32) {
        check_index(i >= 0);
        if let Some(w) = self.0.get_mut(i as usize / 64) {
            *w &= !(1 << (i % 64));
        }
    }

    pub(crate) fn cardinality(&self) -> i32 {
        self.0.iter().map(|w| w.count_ones() as i32).sum()
    }
}

/// Neighbour sets are Java `HashSet`s, so neighbour order is Java's hash order. A graph made with
/// [`NeighbourListGraph::new`] grows through [`NeighbourListGraph::add_node`]; one made with
/// [`NeighbourListGraph::with_size`] has a fixed size and no node objects.
#[derive(Clone, Debug)]
pub struct NeighbourListGraph<T = ()> {
    nodes: Option<(Vec<T>, HashMap<T, i32>)>,
    neighbors: Vec<JavaHashSet>,
    directed: bool,
}

impl NeighbourListGraph {
    pub fn with_size(size: i32, directed: bool) -> Self {
        if size < 0 {
            panic!("IllegalArgumentException: Illegal Capacity: {size}");
        }
        Self {
            nodes: None,
            neighbors: vec![JavaHashSet::new(); size as usize],
            directed,
        }
    }
}

impl<T: Hash + Eq + Clone> NeighbourListGraph<T> {
    pub fn new(directed: bool) -> Self {
        Self {
            nodes: Some((Vec::new(), HashMap::new())),
            neighbors: Vec::new(),
            directed,
        }
    }

    /// Returns the index of the node for `o`, adding it if it is new.
    pub fn add_node(&mut self, o: T) -> i32 {
        let (nodes, index) = self.nodes.as_mut().expect("NullPointerException");
        if let Some(&i) = index.get(&o) {
            return i;
        }
        let i = nodes.len() as i32;
        nodes.push(o.clone());
        self.neighbors.push(JavaHashSet::new());
        index.insert(o, i);
        i
    }
}

impl<T> NeighbourListGraph<T> {
    /// `getNode`: `None` for a fixed-size graph.
    pub fn node(&self, i: i32) -> Option<&T> {
        self.nodes.as_ref().map(|(nodes, _)| &nodes[i as usize])
    }
}

impl<T> Graph for NeighbourListGraph<T> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.neighbors[i as usize].contains(j)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        self.neighbors[i as usize].to_vec()
    }

    fn size(&self) -> i32 {
        self.neighbors.len() as i32
    }

    fn directed(&self) -> bool {
        self.directed
    }

    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        let ret = self.neighbors[i as usize].add(j);
        if ret && !self.directed {
            self.neighbors[j as usize].add(i);
        }
        ret
    }

    fn clear_edge(&mut self, i: i32, j: i32) -> bool {
        let ret = self.neighbors[i as usize].remove(j);
        if ret && !self.directed {
            self.neighbors[j as usize].remove(i);
        }
        ret
    }

    fn degree(&self, i: i32) -> i32 {
        self.neighbors[i as usize].len() as i32
    }
}

#[derive(Clone, Debug)]
pub struct BitMatrixGraph {
    sets: Vec<BitSet>,
    directed: bool,
}

impl BitMatrixGraph {
    pub fn new(n: i32, directed: bool) -> Self {
        if n < 0 {
            panic!("IllegalArgumentException: Illegal Capacity: {n}");
        }
        Self {
            sets: vec![BitSet::default(); n as usize],
            directed,
        }
    }

    // The original compares with `>`, so an index equal to the size passes this check.
    fn check(&self, i: i32, j: i32) {
        check_index(i <= self.size() && j <= self.size() && i >= 0 && j >= 0);
    }
}

impl Graph for BitMatrixGraph {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.sets[i as usize].get(j)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        let neighb = &self.sets[i as usize];
        let mut result = JavaHashSet::new();
        for j in 0..self.size() {
            if neighb.get(j) {
                result.add(j);
            }
        }
        result.to_vec()
    }

    fn size(&self) -> i32 {
        self.sets.len() as i32
    }

    fn directed(&self) -> bool {
        self.directed
    }

    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        self.check(i, j);
        let old = self.sets[i as usize].get(j);
        self.sets[i as usize].set(j);
        if !old && !self.directed {
            self.sets[j as usize].set(i);
        }
        !old
    }

    // The original clears (i,j) twice and leaves (j,i) set in an undirected graph.
    fn clear_edge(&mut self, i: i32, j: i32) -> bool {
        self.check(i, j);
        let old = self.sets[i as usize].get(j);
        self.sets[i as usize].clear(j);
        old
    }

    fn degree(&self, i: i32) -> i32 {
        self.sets[i as usize].cardinality()
    }
}

// `ConstUndirGraph(g)` allocates `in` only for a directed `g` but fills it regardless, so an
// undirected `g` with at least one node is a NullPointerException.
fn incoming<G: Graph + ?Sized>(g: &G) -> Option<Vec<Vec<i32>>> {
    let max = g.size();
    if g.directed() {
        if max < 0 {
            panic!("NegativeArraySizeException: {max}");
        }
        Some(vec![Vec::new(); max as usize])
    } else if max > 0 {
        panic!("NullPointerException")
    } else {
        None
    }
}

/// Undirected view that stores the incoming edges at construction.
pub struct ConstUndirGraph<'a, G: ?Sized> {
    g: &'a G,
    incoming: Option<Vec<Vec<i32>>>,
}

impl<'a, G: Graph + ?Sized> ConstUndirGraph<'a, G> {
    pub fn new(g: &'a G) -> Self {
        let mut incoming = incoming(g);
        for i in 0..g.size() {
            for j in g.neighbours(i) {
                if !g.is_edge(j, i) {
                    incoming.as_mut().unwrap()[j as usize].push(i);
                }
            }
        }
        Self { g, incoming }
    }
}

fn const_neighbours<G: Graph + ?Sized>(
    g: &G,
    incoming: &Option<Vec<Vec<i32>>>,
    i: i32,
) -> Vec<i32> {
    let mut result = g.neighbours(i);
    if let Some(incoming) = incoming {
        result.extend_from_slice(&incoming[i as usize]);
    }
    result
}

fn const_degree<G: Graph + ?Sized>(g: &G, incoming: &Option<Vec<Vec<i32>>>, i: i32) -> i32 {
    g.degree(i)
        + incoming
            .as_ref()
            .map_or(0, |incoming| incoming[i as usize].len() as i32)
}

impl<G: Graph + ?Sized> Graph for ConstUndirGraph<'_, G> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.g.is_edge(i, j) || self.g.is_edge(j, i)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        const_neighbours(self.g, &self.incoming, i)
    }

    fn size(&self) -> i32 {
        self.g.size()
    }

    fn directed(&self) -> bool {
        false
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn degree(&self, i: i32) -> i32 {
        const_degree(self.g, &self.incoming, i)
    }
}

/// [`ConstUndirGraph`] with `is_edge` answered from a stored triangle matrix.
pub struct FastUndirGraph<'a, G: ?Sized> {
    g: &'a G,
    incoming: Option<Vec<Vec<i32>>>,
    triangle: Vec<BitSet>,
}

impl<'a, G: Graph + ?Sized> FastUndirGraph<'a, G> {
    pub fn new(g: &'a G) -> Self {
        let mut incoming = incoming(g);
        let max = g.size();
        let mut triangle = vec![BitSet::default(); max.max(0) as usize];
        for i in 0..max {
            for j in g.neighbours(i) {
                if !g.is_edge(j, i) {
                    incoming.as_mut().unwrap()[j as usize].push(i);
                }
                if i > j {
                    triangle[i as usize].set(j);
                } else {
                    triangle[j as usize].set(i);
                }
            }
        }
        Self {
            g,
            incoming,
            triangle,
        }
    }
}

impl<G: Graph + ?Sized> Graph for FastUndirGraph<'_, G> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.triangle[i.max(j) as usize].get(i.min(j))
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        const_neighbours(self.g, &self.incoming, i)
    }

    fn size(&self) -> i32 {
        self.g.size()
    }

    fn directed(&self) -> bool {
        false
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn degree(&self, i: i32) -> i32 {
        const_degree(self.g, &self.incoming, i)
    }
}

/// Undirected view computed on every call; `neighbours` is O(n) and in Java `HashSet` order.
pub struct UndirectedGraph<'a, G: ?Sized> {
    g: &'a G,
}

impl<'a, G: Graph + ?Sized> UndirectedGraph<'a, G> {
    pub fn new(g: &'a G) -> Self {
        Self { g }
    }
}

impl<G: Graph + ?Sized> Graph for UndirectedGraph<'_, G> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.g.is_edge(i, j) || self.g.is_edge(j, i)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        let mut result = JavaHashSet::new();
        for j in self.g.neighbours(i) {
            result.add(j);
        }
        for j in 0..self.g.size() {
            if self.g.is_edge(j, i) {
                result.add(j);
            }
        }
        result.to_vec()
    }

    fn size(&self) -> i32 {
        self.g.size()
    }

    fn directed(&self) -> bool {
        false
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn degree(&self, i: i32) -> i32 {
        self.neighbours(i).len() as i32
    }
}

/// The subgraph spanned by nodes `0..size`.
pub struct PrefixSubGraph<'a, G: ?Sized> {
    g: &'a G,
    pref_size: i32,
}

impl<'a, G: Graph + ?Sized> PrefixSubGraph<'a, G> {
    pub fn new(g: &'a G) -> Self {
        Self {
            g,
            pref_size: g.size(),
        }
    }

    /// Clamps `i` to `0..=g.size()` and returns the old size.
    pub fn set_size(&mut self, i: i32) -> i32 {
        std::mem::replace(&mut self.pref_size, i.max(0).min(self.g.size()))
    }

    fn check(&self, i: i32) {
        check_index(i >= 0 && i < self.pref_size);
    }
}

impl<G: Graph + ?Sized> Graph for PrefixSubGraph<'_, G> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.check(i);
        self.check(j);
        self.g.is_edge(i, j)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        self.check(i);
        let mut result = self.g.neighbours(i);
        result.retain(|&j| j < self.pref_size);
        result
    }

    fn size(&self) -> i32 {
        self.pref_size
    }

    fn directed(&self) -> bool {
        self.g.directed()
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    // The original returns the degree in the underlying graph, not in the prefix.
    fn degree(&self, i: i32) -> i32 {
        self.check(i);
        self.g.degree(i)
    }
}

/// All nodes of the underlying graph, with only the edges whose two ends were added with
/// [`SubGraphEdges::add_node`]. Starts with no node added.
pub struct SubGraphEdges<'a, G: ?Sized> {
    g: &'a G,
    nodes: BitSet,
}

impl<'a, G: Graph + ?Sized> SubGraphEdges<'a, G> {
    pub fn new(g: &'a G) -> Self {
        if g.size() < 0 {
            panic!("NegativeArraySizeException: nbits < 0: {}", g.size());
        }
        Self {
            g,
            nodes: BitSet::default(),
        }
    }

    pub fn sub_graph_size(&self) -> i32 {
        self.nodes.cardinality()
    }

    /// Returns true if the node was in the subgraph.
    pub fn remove_node(&mut self, i: i32) -> bool {
        let was = self.nodes.get(i);
        self.nodes.clear(i);
        was
    }

    /// Returns true if the node was already in the subgraph.
    pub fn add_node(&mut self, i: i32) -> bool {
        let was = self.nodes.get(i);
        self.nodes.set(i);
        was
    }
}

impl<G: Graph + ?Sized> Graph for SubGraphEdges<'_, G> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.nodes.get(i) && self.nodes.get(j) && self.g.is_edge(i, j)
    }

    fn neighbours(&self, i: i32) -> Vec<i32> {
        if !self.nodes.get(i) {
            return Vec::new();
        }
        let mut result = self.g.neighbours(i);
        result.retain(|&j| self.nodes.get(j));
        result
    }

    fn size(&self) -> i32 {
        self.g.size()
    }

    fn directed(&self) -> bool {
        self.g.directed()
    }

    fn set_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        unsupported()
    }

    fn degree(&self, i: i32) -> i32 {
        self.neighbours(i).len() as i32
    }
}
