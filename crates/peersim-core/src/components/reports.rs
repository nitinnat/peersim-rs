//! `peersim.reports`: `GraphObserver` and the observers built on it.

use super::{stats_string, OutputFiles};
use super::wave3_graph::overlay::{array_len, catch, throw, Overlay, UndirSnapshot, UndirView};
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, Pid};
use crate::results::stats_columns;
use crate::sim::{KernelRng, Sim, SimRng};
use peersim_javafmt::double_to_string;
use peersim_graph::{Graph, GraphAlgorithms, PrefixSubGraph};
use peersim_kernel::{IncrementalFreq, IncrementalStats, RandPermutation};
use std::rc::Rc;

/// Linux memory in bytes. Rust has no JVM heap, so use the container's memory budget.
pub struct MemoryObserver(pub(crate) String);

impl<R: SimRng> Control<R> for MemoryObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let info = std::fs::read_to_string("/proc/meminfo")
            .map_err(|e| SimError::runtime(format!("reading /proc/meminfo: {e}")))?;
        let bytes = |field| {
            info.lines()
                .find_map(|line| line.strip_prefix(field))
                .and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok())
                .map(|kb| kb * 1024)
                .ok_or_else(|| SimError::runtime(format!("missing {field} in /proc/meminfo")))
        };
        let cgroup = |file| {
            std::fs::read_to_string(format!("/sys/fs/cgroup/memory.{file}"))
                .ok()?.trim().parse::<u64>().ok()
        };
        let max = bytes("MemTotal:")?;
        let total = cgroup("max").unwrap_or(max).min(max);
        let mut free = bytes("MemAvailable:")?;
        if let Some(used) = cgroup("current") {
            free = free.min(total.saturating_sub(used));
        }
        sim.println(format_args!("{}: max={max}, total={total}, free={free}", self.0));
        sim.report(&self.0, [("max", max.into()), ("total", total.into()), ("free", free.into())]);
        Ok(false)
    }
}

/// The static fields of `GraphObserver`: the graph the last observer looked at, kept while
/// time, phase and protocol stay the same.
struct Shared {
    lastpid: i64,
    time: i64,
    phase: i32,
    ctime: i32,
    undirg: Option<Rc<UndirSnapshot>>,
    fast: bool,
    need_undir: bool,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            lastpid: -1234,
            time: -1234,
            phase: -1234,
            ctime: -1234,
            undirg: None,
            fast: false,
            need_undir: false,
        }
    }
}

/// The part of an observer that is `GraphObserver`.
pub struct GraphObserver {
    pub name: String,
    pub pid: Pid,
    pub undir: bool,
    /// Java's `g` when that is the undirected graph. In 1.0.5 observers share it, so it can
    /// describe the network as it was earlier in the cycle.
    undirg: Option<Rc<UndirSnapshot>>,
}

impl GraphObserver {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let pid = sim.config.get_pid(&format!("{name}.protocol"))? as Pid;
        let undir = sim.config.contains(&format!("{name}.undir"))
            | sim.config.contains(&format!("{name}.undirected"));
        let fast = sim.config.contains("graphobserver.fast");
        let shared = sim.statics::<Shared>();
        shared.fast = fast;
        shared.need_undir |= undir;
        Ok(GraphObserver {
            name: name.to_string(),
            pid,
            undir,
            undirg: None,
        })
    }

    pub fn update_graph<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<()> {
        let (time, phase, pid) = (sim.time(), sim.state.phase, self.pid);
        if !sim.compat_1_0_5 {
            if self.undir {
                let fast = sim.statics::<Shared>().fast;
                let snapshot = catch(|| UndirSnapshot::new(&Overlay::new(sim, pid), fast))?;
                self.undirg = Some(Rc::new(snapshot));
            }
            return Ok(());
        }
        let ctime = if sim.state.is_cd() {
            Some(sim.state.cycle_t()?)
        } else {
            None
        };
        let shared = sim.statics::<Shared>();
        if time != shared.time
            || ctime.is_some_and(|ctime| ctime != shared.ctime)
            || phase != shared.phase
            || pid as i64 != shared.lastpid
        {
            shared.lastpid = pid as i64;
            shared.time = time;
            shared.ctime = ctime.unwrap_or(shared.ctime);
            shared.phase = phase;
            if shared.need_undir {
                let fast = shared.fast;
                let snapshot = catch(|| UndirSnapshot::new(&Overlay::new(sim, pid), fast))?;
                sim.statics::<Shared>().undirg = Some(Rc::new(snapshot));
            }
        }
        self.undirg = if self.undir {
            sim.statics::<Shared>().undirg.clone()
        } else {
            None
        };
        Ok(())
    }

    /// Java's `g`. Use it, like all graph code, inside [`catch`].
    pub fn graph<'a, R: SimRng>(&'a self, sim: &'a Sim<R>) -> Box<dyn Graph + 'a> {
        let g = Overlay::new(sim, self.pid);
        if !self.undir {
            return Box::new(g);
        }
        match &self.undirg {
            Some(snapshot) => Box::new(UndirView { g, snapshot }),
            None => throw(SimError::Java {
                class: "java.lang.NullPointerException",
                message: None,
            }),
        }
    }

    /// `g.size()`.
    pub fn size<R: SimRng>(&self, sim: &Sim<R>) -> SimResult<i32> {
        catch(|| self.graph(sim).size())
    }

    fn array_len<R: SimRng>(&self, sim: &Sim<R>) -> SimResult<usize> {
        let size = self.size(sim)?;
        catch(|| array_len(size))
    }

    fn println_stats<R: SimRng>(&self, sim: &mut Sim<R>, stats: &IncrementalStats) {
        sim.println(format_args!(
            "{}: {}",
            self.name,
            stats_string(&stats.to_fields())
        ));
        sim.report(&self.name, stats_columns(stats));
    }
}

