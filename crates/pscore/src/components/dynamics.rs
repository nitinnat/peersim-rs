//! `peersim.dynamics`: `WireKOut`, `DynamicNetwork` and `RandNI`.

use super::core::OverlayGraph;
use super::java_round;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, NodeInitializer, Pid};
use crate::sim::{Sim, SimRng};

/// The parameters every `WireGraph` subclass reads.
pub struct WireGraph {
    pid: Option<Pid>,
    pack: bool,
    undir: bool,
}

impl WireGraph {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let protocol = format!("{prefix}.protocol");
        Ok(WireGraph {
            pid: if sim.config.contains(&protocol) {
                Some(sim.config.get_pid(&protocol)? as Pid)
            } else {
                None
            },
            pack: sim.config.contains(&format!("{prefix}.pack")),
            undir: sim.config.contains(&format!("{prefix}.undir"))
                | sim.config.contains(&format!("{prefix}.undirected")),
        })
    }

    /// `WireGraph.execute` around the subclass's `wire`.
    pub fn execute<R: SimRng>(
        &self,
        sim: &mut Sim<R>,
        wire: impl FnOnce(&mut Sim<R>, OverlayGraph) -> SimResult<()>,
    ) -> SimResult<bool> {
        let Some(pid) = self.pid else {
            return Err(SimError::runtime(
                "Neither a protocol, nor a graph is specified.",
            ));
        };
        if sim.network.size() == 0 {
            return Ok(false);
        }
        let graph = OverlayGraph {
            pid,
            wire_directed: !self.undir,
        };
        wire(sim, graph)?;
        if self.pack {
            let linkable = sim.protocols.linkable_mut(pid)?;
            for &node in sim.network.nodes() {
                linkable.pack(node);
            }
        }
        Ok(false)
    }
}

/// Gives every node `k` random out-links.
pub struct WireKOut {
    base: WireGraph,
    k: i32,
}

impl WireKOut {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(WireKOut {
            base: WireGraph::new(prefix, sim)?,
            k: sim.config.get_int(&format!("{prefix}.k"))?,
        })
    }
}

/// `GraphFactory.wireKOut` on the overlay.
fn wire_k_out<R: SimRng>(sim: &mut Sim<R>, graph: OverlayGraph, k: i32) -> SimResult<()> {
    let n = sim.network.size();
    if n < 2 {
        return Ok(());
    }
    let k = if n as i64 <= k.into() {
        n - 1
    } else {
        k.max(0) as usize
    };
    let mut nodes: Vec<usize> = (0..n).collect();
    for i in 0..n {
        let mut j = 0;
        while j < k {
            let newedge = j + sim.rng.next_int_bound((n - j) as i32) as usize;
            nodes.swap(j, newedge);
            if nodes[j] != i {
                graph.set_edge(sim, i, nodes[j])?;
                j += 1;
            }
        }
    }
    Ok(())
}

impl<R: SimRng> Control<R> for WireKOut {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let k = self.k;
        self.base
            .execute(sim, |sim, graph| wire_k_out(sim, graph, k))
    }
}

/// Adds or removes nodes.
pub struct DynamicNetwork<R: SimRng> {
    add: f64,
    substitute: bool,
    minsize: i32,
    maxsize: i32,
    inits: Vec<Box<dyn NodeInitializer<R>>>,
}

impl<R: SimRng> DynamicNetwork<R> {
    pub fn new(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let add = sim.config.get_double(&format!("{prefix}.add"))?;
        let substitute = sim.config.contains(&format!("{prefix}.substitute"));
        let mut inits = Vec::new();
        for name in sim.config.get_names(&format!("{prefix}.init"))? {
            inits.push(sim.new_node_initializer(&name)?);
        }
        Ok(DynamicNetwork {
            add,
            substitute,
            inits,
            maxsize: sim
                .config
                .get_int_or(&format!("{prefix}.maxsize"), i32::MAX)?,
            minsize: sim.config.get_int_or(&format!("{prefix}.minsize"), 0)?,
        })
    }
}

impl<R: SimRng> Control<R> for DynamicNetwork<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let add = self.add;
        let size = sim.network.size() as i32;
        if add == 0.0 {
            return Ok(false);
        }
        if !self.substitute
            && ((self.maxsize <= size && add > 0.0) || (self.minsize >= size && add < 0.0))
        {
            return Ok(false);
        }
        let (mut toadd, mut toremove) = (0, 0);
        if add > 0.0 {
            toadd = java_round(if add < 1.0 {
                add * f64::from(size)
            } else {
                add
            }) as i32;
            if !self.substitute && toadd > self.maxsize.wrapping_sub(size) {
                toadd = self.maxsize.wrapping_sub(size);
            }
            if self.substitute {
                toremove = toadd;
            }
        } else if add < 0.0 {
            toremove = java_round(if add > -1.0 {
                -add * f64::from(size)
            } else {
                -add
            }) as i32;
            if !self.substitute && toremove > size - self.minsize {
                toremove = size - self.minsize;
            }
            if self.substitute {
                toadd = toremove;
            }
        }
        for _ in 0..toremove {
            let size = sim.network.size() as i32;
            let victim = sim.rng.next_int_bound(size) as usize;
            sim.remove_node(victim)?;
        }
        for _ in 0..toadd {
            let node = sim.clone_node(NodeId::PROTOTYPE)?;
            for init in &mut self.inits {
                init.initialize(node, sim)?;
            }
            sim.network.add(node);
        }
        Ok(false)
    }
}

/// Links a new node to `k` random nodes.
pub struct RandNI {
    pid: Pid,
    k: i32,
    pack: bool,
}

impl RandNI {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(RandNI {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
            k: sim.config.get_int(&format!("{prefix}.k"))?,
            pack: sim.config.contains(&format!("{prefix}.pack")),
        })
    }
}

impl<R: SimRng> NodeInitializer<R> for RandNI {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        let size = sim.network.size();
        if size == 0 {
            return Ok(());
        }
        let linkable = sim.protocols.linkable_mut(self.pid)?;
        for _ in 0..self.k {
            let r = sim.rng.next_int_bound(size as i32) as usize;
            linkable.add_neighbor(node, sim.network.get(r), &sim.network, &sim.state)?;
        }
        if self.pack {
            linkable.pack(node);
        }
        Ok(())
    }
}

/// Links a new node to one fixed node, the first of the network that is up.
pub struct StarNI {
    pid: Pid,
    pack: bool,
    center: Option<NodeId>,
}

impl StarNI {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(StarNI {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
            pack: sim.config.contains(&format!("{prefix}.pack")),
            center: None,
        })
    }
}

impl<R: SimRng> NodeInitializer<R> for StarNI {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        if sim.network.size() == 0 {
            return Ok(());
        }
        let mut i = 0;
        while self.center.is_none_or(|c| !sim.network.is_up(c)) && i < sim.network.size() {
            self.center = Some(sim.network.get(i));
            i += 1;
        }
        let Some(center) = self.center else {
            return Ok(());
        };
        let linkable = sim.protocols.linkable_mut(self.pid)?;
        linkable.add_neighbor(node, center, &sim.network, &sim.state)?;
        if self.pack {
            linkable.pack(node);
        }
        Ok(())
    }
}
