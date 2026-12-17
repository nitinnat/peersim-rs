//! `peersim.graph.GraphAlgorithms`.

use std::collections::VecDeque;

use javarand::RandomSource;

use crate::jcoll::{JavaHashSet, JavaHashtable};
use crate::Graph;

pub const WHITE: i32 = 0;
pub const GREY: i32 = 1;
pub const BLACK: i32 = 2;

/// The working arrays are public and reused between calls as in the original: they are only
/// reallocated when shorter than the graph, so they can be longer than it and hold stale values
/// past its size.
#[derive(Clone, Debug, Default)]
pub struct GraphAlgorithms {
    /// Output of [`GraphAlgorithms::tarjan`]: the root of each node's component.
    pub root: Vec<i32>,
    /// Cluster index per node after `weakly_connected_clusters`; scratch space otherwise.
    pub color: Vec<i32>,
    /// Java's `cluster` field; `None` until `weakly_connected_clusters` has run.
    pub cluster: Option<JavaHashSet>,
    /// Distances written by the last search; `None` until `dist` or `flooding` has run.
    pub d: Option<Vec<i32>>,
}

impl GraphAlgorithms {
    pub fn new() -> Self {
        Self::default()
    }

    fn bfs<G: Graph + ?Sized>(&mut self, g: &G, from: i32) {
        let mut q = VecDeque::from([(from, 0)]);
        if let Some(d) = &mut self.d {
            d[from as usize] = 0;
        }
        self.color[from as usize] = GREY;
        while let Some((u, du)) = q.pop_front() {
            for j in g.neighbours(u) {
                let c = self.color[j as usize];
                if c == WHITE {
                    self.color[j as usize] = GREY;
                    q.push_back((j, du + 1));
                    if let Some(d) = &mut self.d {
                        d[j as usize] = du + 1;
                    }
                } else if c < 0 {
                    self.cluster.as_mut().expect("NullPointerException").add(c);
                }
            }
            self.color[u as usize] = BLACK;
        }
    }

    fn ensure_color(&mut self, size: i32) {
        if self.color.len() < size as usize {
            self.color = vec![0; size as usize];
        }
    }

    /// Returns cluster index -> size. Indices are negative and also stored per node in `color`.
    /// A non-`None` `d` left by an earlier `dist` is overwritten too.
    pub fn weakly_connected_clusters<G: Graph + ?Sized>(&mut self, g: &G) -> JavaHashtable {
        self.cluster.get_or_insert_with(JavaHashSet::new);
        let size = g.size();
        self.ensure_color(size);
        let mut act_cluster = 0;
        self.color[..size.max(0) as usize].fill(WHITE);
        for i in 0..size {
            if self.color[i as usize] == WHITE {
                self.cluster.as_mut().unwrap().clear();
                self.bfs(g, i);
                act_cluster -= 1;
                let cluster = self.cluster.as_ref().unwrap();
                for c in &mut self.color[..size as usize] {
                    if *c == BLACK || cluster.contains(*c) {
                        *c = act_cluster;
                    }
                }
            }
        }
        let mut ht = JavaHashtable::new();
        for &c in &self.color[..size.max(0) as usize] {
            let num = ht.get(c).map_or(1, |num| num + 1);
            ht.put(c, num);
        }
        ht
    }

    /// Stores in `d[j]` the length of the shortest path from `i` to `j`, or -1.
    pub fn dist<G: Graph + ?Sized>(&mut self, g: &G, i: i32) {
        let size = g.size();
        if self.d.as_ref().is_none_or(|d| d.len() < size as usize) {
            self.d = Some(vec![0; size as usize]);
        }
        self.ensure_color(size);
        self.color[..size.max(0) as usize].fill(WHITE);
        self.d.as_mut().unwrap()[..size.max(0) as usize].fill(-1);
        self.bfs(g, i);
    }

    /// `b[i]` becomes the number of nodes at distance `i` from `k`. Counts every entry of `d`,
    /// including stale ones past the graph's size.
    pub fn flooding<G: Graph + ?Sized>(&mut self, g: &G, b: &mut [i32], k: i32) {
        self.dist(g, k);
        b.fill(0);
        for &d in self.d.as_ref().unwrap() {
            if d >= 0 && (d as usize) < b.len() {
                b[d as usize] += 1;
            }
        }
    }