/// `GraphAlgorithms.clustering`, throwing what it throws.
fn clustering(g: &dyn Graph, i: i32, compat_1_0_5: bool) -> f64 {
    if g.directed() {
        throw(SimError::illegal_argument("graph is directed"));
    }
    peersim_graph::clustering(g, i, compat_1_0_5)
}

/// Prints the degrees of nodes, or their statistics.
pub struct DegreeStats {
    base: GraphObserver,
    n: i32,
    trace: bool,
    /// `Network.get` of the first positions when first executed; null past the network.
    traced: Option<Vec<Option<NodeId>>>,
    method: String,
    link_type: String,
    rp: RandPermutation,
    next_node: usize,
}

impl DegreeStats {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let base = GraphObserver::new(name, sim)?;
        let config = &sim.config;
        let n = config.get_int_or(&format!("{name}.n"), -1)?;
        let trace = config.contains(&format!("{name}.trace"));
        let method = config.get_string_or(&format!("{name}.method"), "stats");
        let link_type = config.get_string_or(&format!("{name}.linktype"), "live");
        if (link_type == "all" || link_type == "dead") && base.undir {
            return Err(SimError::illegal_parameter(
                format!("{name}.linktype"),
                format!(
                    " Parameter {name}.undir must not be defined if {name}.linktype={link_type}."
                ),
            ));
        }
        Ok(DegreeStats {
            base,
            n,
            trace,
            traced: None,
            method,
            link_type,
            rp: RandPermutation::new(),
            next_node: 0,
        })
    }

    /// `nextNodeId`; -1 for a traced node that has left the network.
    fn next_node_index<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<i32> {
        if !self.trace {
            return self
                .rp
                .next(&mut KernelRng(&mut sim.rng))
                .map(|i| i as i32)
                .ok_or(SimError::Java {
                    class: "java.util.NoSuchElementException",
                    message: None,
                });
        }
        if self.traced.is_none() {
            let count = if self.n < 0 {
                sim.network.size()
            } else {
                self.n as usize
            };
            let capacity = sim.network.capacity();
            if count > capacity {
                return Err(SimError::index_out_of_bounds(capacity as i64, capacity));
            }
            let nodes = sim.network.nodes();
            let traced: Vec<_> = (0..count).map(|j| nodes.get(j).copied()).collect();
            traced.iter().flatten().for_each(|&node| sim.network.pin(node));
            self.traced = Some(traced);
        }
        let traced = self.traced.as_deref().unwrap_or_default();
        let node = *traced
            .get(self.next_node)
            .ok_or_else(|| SimError::index_out_of_bounds(self.next_node as i64, traced.len()))?;
        self.next_node += 1;
        let node = node.ok_or_else(|| {
            SimError::null_pointer(
                "Cannot invoke \"peersim.core.Node.getIndex()\" because \"this.traced[this.nextnode]\" is null",
            )
        })?;
        Ok(sim.network.index(node))
    }

    /// The index of the next node with its degree.
    fn next_degree<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<(i32, i32)> {
        let i = self.next_node_index(sim)?;
        let overlay = Overlay::new(sim, self.base.pid);
        catch(|| match self.link_type.as_str() {
            "live" => self.base.graph(sim).degree(i),
            "all" => overlay.full_degree(i),
            "dead" => overlay.full_degree(i) - self.base.graph(sim).degree(i),
            _ => throw(SimError::runtime(format!(
                "{}: invalid type",
                self.base.name
            ))),
        })
        .map(|degree| (i, degree))
    }
}

