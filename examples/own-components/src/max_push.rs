use pscore::*;

/// Event-driven: whenever its timer fires, a node sends its value to a random neighbour,
/// which keeps the larger of the two. As in Java, events for a node that is down are lost, so
/// its timer stops for good.
pub struct MaxPush {
    period: i64,
    value: Vec<f64>,
}

struct Timer;

struct Push(f64);

impl Event for Timer {
    fn java_class(&self) -> &'static str {
        "user.Timer"
    }
}

impl Event for Push {
    fn java_class(&self) -> &'static str {
        "user.Push"
    }
}

impl MaxPush {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let name = format!("{prefix}.period");
        let period = sim.config.get_long(&name)?;
        if period < 1 {
            return Err(SimError::illegal_parameter(name, "must be at least 1"));
        }
        Ok(MaxPush {
            period,
            value: vec![0.0],
        })
    }

    fn push<R: SimRng>(&self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let linkable = sim.protocols.linkable(sim.linkable_pid(pid)?)?;
        let degree = linkable.degree(node, &sim.network);
        if degree > 0 {
            let i = sim.rng.next_int_bound(degree as i32) as usize;
            let peer = linkable.neighbor(node, i, &sim.network);
            let push = Box::new(Push(self.value[node.slot()]));
            sim.send(sim.transport_pid(pid)?, node, peer, push, pid)?;
        }
        Ok(())
    }
}

impl<R: SimRng> Protocol<R> for MaxPush {
    fn java_class(&self) -> &'static str {
        "user.MaxPush"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.value.push(self.value[from.slot()]);
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
        Some(self)
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(self)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        Some(self)
    }
}

impl SingleValue for MaxPush {
    fn value(&self, node: NodeId) -> f64 {
        self.value[node.slot()]
    }

    fn set_value(&mut self, node: NodeId, value: f64) {
        self.value[node.slot()] = value;
    }
}

impl<R: SimRng> EdProtocol<R> for MaxPush {
    fn process_event(
        &mut self,
        node: NodeId,
        pid: Pid,
        event: Box<dyn Event>,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        if event.is::<Timer>() {
            self.push(node, pid, sim)?;
            sim.add_event(self.period, Box::new(Timer), node, pid)?;
        } else if let Some(&Push(value)) = event.downcast_ref() {
            self.value[node.slot()] = self.value[node.slot()].max(value);
        }
        Ok(())
    }
}

/// Sets the first timer of every node, at a random time within one period.
pub struct StartTimers {
    pid: Pid,
}

impl StartTimers {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(StartTimers {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for StartTimers {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let period = sim.protocols.column::<MaxPush>(self.pid)?.period;
        for i in 0..sim.network.size() {
            let delay = sim.rng.next_long_bound(period);
            sim.add_event(delay, Box::new(Timer), sim.network.get(i), self.pid)?;
        }
        Ok(false)
    }
}
