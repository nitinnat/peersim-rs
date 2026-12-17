//! `peersim.reports`: `DegreeStats`.

use super::core::OverlayGraph;
use super::stats_string;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, Pid};
use crate::sim::{KernelRng, Sim, SimRng};
use pskernel::{IncrementalFreq, IncrementalStats, RandPermutation};

#[derive(Clone, Copy, PartialEq)]
enum LinkType {
    Live,
    All,
    Dead,
    Invalid,
}

/// Prints the degrees of nodes, or their statistics.
pub struct DegreeStats {
    name: String,
    graph: OverlayGraph,
    n: i32,
    trace: bool,
    traced: Option<Vec<NodeId>>,
    method: String,
    link_type: LinkType,
    rp: RandPermutation,
    next_node: usize,
}

impl DegreeStats {
    pub fn new<R: SimRng>(name: &str, sim: &Sim<R>) -> SimResult<Self> {
        let config = &sim.config;
        let pid = config.get_pid(&format!("{name}.protocol"))? as Pid;
        let undir = config.contains(&format!("{name}.undir"))
            | config.contains(&format!("{name}.undirected"));
        let n = config.get_int_or(&format!("{name}.n"), -1)?;
        let trace = config.contains(&format!("{name}.trace"));
        let method = config.get_string_or(&format!("{name}.method"), "stats");
        let link_type = config.get_string_or(&format!("{name}.linktype"), "live");
        if (link_type == "all" || link_type == "dead") && undir {
            return Err(SimError::illegal_parameter(
                format!("{name}.linktype"),
                format!(
                    " Parameter {name}.undir must not be defined if {name}.linktype={link_type}."
                ),
            ));
        }
        if undir {
            return Err(SimError::Unsupported(format!(
                "{name}: observing the undirected graph"
            )));
        }
        Ok(DegreeStats {
            name: name.to_string(),
            graph: OverlayGraph::new(pid),
            n,
            trace,
            traced: None,
            method,
            link_type: match link_type.as_str() {
                "live" => LinkType::Live,
                "all" => LinkType::All,
                "dead" => LinkType::Dead,
                _ => LinkType::Invalid,
            },
            rp: RandPermutation::new(),
            next_node: 0,
        })
    }

    fn next_node_index<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<usize> {
        if !self.trace {
            return self
                .rp
                .next(&mut KernelRng(&mut sim.rng))
                .ok_or(SimError::Java {
                    class: "java.util.NoSuchElementException",
                    message: None,
                });
        }
        let n = self.n;
        let traced = self.traced.get_or_insert_with(|| {
            let count = if n < 0 {
                sim.network.size()
            } else {
                n as usize
            };
            (0..count).map(|j| sim.network.get(j)).collect()
        });
        let node = *traced
            .get(self.next_node)
            .ok_or_else(|| SimError::index_out_of_bounds(self.next_node as i64, traced.len()))?;
        self.next_node += 1;
        let index = sim.network.index(node);
        if index < 0 {
            return Err(SimError::index_out_of_bounds(
                index.into(),
                sim.network.capacity(),
            ));
        }
        Ok(index as usize)
    }

    fn next_degree<R: SimRng>(&mut self, sim: &mut Sim<R>) -> SimResult<i32> {
        let i = self.next_node_index(sim)?;
        Ok(match self.link_type {
            LinkType::Live => self.graph.degree(sim, i)? as i32,
            LinkType::All => self.graph.full_degree(sim, i)? as i32,
            LinkType::Dead => (self.graph.full_degree(sim, i)? - self.graph.degree(sim, i)?) as i32,
            LinkType::Invalid => {
                return Err(SimError::runtime(format!("{}: invalid type", self.name)))
            }
        })
    }
}

impl<R: SimRng> Control<R> for DegreeStats {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if !self.trace {
            self.rp.reset(sim.network.size());
        } else {
            self.next_node = 0;
        }
        let nn = if self.n < 0 {
            sim.network.size() as i32
        } else {
            self.n
        };
        match self.method.as_str() {
            "stats" => {
                let mut stats = IncrementalStats::new();
                for _ in 0..nn {
                    stats.add(self.next_degree(sim)?.into());
                }
                sim.println(format_args!(
                    "{}: {}",
                    self.name,
                    stats_string(&stats.to_fields())
                ));
            }
            "freq" => {
                let mut stats = IncrementalFreq::default();
                for _ in 0..nn {
                    stats.add(self.next_degree(sim)?);
                }
                for (value, count) in stats.nonzero() {
                    sim.println(format_args!("{value} {count}"));
                }
                sim.println("\n\n");
            }
            "list" => {
                sim.print(format_args!("{}: ", self.name));
                for _ in 0..nn {
                    let degree = self.next_degree(sim)?;
                    sim.print(format_args!("{degree} "));
                }
                sim.println("");
            }
            _ => {}
        }
        Ok(false)
    }
}
