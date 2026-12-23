//! `peersim.graph.GraphIO`. The writers produce the bytes Java's `PrintStream` does on Linux.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;

use crate::{Graph, NeighbourListGraph};

/// One `i j` line per edge.
pub fn write_edge_list<G: Graph + ?Sized, W: Write + ?Sized>(g: &G, out: &mut W) -> io::Result<()> {
    for i in 0..g.size() {
        for j in g.neighbours(i) {
            writeln!(out, "{i} {j}")?;
        }
    }
    Ok(())
}

/// `# size`, then one line per node: its index and its neighbours, each followed by a space.
pub fn write_neighbor_list<G: Graph + ?Sized, W: Write + ?Sized>(
    g: &G,
    out: &mut W,
) -> io::Result<()> {
    writeln!(out, "# {}", g.size())?;
    for i in 0..g.size() {
        write!(out, "{i} ")?;
        for j in g.neighbours(i) {
            write!(out, "{j} ")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

/// Graphviz DOT. An undirected graph prints each edge once, from its smaller end.
pub fn write_dot<G: Graph + ?Sized, W: Write + ?Sized>(g: &G, out: &mut W) -> io::Result<()> {
    writeln!(out, "{} {{", if g.directed() { "digraph" } else { "graph" })?;
    for i in 0..g.size() {
        for j in g.neighbours(i) {
            if g.directed() {
                writeln!(out, "{i} -> {j};")?;
            } else if i <= j {
                writeln!(out, "{i} -- {j};")?;
            }
        }
    }
    writeln!(out, "}}")
}

pub fn write_gml<G: Graph + ?Sized, W: Write + ?Sized>(g: &G, out: &mut W) -> io::Result<()> {
    writeln!(out, "graph [ directed {}", g.directed() as i32)?;
    for i in 0..g.size() {
        writeln!(out, "node [ id {i} ]")?;
    }
    for i in 0..g.size() {
        for j in g.neighbours(i) {
            writeln!(out, "edge [ source {i} target {j} ]")?;
        }
    }
    writeln!(out, "]")
}

/// NETMETER / Pajek, with indices starting at 1.
pub fn write_netmeter<G: Graph + ?Sized, W: Write + ?Sized>(g: &G, out: &mut W) -> io::Result<()> {
    writeln!(out, "*Vertices {}", g.size())?;
    for i in 0..g.size() {
        writeln!(out, "{0} \"{0}\"", i.wrapping_add(1))?;
    }
    writeln!(out, "*Arcs")?;
    for i in 0..g.size() {
        for j in g.neighbours(i) {
            writeln!(out, "{} {} 1", i.wrapping_add(1), j.wrapping_add(1))?;
        }
    }
    writeln!(out, "*Edges")
}

/// UCINET DL node list, with indices starting at 1.
pub fn write_ucinet_dl<G: Graph + ?Sized, W: Write + ?Sized>(g: &G, out: &mut W) -> io::Result<()> {
    writeln!(out, "DL\nN={}\nFORMAT=NODELIST\nDATA:", g.size())?;
    for i in 0..g.size() {
        write!(out, " {}", i.wrapping_add(1))?;
        for j in g.neighbours(i) {
            write!(out, " {}", j.wrapping_add(1))?;
        }
        writeln!(out)?;
    }
    writeln!(out)
}

/// UCINET DL adjacency matrix.
pub fn write_ucinet_dl_matrix<G: Graph + ?Sized, W: Write + ?Sized>(
    g: &G,
    out: &mut W,
) -> io::Result<()> {
    writeln!(out, "DL\nN={}\nDATA:", g.size())?;
    for i in 0..g.size() {
        let mut row = vec![false; g.size() as usize];
        for j in g.neighbours(i) {
            if j < 0 {
                panic!("IndexOutOfBoundsException: bitIndex < 0: {j}");
            }
            if let Some(bit) = row.get_mut(j as usize) {
                *bit = true;
            }
        }
        for bit in row {
            out.write_all(if bit { b" 1" } else { b" 0" })?;
        }
        writeln!(out)?;
    }
    writeln!(out)
}

/// Chaco. The edge count is half the sum of the degrees; a directed graph gets a warning on
/// stderr and is written anyway.
pub fn write_chaco<G: Graph + ?Sized, W: Write + ?Sized>(g: &G, out: &mut W) -> io::Result<()> {
    if g.directed() {
        eprintln!("warning: you're saving a directed graph in Chaco format");
    }
    let mut edges = 0i64;
    for i in 0..g.size() {
        edges += g.neighbours(i).len() as i64;
    }
    writeln!(out, "{} {}", g.size(), edges / 2)?;
    for i in 0..g.size() {
        for j in g.neighbours(i) {
            write!(out, "{} ", j.wrapping_add(1))?;
        }
        writeln!(out)?;
    }
    writeln!(out)
}

fn read_int<R: Read>(r: &mut R) -> io::Result<i32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(i32::from_be_bytes(b))
}

/// Reads the newscast graph format (`NCG`, mode 1). `direction` 0 keeps the edges, 1 reverses
/// them, 2 makes the graph undirected. Node objects are the ids in the file; id 0, the format's
/// "no node", becomes a node like any other, as in the original.
pub fn read_newscast_graph<R: Read>(
    mut input: R,
    direction: i32,
) -> io::Result<NeighbourListGraph<i32>> {
    let mut gr = NeighbourListGraph::new(direction != 2);
    input.read_exact(&mut [0; 3])?;
    let mode = read_int(&mut input)?;
    if mode != 1 {
        return Err(io::Error::other(format!("Unknown mode {mode}")));
    }
    let cachesize = read_int(&mut input)?;
    let graphsize = read_int(&mut input)?;
    for i in 1..=graphsize {
        let iind = gr.add_node(i);
        for _ in 0..cachesize {
            let a = read_int(&mut input)?;
            input.read_exact(&mut [0; 8])?;
            let agent_index = gr.add_node(a);
            if direction == 0 {
                gr.set_edge(iind, agent_index);
            } else {
                gr.set_edge(agent_index, iind);
            }
        }
    }
    Ok(gr)
}

pub fn read_newscast_graph_file(
    file: impl AsRef<Path>,
    direction: i32,
) -> io::Result<NeighbourListGraph<i32>> {
    read_newscast_graph(BufReader::new(File::open(file)?), direction)
}
