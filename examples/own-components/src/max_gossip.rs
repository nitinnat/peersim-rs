use peersim_core::*;

/// Cycle-driven: a node and a random neighbour both take the larger of their two values.
pub struct MaxGossip {
    /// The value of every node, by [`NodeId::slot`].
    value: Vec<f64>,
}

impl MaxGossip {
    pub fn new() -> Self {
        // One entry, for the prototype node that the others are cloned from.
        MaxGossip { value: vec![0.0] }
    }
}

impl<R: SimRng> Protocol<R> for MaxGossip {
    fn java_class(&self) -> &'static str {
        "user.MaxGossip"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.value.push(self.value[from.slot()]);
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(self)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        Some(self)
    }
}

/// Lets stock components such as `LinearDistribution` set and read the values.
impl SingleValue for MaxGossip {
    fn value(&self, node: NodeId) -> f64 {
        self.value[node.slot()]
    }

    fn set_value(&mut self, node: NodeId, value: f64) {
        self.value[node.slot()] = value;
    }
}

impl<R: SimRng> CdProtocol<R> for MaxGossip {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let linkable = sim.protocols.linkable(sim.linkable_pid(pid)?)?;
        let degree = linkable.degree(node, &sim.network);
        if degree > 0 {
            let i = sim.rng.next_int_bound(degree as i32) as usize;
            let peer = linkable.neighbor(node, i, &sim.network);
            if sim.network.is_up(peer) {
                let max = self.value[node.slot()].max(self.value[peer.slot()]);
                self.value[node.slot()] = max;
                self.value[peer.slot()] = max;
            }
        }
        Ok(())
    }
}
