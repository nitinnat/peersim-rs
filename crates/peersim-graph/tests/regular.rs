use peersim_graph::{wire_regular_random, BitMatrixGraph, Graph};
use peersim_javarand::JavaRandom;
use std::collections::HashMap;

/// Checks the degree of every node, and returns the neighbors.
fn wired(n: i32, k: i32, seed: i64) -> Vec<Vec<i32>> {
    let mut g = BitMatrixGraph::new(n, true);
    wire_regular_random(&mut g, k, &mut JavaRandom::new(seed)).unwrap();
    let neighbours: Vec<_> = (0..n).map(|i| g.neighbours(i)).collect();
    for i in 0..n {
        assert_eq!(neighbours[i as usize].len(), k as usize, "node {i} of {n} with degree {k}");
        for &j in &neighbours[i as usize] {
            assert!(i != j && neighbours[j as usize].contains(&i), "{i} to {j}");
        }
    }
    neighbours
}

fn is_connected(neighbours: &[Vec<i32>]) -> bool {
    let mut reached = vec![false; neighbours.len()];
    let mut pending = vec![0];
    while let Some(i) = pending.pop() {
        if !std::mem::replace(&mut reached[i as usize], true) {
            pending.extend(&neighbours[i as usize]);
        }
    }
    reached.iter().all(|&r| r)
}

#[test]
fn every_node_has_the_degree() {
    for n in 1..=12 {
        for k in (0..n).filter(|k| n * k % 2 == 0) {
            for seed in 0..50 {
                wired(n, k, seed);
            }
        }
    }
    for k in [4, 40, 149, 150, 250, 299] {
        wired(300, k, 1);
    }
}

#[test]
fn graphs_are_connected_from_degree_3() {
    for (n, k) in [(1000, 3), (1001, 4), (10_000, 8)] {
        for seed in 0..10 {
            assert!(is_connected(&wired(n, k, seed)), "{n} {k} {seed}");
        }
    }
}

/// The number of labeled regular graphs is OEIS A001205 for degree 2 and A002829 for degree 3.
#[test]
fn all_graphs_are_equally_likely() {
    for (n, k, graphs) in [(5, 2, 12), (6, 2, 70), (6, 3, 70), (7, 2, 465), (8, 3, 19_355)] {
        let samples = 30 * graphs.max(1000);
        let mut counts = HashMap::new();
        let mut rng = JavaRandom::new(1);
        for _ in 0..samples {
            let mut g = BitMatrixGraph::new(n, true);
            wire_regular_random(&mut g, k, &mut rng).unwrap();
            let edges = (0..n * n).filter(|e| g.is_edge(e / n, e % n));
            *counts.entry(edges.fold(0u64, |all, e| all | 1 << e)).or_insert(0) += 1;
        }
        assert_eq!(counts.len(), graphs, "{n} {k}");
        let expected = samples as f64 / graphs as f64;
        let chi2: f64 = counts.values().map(|&c| (f64::from(c) - expected).powi(2) / expected).sum();
        let freedom = (graphs - 1) as f64;
        let deviations = (chi2 - freedom) / (2.0 * freedom).sqrt();
        assert!(deviations.abs() < 4.0, "{n} {k}: chi-square is off by {deviations} deviations");
    }
}

#[test]
fn impossible_degrees_are_errors() {
    let error = |n, k| {
        let mut g = BitMatrixGraph::new(n, true);
        wire_regular_random(&mut g, k, &mut JavaRandom::new(1)).unwrap_err()
    };
    assert_eq!(error(5, 3), "5 nodes cannot all have degree 3, because both numbers are odd");
    assert_eq!(error(4, 4), "the degree 4 is not less than the number of nodes, 4");
    assert_eq!(error(4, -1), "the degree -1 is negative");
}