    /// Returns root -> size of each strongly connected cluster; `root` holds each node's root.
    /// Iterative, so it does not overflow the stack where the recursive original does.
    pub fn tarjan<G: Graph + ?Sized>(&mut self, g: &G) -> JavaHashtable {
        let size = g.size();
        if self.root.len() < size as usize {
            self.root = vec![0; size as usize];
        }
        self.ensure_color(size);
        let n = size.max(0) as usize;
        self.color[..n].fill(WHITE);
        let mut counter = 1;
        let mut stack = Vec::new();
        let mut frames: Vec<(i32, Vec<i32>, usize)> = Vec::new();
        let (color, root) = (&mut self.color, &mut self.root);
        for start in 0..size {
            if color[start as usize] != WHITE {
                continue;
            }
            let mut enter = Some(start);
            loop {
                if let Some(i) = enter.take() {
                    color[i as usize] = counter;
                    counter += 1;
                    root[i as usize] = i;
                    stack.push(i);
                    frames.push((i, g.neighbours(i), 0));
                }
                let Some(frame) = frames.last_mut() else {
                    break;
                };
                let i = frame.0;
                if let Some(&j) = frame.1.get(frame.2) {
                    if color[j as usize] == WHITE {
                        enter = Some(j);
                        continue;
                    }
                    frame.2 += 1;
                    if color[j as usize] > 0
                        && color[root[j as usize] as usize] < color[root[i as usize] as usize]
                    {
                        root[i as usize] = root[j as usize];
                    }
                    continue;
                }
                if root[i as usize] == i {
                    loop {
                        let j = stack.pop().expect("EmptyStackException");
                        color[j as usize] = -color[j as usize];
                        root[j as usize] = i;
                        if j == i {
                            break;
                        }
                    }
                }
                frames.pop();
            }
        }
        color[..n].fill(0);
        for i in 0..n {
            color[root[i] as usize] += 1;
        }
        let mut ht = JavaHashtable::new();
        for (j, &c) in color[..n].iter().enumerate() {
            if c > 0 {
                ht.put(j as i32, c);
            }
        }
        ht
    }
}

/// Edges among the neighbours of `i` over the possible ones: 1 for one neighbour, NaN for none.
/// Panics on a directed graph.
pub fn clustering<G: Graph + ?Sized>(g: &G, i: i32) -> f64 {
    if g.directed() {
        panic!("IllegalArgumentException: graph is directed");
    }
    let n = g.neighbours(i);
    if n.len() == 1 {
        return 1.0;
    }
    let mut edges = 0i32;
    for j in 0..n.len() {
        for k in j + 1..n.len() {
            if g.is_edge(n[j], n[k]) {
                edges = edges.wrapping_add(1);
            }
        }
    }
    edges as f64 * 2.0 / n.len() as f64 / (n.len() as i32 - 1) as f64
}

/// Push-pull epidemic from node 0; `b[i]` is the number of nodes reached after cycle `i`.
/// As in the original, it keeps cycling until every node is reached, and panics on the write
/// past the end of `b` when that takes more than `b.len()` cycles.
pub fn multicast<G: Graph + ?Sized, R: RandomSource + ?Sized>(g: &G, b: &mut [i32], r: &mut R) {
    let size = g.size();
    let mut c1 = vec![WHITE; size as usize];
    let mut c2 = c1.clone();
    c1[0] = BLACK;
    c2[0] = BLACK;
    let mut black = 1;
    let mut k = 0;
    while k < b.len() || black < size {
        for i in 0..c2.len() {
            let neighbours = g.neighbours(i as i32);
            let randn = neighbours[r.next_int_bound(neighbours.len() as i32) as usize] as usize;
            if c1[i] == BLACK {
                if c2[randn] == WHITE {
                    black += 1;
                }
                c2[randn] = BLACK;
            } else if c1[randn] == BLACK {
                if c2[i] == WHITE {
                    black += 1;
                }
                c2[i] = BLACK;
            }
        }
        c1.copy_from_slice(&c2);
        b[k] = black;
        k += 1;
    }
}
