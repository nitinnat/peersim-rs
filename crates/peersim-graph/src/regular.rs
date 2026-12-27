//! Random regular graphs, which PeerSim does not have.

use crate::Graph;
use peersim_javarand::RandomSource;

/// Every node has `k` stubs, stub `s` belongs to node `s / k`, and an edge is a pair of stubs.
struct Pairing {
    k: u32,
    /// The other stub of the pair.
    mate: Vec<u32>,
}

impl Pairing {
    /// Every pairing is equally likely, also those with loops and parallel edges.
    fn random<R: RandomSource + ?Sized>(stubs: i32, k: u32, r: &mut R) -> Self {
        let mut order: Vec<u32> = (0..stubs as u32).collect();
        for i in (1..stubs).rev() {
            order.swap(i as usize, r.next_int_bound(i + 1) as usize);
        }
        let mut mate = vec![0; order.len()];
        for pair in order.chunks_exact(2) {
            mate[pair[0] as usize] = pair[1];
            mate[pair[1] as usize] = pair[0];
        }
        Pairing { k, mate }
    }

    fn mates(&self, node: u32) -> &[u32] {
        &self.mate[(node * self.k) as usize..][..self.k as usize]
    }

    fn edges(&self, from: u32, to: u32) -> u32 {
        let first = to * self.k;
        self.mates(from).iter().map(|mate| u32::from(mate.wrapping_sub(first) < self.k)).sum()
    }

    fn is_bad(&self, stub: u32) -> bool {
        let (from, to) = (stub / self.k, self.mate[stub as usize] / self.k);
        from == to || self.edges(from, to) > 1
    }

    /// Replaces the edges `a`-`b` and `c`-`d` by `a`-`c` and `b`-`d`, where `c` is a random stub,
    /// unless one of these is a loop or there already. That leaves the degrees as they are.
    fn switch<R: RandomSource + ?Sized>(&mut self, a: u32, r: &mut R) -> bool {
        let c = r.next_int_bound(self.mate.len() as i32) as u32;
        let (b, d) = (self.mate[a as usize], self.mate[c as usize]);
        let [from, to, other_from, other_to] = [a, b, c, d].map(|stub| stub / self.k);
        if from == other_from
            || to == other_to
            || self.edges(from, other_from) > 0
            || self.edges(to, other_to) > 0
        {
            return false;
        }
        for (one, other) in [(a, c), (b, d)] {
            self.mate[one as usize] = other;
            self.mate[other as usize] = one;
        }
        true
    }

    /// Removes loops and parallel edges. A pairing without any is a uniform random graph as it
    /// is. The others, of which only about `k * k / 4` edges are bad however many nodes there
    /// are, are changed by random switches, whose limit is the uniform distribution. The number of
    /// switches gives small graphs that limit, and large ones some around what was repaired.
    fn make_simple<R: RandomSource + ?Sized>(&mut self, r: &mut R) {
        let stubs = self.mate.len() as i32;
        let mut repaired = 0;
        for stub in 0..stubs as u32 {
            while self.is_bad(stub) {
                // two loops become parallel edges first
                repaired += i64::from(self.switch(stub, r));
            }
        }
        if repaired == 0 {
            return;
        }
        for _ in 0..(10 * i64::from(stubs)).min(10 * repaired + 1000) {
            let stub = r.next_int_bound(stubs) as u32;
            self.switch(stub, r);
        }
    }
}

/// Links every node to `k` random others, in both directions. Every graph in which all nodes have
/// degree `k` is almost equally likely, for any `k`. Such graphs are nearly always connected if `k` is at least
/// 3. With 2 they are a set of rings, with 1 a set of pairs.
///
/// Fails if there is no such graph: `k` has to be less than the number of nodes, and one of the two
/// has to be even. Edges that `g` already has stay and add to the degrees.
///
/// The time grows with the nodes times `k * k`, so degrees in the hundreds are slow.
pub fn wire_regular_random<G: Graph + ?Sized, R: RandomSource + ?Sized>(
    g: &mut G,
    k: i32,
    r: &mut R,
) -> Result<(), String> {
    let n = g.size();
    if k < 0 {
        return Err(format!("the degree {k} is negative"));
    }
    if k >= n {
        return Err(format!("the degree {k} is not less than the number of nodes, {n}"));
    }
    if n % 2 == 1 && k % 2 == 1 {
        return Err(format!("{n} nodes cannot all have degree {k}, because both numbers are odd"));
    }
    // the links that a dense graph lacks are a regular graph too, and there are fewer of them
    let dense = k > (n - 1) / 2;
    let drawn = if dense { n - 1 - k } else { k };
    let stubs = n
        .checked_mul(drawn)
        .ok_or_else(|| format!("{n} nodes with degree {k} have too many links"))?;
    let mut pairing = Pairing::random(stubs, drawn as u32, r);
    pairing.make_simple(r);
    let mut lacks = vec![false; if dense { n as usize } else { 0 }];
    for i in 0..n {
        let drawn_neighbours = pairing.mates(i as u32).iter().map(|mate| (mate / pairing.k) as i32);
        if !dense {
            drawn_neighbours.for_each(|j| {
                g.set_edge(i, j);
            });
            continue;
        }
        lacks.fill(false);
        drawn_neighbours.for_each(|j| lacks[j as usize] = true);
        for j in (0..n).filter(|&j| j != i && !lacks[j as usize]) {
            g.set_edge(i, j);
        }
    }
    Ok(())
}
