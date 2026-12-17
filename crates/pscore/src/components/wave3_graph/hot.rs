//! `example.hot`: `InetCoordinates`, `InetInitializer` and `WireInetTopology`.

use super::overlay::OverlayWire;
use crate::components::dynamics::Wiring;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, Pid, Protocol};
use crate::reflect::Method;
use crate::sim::{Sim, SimRng};
use psgraph::Graph;

/// A point in the unit square per node; (-1, -1) until it is set.
pub struct InetCoordinates {
    points: Vec<[f64; 2]>,
}

impl InetCoordinates {
    pub fn new() -> Self {
        InetCoordinates {
            points: vec![[-1.0; 2]],
        }
    }
}

impl Default for InetCoordinates {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: SimRng> Protocol<R> for InetCoordinates {
    fn java_class(&self) -> &'static str {
        "example.hot.InetCoordinates"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.points.push(self.points[from.slot()]);
    }

    fn methods(&self) -> Vec<Method<R>> {
        let mut methods = Method::inherited(self);
        methods.extend([
            Method::getter("getX", |p: &Self, n| p.points[n.slot()][0]),
            Method::setter("setX", |p: &mut Self, n, v| p.points[n.slot()][0] = v),
            Method::getter("getY", |p: &Self, n| p.points[n.slot()][1]),
            Method::setter("setY", |p: &mut Self, n, v| p.points[n.slot()][1] = v),
        ]);
        methods
    }
}

/// Puts the first node in the middle of the unit square and the others at random points.
pub struct InetInitializer {
    pid: Pid,
}

impl InetInitializer {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(InetInitializer {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for InetInitializer {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let (&root, others) = sim.network.nodes().split_first().ok_or(SimError::Java {
            class: "java.lang.NullPointerException",
            message: None,
        })?;
        let coordinates = sim.protocols.column_mut::<InetCoordinates>(self.pid)?;
        coordinates.points[root.slot()] = [0.5; 2];
        for node in others {
            coordinates.points[node.slot()] = [sim.rng.next_double(), sim.rng.next_double()];
        }
        Ok(false)
    }
}

/// Links every node to the earlier node that minimizes hops to the root plus `alpha` times
/// the distance.
pub struct WireInetTopology {
    alpha: f64,
    coord_pid: Pid,
}

impl Wiring for WireInetTopology {
    fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(WireInetTopology {
            alpha: sim.config.get_double_or(&format!("{prefix}.alpha"), 0.5)?,
            coord_pid: sim.config.get_pid(&format!("{prefix}.coord_protocol"))? as Pid,
        })
    }

    fn wire<R: SimRng>(&self, g: &mut OverlayWire<R>, _: &mut R) -> SimResult<()> {
        let nodes = g.network.nodes();
        if nodes.len() < 2 {
            return Ok(());
        }
        let coordinates = g.protocols.column::<InetCoordinates>(self.coord_pid)?;
        let points: Vec<[f64; 2]> = nodes
            .iter()
            .map(|node| coordinates.points[node.slot()])
            .collect();
        let mut hops = vec![0i32; nodes.len()];
        for i in 1..nodes.len() {
            let mut candidate = 0;
            let mut min = f64::INFINITY;
            for j in 0..i {
                let ([x1, y1], [x2, y2]) = (points[i], points[j]);
                if x1 == -1.0 || x2 == -1.0 || y1 == -1.0 || y2 == -1.0 {
                    return Err(SimError::runtime(
                        "Found un-initialized coordinate. Use e.g., InetInitializer class in the config file.",
                    ));
                }
                let distance = ((x1 - x2) * (x1 - x2) + (y1 - y2) * (y1 - y2)).sqrt();
                let value = f64::from(hops[j]) + self.alpha * distance;
                if value < min {
                    min = value;
                    candidate = j;
                }
            }
            hops[i] = hops[candidate] + 1;
            g.set_edge(i as i32, candidate as i32);
        }
        Ok(())
    }
}
