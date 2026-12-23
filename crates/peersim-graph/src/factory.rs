//! `peersim.graph.GraphFactory`. Every function adds edges to any graph, ignores what `set_edge`
//! returns, and makes the same random draws in the same order as the original.

use peersim_javarand::RandomSource;

use crate::Graph;

/// Links each node to `k/2` predecessors and `k - k/2` successors on the ring.
pub fn wire_ring_lattice<G: Graph + ?Sized>(g: &mut G, k: i32) {
    let n = g.size();
    let pred = k / 2;
    let succ = k - pred;
    for i in 0..n {
        let mut j = -pred;
        while j <= succ {
            if j != 0 {
                g.set_edge(i, i.wrapping_add(j).wrapping_add(n) % n);
            }
            j += 1;
        }
    }
}

/// Watts-Strogatz on directed links: each lattice link is rewired with probability `p` to a
/// random other node, with replacement.
pub fn wire_ws<G: Graph + ?Sized, R: RandomSource + ?Sized>(g: &mut G, k: i32, p: f64, r: &mut R) {
    let n = g.size();
    for i in 0..n {
        let mut j = k.wrapping_neg() / 2;
        while j <= k / 2 {
            if j != 0 {
                let mut newedge = i.wrapping_add(j).wrapping_add(n) % n;
                if r.next_double() < p {
                    newedge = r.next_int_bound(n - 1);
                    if newedge >= i {
                        newedge += 1;
                    }
                }
                g.set_edge(i, newedge);
            }
            j += 1;
        }
    }
}

/// `k` random out-links per node, without replacement and without loops.
pub fn wire_k_out<G: Graph + ?Sized, R: RandomSource + ?Sized>(g: &mut G, mut k: i32, r: &mut R) {
    let n = g.size();
    if n < 2 {
        return;
    }
    if n <= k {
        k = n - 1;
    }
    let mut nodes: Vec<i32> = (0..n).collect();
    for i in 0..n {
        let mut j = 0;
        while j < k {
            let newedge = j + r.next_int_bound(n - j);
            nodes.swap(j as usize, newedge as usize);
            if nodes[j as usize] != i {
                g.set_edge(i, nodes[j as usize]);
                j += 1;
            }
        }
    }
}

/// A link to node 0 from every other node.
pub fn wire_star<G: Graph + ?Sized>(g: &mut G) {
    for i in 1..g.size() {
        g.set_edge(i, 0);
    }
}

/// Node `i` links to `i*k+1 ..= i*k+k`. As in the original, a negative `k` never returns when
/// the graph has more than one node.
pub fn wire_reg_rooted_tree<G: Graph + ?Sized>(g: &mut G, k: i32) {
    if k == 0 {
        return;
    }
    let n = g.size();
    let mut i = 0i32;
    let mut j = 1;
    while j < n {
        let mut l = 0;
        while l < k && j < n {
            g.set_edge(i, j);
            l += 1;
            j += 1;
        }
        i = i.wrapping_add(1);
    }
}

/// Node `i` links to `i ^ 2^b` for every bit below the highest bit of `n-1`, where that is a node.
pub fn wire_hypercube<G: Graph + ?Sized>(g: &mut G) {
    let n = g.size();
    if n <= 1 {
        return;
    }
    let highestone = 1 << (31 - (n - 1).leading_zeros());
    for i in 0..n {
        let mut mask = highestone;
        while mask > 0 {
            let j = i ^ mask;
            if j < n {
                g.set_edge(i, j);
            }
            mask >>= 1;
        }
    }
}

/// Barabasi-Albert: node `k` links to `0..k`, every later node to `k` distinct targets drawn in
/// proportion to degree.
pub fn wire_scale_free_ba<G: Graph + ?Sized, R: RandomSource + ?Sized>(
    g: &mut G,
    k: i32,
    r: &mut R,
) {
    if let Err(size) = try_wire_scale_free_ba(g, k, r) {
        panic!("NegativeArraySizeException: {size}");
    }
}

/// Returns the negative Java array length if allocating the edge endpoint array would fail.
pub fn try_wire_scale_free_ba<G: Graph + ?Sized, R: RandomSource + ?Sized>(
    g: &mut G,
    k: i32,
    r: &mut R,
) -> Result<(), i32> {
    let nodes = g.size();
    if nodes <= k {
        return Ok(());
    }
    let size = 2i32.wrapping_mul(k).wrapping_mul(nodes.wrapping_sub(k));
    if size < 0 {
        return Err(size);
    }
    let mut ends = vec![0i32; size as usize];
    for i in 0..k {
        g.set_edge(k, i);
        ends[2 * i as usize] = k;
        ends[2 * i as usize + 1] = i;
    }
    let mut len = 2 * k;
    for i in k + 1..nodes {
        for j in 0..k {
            let target = loop {
                let target = ends[r.next_int_bound(len) as usize];
                if (0..j).all(|m| ends[(len + 2 * m + 1) as usize] != target) {
                    break target;
                }
            };
            g.set_edge(i, target);
            ends[(len + 2 * j) as usize] = i;
            ends[(len + 2 * j + 1) as usize] = target;
        }
        len += 2 * k;
    }
    Ok(())
}
