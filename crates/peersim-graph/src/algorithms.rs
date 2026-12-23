//! `peersim.graph.GraphAlgorithms`.

use std::collections::VecDeque;

use peersim_javarand::RandomSource;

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

    /// Returns the nodes it colors. The clusters it reaches, which have negative colors, become
    /// part of the last one in `merged`; `merged[-c]` leads from `c` to the cluster it is in.
    fn bfs<G: Graph + ?Sized>(&mut self, g: &G, from: i32, merged: &mut [i32]) -> Vec<i32> {
        let mut q = VecDeque::from([(from, 0)]);
        let mut reached = Vec::new();
        let size = g.size();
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
                    // a cached undirected graph can lead to removed nodes, past the size, whose
                    // colors are from an earlier call
                    let stale = j >= size;
                    let c = if stale { c } else { current_cluster(merged, c) };
                    let last = merged.last().copied().unwrap_or_default();
                    if stale || c != last {
                        self.cluster.as_mut().expect("NullPointerException").add(c);
                    }
                    if merged.get(-c as usize) == Some(&c) {
                        merged[-c as usize] = last;
                    }
                }
            }
            self.color[u as usize] = BLACK;
            reached.push(u);
        }
        reached
    }

    fn ensure_color(&mut self, size: i32) {
        if self.color.len() < size as usize {
            self.color = vec![0; size as usize];
        }
    }

    fn update_clusters(&mut self, size: usize, merged: &mut [i32]) {
        for c in self.color[..size].iter_mut().filter(|c| **c < 0) {
            *c = current_cluster(merged, *c);
        }
    }

    /// Returns cluster index -> size. Indices are negative and also stored per node in `color`.
    /// A non-`None` `d` left by an earlier `dist` is overwritten too.
    pub fn weakly_connected_clusters<G: Graph + ?Sized>(&mut self, g: &G) -> JavaHashtable {
        self.cluster.get_or_insert_with(JavaHashSet::new);
        let size = g.size();
        self.ensure_color(size);
        let n = size.max(0) as usize;
        // the search that needs a longer `d` fails and leaves its colors behind
        let can_fail = self.d.as_ref().is_some_and(|d| d.len() < n);
        let mut merged = vec![0];
        self.color[..n].fill(WHITE);
        for i in 0..size {
            if self.color[i as usize] == WHITE {
                self.cluster.as_mut().unwrap().clear();
                let act_cluster = -(merged.len() as i32);
                merged.push(act_cluster);
                for node in self.bfs(g, i, &mut merged).into_iter().filter(|&node| node < size) {
                    self.color[node as usize] = act_cluster;
                }
                if can_fail {
                    self.update_clusters(n, &mut merged);
                }
            }
        }
        self.update_clusters(n, &mut merged);
        let mut ht = JavaHashtable::new();
        for &c in &self.color[..n] {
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
        self.bfs(g, i, &mut []);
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
        struct Visit {
            order: usize,
            low: usize,
            active: bool,
        }

        let mut visits: Vec<Option<Visit>> = (0..n).map(|_| None).collect();
        let mut members = Vec::new();
        let mut search = Vec::new();
        let mut order = 0;
        for start in 0..n {
            if visits[start].is_some() {
                continue;
            }
            let mut enter = Some(start);
            loop {
                if let Some(node) = enter.take() {
                    visits[node] = Some(Visit { order, low: order, active: true });
                    order += 1;
                    members.push(node);
                    search.push((node, g.neighbours(node as i32).into_iter()));
                }
                let Some((node, neighbours)) = search.last_mut() else {
                    break;
                };
                let node = *node;
                if let Some(neighbour) = neighbours.next() {
                    let neighbour = neighbour as usize;
                    match &visits[neighbour] {
                        None => enter = Some(neighbour),
                        Some(visit) if visit.active => {
                            let candidate = visit.order;
                            let current = visits[node].as_mut().unwrap();
                            current.low = current.low.min(candidate);
                        }
                        Some(_) => {}
                    }
                    continue;
                }

                let Visit { order, low, .. } = *visits[node].as_ref().unwrap();
                search.pop();
                if order == low {
                    while let Some(member) = members.pop() {
                        visits[member].as_mut().unwrap().active = false;
                        self.root[member] = node as i32;
                        if member == node {
                            break;
                        }
                    }
                }
                if let Some((parent, _)) = search.last() {
                    let parent = visits[*parent].as_mut().unwrap();
                    parent.low = parent.low.min(low);
                }
            }
        }
        let (color, root) = (&mut self.color, &self.root);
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

fn current_cluster(merged: &mut [i32], mut c: i32) -> i32 {
    while merged[-c as usize] != c {
        let next = merged[-merged[-c as usize] as usize];
        merged[-c as usize] = next;
        c = next;
    }
    c
}

/// Edges among the neighbours of `i` over the possible ones. With fewer than two neighbours
/// there are no possible ones: the result is 0, as Watts and Strogatz averages are usually
/// computed, but in 1.0.5 it is 1 for one neighbour and NaN for none.
/// Panics on a directed graph.
pub fn clustering<G: Graph + ?Sized>(g: &G, i: i32, compat_1_0_5: bool) -> f64 {
    if g.directed() {
        panic!("IllegalArgumentException: graph is directed");
    }
    let neighbours = g.neighbours(i);
    match neighbours.len() {
        0 | 1 if !compat_1_0_5 => 0.0,
        1 => 1.0,
        degree => {
            let connected_pairs = neighbours
                .iter()
                .enumerate()
                .map(|(index, &first)| {
                    neighbours[index + 1..]
                        .iter()
                        .filter(|&&second| g.is_edge(first, second))
                        .count()
                })
                .sum::<usize>() as i32;
            f64::from(connected_pairs) * 2.0 / degree as f64 / (degree as i32 - 1) as f64
        }
    }
}

/// Push-pull epidemic from node 0; `b[i]` is the number of nodes reached after cycle `i`.
/// As in the original, it keeps cycling until every node is reached, and panics on the write
/// past the end of `b` when that takes more than `b.len()` cycles.
pub fn multicast<G: Graph + ?Sized, R: RandomSource + ?Sized>(g: &G, b: &mut [i32], r: &mut R) {
    let population = g.size();
    let mut informed = vec![false; population as usize];
    informed[0] = true;
    let mut next = informed.clone();
    let mut reached = 1;
    let mut cycle = 0;
    while cycle < b.len() || reached < population {
        for (sender, &knows) in informed.iter().enumerate() {
            let neighbours = g.neighbours(sender as i32);
            let picked = r.next_int_bound(neighbours.len() as i32) as usize;
            let receiver = neighbours[picked] as usize;
            let newly_informed = match (knows, informed[receiver]) {
                (true, false) => receiver,
                (false, true) => sender,
                _ => continue,
            };
            if !std::mem::replace(&mut next[newly_informed], true) {
                reached += 1;
            }
        }
        informed.copy_from_slice(&next);
        b[cycle] = reached;
        cycle += 1;
    }
}