impl<R: SimRng> Control<R> for DegreeStats {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        self.base.update_graph(sim)?;
        if !self.trace {
            self.rp.reset(self.base.array_len(sim)?);
        } else {
            self.next_node = 0;
        }
        let nn = if self.n < 0 {
            sim.network.java_size()
        } else {
            self.n
        };
        match self.method.as_str() {
            "stats" => {
                let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
                for _ in 0..nn {
                    stats.add(self.next_degree(sim)?.1.into());
                }
                self.base.println_stats(sim, &stats);
            }
            "freq" => {
                let mut stats = IncrementalFreq::default();
                for _ in 0..nn {
                    stats.add(self.next_degree(sim)?.1);
                }
                for (value, count) in stats.nonzero() {
                    sim.println(format_args!("{value} {count}"));
                    sim.report(&self.base.name, [("degree", value.into()), ("count", count.into())]);
                }
                sim.println("\n\n");
            }
            "list" => {
                sim.print(format_args!("{}: ", self.base.name));
                for _ in 0..nn {
                    let (node, degree) = self.next_degree(sim)?;
                    sim.print(format_args!("{degree} "));
                    sim.report(&self.base.name, [("node", node.into()), ("degree", degree.into())]);
                }
                sim.println("");
            }
            _ => {}
        }
        Ok(false)
    }
}

/// Prints statistics of the clustering coefficient of the first `n` nodes.
pub struct Clustering {
    base: GraphObserver,
    n: i32,
}

impl Clustering {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        Ok(Clustering {
            base: GraphObserver::new(name, sim)?,
            n: sim.config.get_int_or(&format!("{name}.n"), i32::MAX)?,
        })
    }
}

impl<R: SimRng> Control<R> for Clustering {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        self.base.update_graph(sim)?;
        let stats = catch(|| {
            let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
            // `i < n && i < g.size()`: with `n` below 1 the graph, which may be null, is
            // not looked at
            if self.n > 0 {
                let g = self.base.graph(sim);
                for i in 0..self.n.min(g.size()) {
                    stats.add(clustering(&*g, i, sim.compat_1_0_5));
                }
            }
            stats
        })?;
        self.base.println_stats(sim, &stats);
        Ok(false)
    }
}

/// Prints the sizes of the weakly or strongly connected clusters, or their statistics.
pub struct ConnectivityObserver {
    base: GraphObserver,
    ga: GraphAlgorithms,
    sizestats: bool,
    cluster_type: String,
}

impl ConnectivityObserver {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        Ok(ConnectivityObserver {
            base: GraphObserver::new(name, sim)?,
            ga: GraphAlgorithms::new(),
            sizestats: sim.config.contains(&format!("{name}.stats")),
            cluster_type: sim.config.get_string_or(&format!("{name}.type"), "wcc"),
        })
    }
}

impl<R: SimRng> Control<R> for ConnectivityObserver {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        self.base.update_graph(sim)?;
        let clusters = catch(|| {
            let algorithm = match self.cluster_type.as_str() {
                "wcc" => GraphAlgorithms::weakly_connected_clusters,
                "scc" => GraphAlgorithms::tarjan,
                other => throw(SimError::runtime(format!(
                    "Unsupported connted cluster type '{other}'"
                ))),
            };
            let graph = self.base.graph(sim);
            array_len(graph.size());
            algorithm(&mut self.ga, &*graph)
        })?;
        if !self.sizestats {
            sim.println(format_args!("{}: {clusters}", self.base.name));
            for (cluster, size) in clusters.iter() {
                sim.report(&self.base.name, [("cluster", cluster.into()), ("size", size.into())]);
            }
        } else {
            let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
            for size in clusters.values() {
                stats.add(size.into());
            }
            self.base.println_stats(sim, &stats);
        }
        Ok(false)
    }
}

