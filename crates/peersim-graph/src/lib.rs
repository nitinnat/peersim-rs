//! Port of `peersim.graph` from PeerSim 1.0.5.
//!
//! Node indices are `i32`, as in Java, and infallible functions panic where the original throws; the
//! panic message starts with the Java exception's simple name where the port raises it itself.

mod algorithms;
mod factory;
mod graphs;
mod io;
mod jcoll;
mod regular;

pub use algorithms::{clustering, multicast, GraphAlgorithms, BLACK, GREY, WHITE};
pub use factory::{
    try_wire_scale_free_ba, wire_hypercube, wire_k_out, wire_reg_rooted_tree, wire_ring_lattice,
    wire_scale_free_ba, wire_star, wire_ws,
};
pub use graphs::{
    BitMatrixGraph, ConstUndirGraph, FastUndirGraph, NeighbourListGraph, PrefixSubGraph,
    SubGraphEdges, UndirectedGraph,
};
pub use io::{
    read_newscast_graph, read_newscast_graph_file, write_chaco, write_dot, write_edge_list,
    write_gml, write_neighbor_list, write_netmeter, write_ucinet_dl, write_ucinet_dl_matrix,
};
pub use jcoll::{JavaHashSet, JavaHashtable};
pub use regular::wire_regular_random;

/// `peersim.graph.Graph`. An undirected graph is a directed one in which every edge has its
/// reverse. `getNode` and `getEdge` are not part of the trait.
pub trait Graph {
    fn is_edge(&self, i: i32, j: i32) -> bool;
    /// Targets of the outgoing edges of `i`, in the order Java's collection iterates them.
    fn neighbours(&self, i: i32) -> Vec<i32>;
    fn size(&self) -> i32;
    fn directed(&self) -> bool;
    /// Returns true if the edge did not exist before.
    fn set_edge(&mut self, i: i32, j: i32) -> bool;
    /// Returns true if the edge existed before.
    fn clear_edge(&mut self, i: i32, j: i32) -> bool;
    /// Out-degree.
    fn degree(&self, i: i32) -> i32;
}

impl<G: Graph + ?Sized> Graph for &mut G {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        (**self).is_edge(i, j)
    }
    fn neighbours(&self, i: i32) -> Vec<i32> {
        (**self).neighbours(i)
    }
    fn size(&self) -> i32 {
        (**self).size()
    }
    fn directed(&self) -> bool {
        (**self).directed()
    }
    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        (**self).set_edge(i, j)
    }
    fn clear_edge(&mut self, i: i32, j: i32) -> bool {
        (**self).clear_edge(i, j)
    }
    fn degree(&self, i: i32) -> i32 {
        (**self).degree(i)
    }
}

impl<G: Graph + ?Sized> Graph for Box<G> {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        (**self).is_edge(i, j)
    }
    fn neighbours(&self, i: i32) -> Vec<i32> {
        (**self).neighbours(i)
    }
    fn size(&self) -> i32 {
        (**self).size()
    }
    fn directed(&self) -> bool {
        (**self).directed()
    }
    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        (**self).set_edge(i, j)
    }
    fn clear_edge(&mut self, i: i32, j: i32) -> bool {
        (**self).clear_edge(i, j)
    }
    fn degree(&self, i: i32) -> i32 {
        (**self).degree(i)
    }
}