/// Prints how many nodes are at each distance from `n` random nodes, or distance statistics.
pub struct BallExpansion {
    base: GraphObserver,
    ga: GraphAlgorithms,
    n: i32,
    stats: bool,
    b: Vec<i32>,
    rp: RandPermutation,
}

impl BallExpansion {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let base = GraphObserver::new(name, sim)?;
        let config = &sim.config;
        let maxd = config.get_int_or(&format!("{name}.maxd"), sim.network.java_size())?;
        let n = config.get_int_or(&format!("{name}.n"), 1000)?;
        let stats = config.contains(&format!("{name}.stats"));
        if maxd < 0 {
            return Err(SimError::java(
                "java.lang.NegativeArraySizeException",
                maxd.to_string(),
            ));
        }
        Ok(BallExpansion {
            base,
            ga: GraphAlgorithms::new(),
            n,
            stats,
            b: vec![0; maxd as usize],
            rp: RandPermutation::new(),
        })
    }
}

impl<R: SimRng> Control<R> for BallExpansion {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        self.base.update_graph(sim)?;
        sim.print(format_args!("{}: ", self.base.name));
        let size = self.base.array_len(sim)?;
        self.rp.reset(size);
        let sources = self.n.min(size as i32);
        let mut distances = IncrementalStats::with_compat(sim.compat_1_0_5);
        if !self.stats {
            sim.println("");
        }
        for _ in 0..sources {
            let Some(from) = self.rp.next(&mut KernelRng(&mut sim.rng)) else {
                break;
            };
            if self.stats {
                catch(|| self.ga.dist(&*self.base.graph(sim), from as i32))?;
                for &d in &self.ga.d.as_deref().unwrap_or_default()[..size] {
                    if d > 0 {
                        distances.add(d.into());
                    } else if d == -1 {
                        distances.add(f64::INFINITY);
                    }
                }
            } else {
                catch(|| {
                    self.ga
                        .flooding(&*self.base.graph(sim), &mut self.b, from as i32)
                })?;
                for (distance, &count) in self.b.iter().take_while(|&&count| count > 0).enumerate() {
                    sim.print(format_args!("{count} "));
                    sim.report(
                        &self.base.name,
                        [("node", from.into()), ("distance", distance.into()), ("count", count.into())],
                    );
                }
                sim.println("");
            }
        }
        if self.stats {
            sim.println(stats_string(&distances.to_fields()));
            sim.report(&self.base.name, stats_columns(&distances));
        }
        Ok(false)
    }
}

/// Prints the average clustering coefficient and the average path length.
pub struct GraphStats {
    base: GraphObserver,
    ga: GraphAlgorithms,
    nc: i32,
    nl: i32,
}

impl GraphStats {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let base = GraphObserver::new(name, sim)?;
        let nl = sim.config.get_int_or(&format!("{name}.nl"), 0)?;
        let nc = sim.config.get_int_or(&format!("{name}.nc"), 0)?;
        Ok(GraphStats {
            base,
            ga: GraphAlgorithms::new(),
            nc,
            nl,
        })
    }
}

impl<R: SimRng> Control<R> for GraphStats {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.print(format_args!("{}: ", self.base.name));
        self.base.update_graph(sim)?;
        let mut values = Vec::new();
        let limit = |n: i32, size: i32| if n < 0 { size } else { n.min(size) };
        if self.nc != 0 {
            let average = catch(|| {
                let g = self.base.graph(sim);
                let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
                for i in 0..limit(self.nc, g.size()) {
                    stats.add(clustering(&*g, i, sim.compat_1_0_5));
                }
                stats.average()
            })?;
            sim.print(format_args!("{} ", double_to_string(average)));
            values.push(("clustering", average.into()));
        }
        if self.nl != 0 {
            let average = catch(|| {
                let g = self.base.graph(sim);
                let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
                'sources: for i in 0..limit(self.nl, g.size()) {
                    self.ga.dist(&*g, i);
                    let d = self.ga.d.as_deref().unwrap_or_default();
                    for j in (0..g.size()).filter(|&j| j != i) {
                        if d[j as usize] == -1 {
                            stats.add(f64::INFINITY);
                            break 'sources;
                        }
                        stats.add(d[j as usize].into());
                    }
                }
                stats.average()
            })?;
            sim.print(double_to_string(average));
            values.push(("path_length", average.into()));
        }
        sim.println("");
        sim.report(&self.base.name, values);
        Ok(false)
    }
}

/// Prints the whole graph in one of several formats.
pub struct GraphPrinter {
    base: GraphObserver,
    format: String,
    files: Option<OutputFiles>,
}

impl GraphPrinter {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        Ok(GraphPrinter {
            base: GraphObserver::new(name, sim)?,
            files: OutputFiles::new(&sim.config, name),
            format: sim
                .config
                .get_string_or(&format!("{name}.format"), "neighborlist"),
        })
    }
}

impl<R: SimRng> Control<R> for GraphPrinter {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        self.base.update_graph(sim)?;
        sim.print(format_args!("{}: ", self.base.name));
        let mut file = if let Some(files) = &mut self.files {
            let path = files.next("graph");
            let file = OutputFiles::create(sim, &path).map_err(SimError::runtime)?;
            sim.println(format_args!("writing to file {path}"));
            Some(file)
        } else {
            sim.println("");
            None
        };
        let write = match self.format.as_str() {
            "neighborlist" => peersim_graph::write_neighbor_list,
            "edgelist" => peersim_graph::write_edge_list,
            "chaco" => peersim_graph::write_chaco,
            "netmeter" => peersim_graph::write_netmeter,
            "gml" => peersim_graph::write_gml,
            "dot" => peersim_graph::write_dot,
            format => {
                eprintln!("{}: unsupported format {format}", self.base.name);
                return Ok(false);
            }
        };
        let mut text = Vec::new();
        let out: &mut dyn std::io::Write = match &mut file {
            Some(writer) => writer,
            None => &mut text,
        };
        let written = catch(|| {
            let graph = &*self.base.graph(sim);
            if self.format == "chaco" && graph.directed() {
                eprintln!("warning: you're saving a directed graph in Chaco format");
            }
            write(graph, out).and_then(|_| out.flush())
        });
        if file.is_none() {
            sim.print(String::from_utf8_lossy(&text));
        }
        written?.map_err(|e| SimError::runtime(format!("java.io.IOException: {e}")))?;
        Ok(false)
    }
}

/// Prints, for shrinking prefixes of the network, the size of the largest cluster and the
/// number of clusters, averaged over `n` orderings of the network.
pub struct RandRemoval {
    base: GraphObserver,
    ga: GraphAlgorithms,
    n: i32,
}

impl RandRemoval {
    pub fn new<R: SimRng>(name: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        Ok(RandRemoval {
            base: GraphObserver::new(name, sim)?,
            ga: GraphAlgorithms::new(),
            n: sim.config.get_int_or(&format!("{name}.n"), 1)?,
        })
    }
}

impl<R: SimRng> Control<R> for RandRemoval {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        const STEPS: usize = 50;
        if self.n < 1 {
            return Ok(false);
        }
        self.base.update_graph(sim)?;
        sim.println(format_args!("{}:", self.base.name));
        let size = sim.network.java_size();
        let mut max_clust = vec![IncrementalStats::with_compat(sim.compat_1_0_5); STEPS];
        let mut clust_num = vec![IncrementalStats::with_compat(sim.compat_1_0_5); STEPS];
        for j in 0..self.n {
            catch(|| {
                let g = self.base.graph(sim);
                array_len(g.size());
                let mut sg = PrefixSubGraph::new(&*g);
                let mut stats = IncrementalStats::with_compat(sim.compat_1_0_5);
                for i in 0..STEPS {
                    sg.set_size(size / 2 - i as i32 * (size / 100));
                    let clusters = self.ga.weakly_connected_clusters(&sg);
                    stats.reset();
                    for cluster_size in clusters.values() {
                        stats.add(cluster_size.into());
                    }
                    max_clust[i].add(stats.max());
                    clust_num[i].add(clusters.len() as f64);
                }
            })?;
            if j + 1 < self.n {
                sim.network.shuffle(&mut sim.rng);
                // the original goes on with the undirected graph of the old node order
                if !sim.compat_1_0_5 {
                    self.base.update_graph(sim)?;
                }
            }
        }
        for (i, (max, num)) in max_clust.iter().zip(&clust_num).enumerate() {
            sim.println(format_args!(
                "{} {}",
                double_to_string(max.average()),
                double_to_string(num.average())
            ));
            sim.report(
                &self.base.name,
                [
                    ("nodes", (size / 2 - i as i32 * (size / 100)).into()),
                    ("max_cluster", max.average().into()),
                    ("clusters", num.average().into()),
                ],
            );
        }
        Ok(false)
    }
}
