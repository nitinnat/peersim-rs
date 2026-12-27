use peersim_core::*;

/// Event-driven: whenever its timer fires, a node sends its value to a random neighbour,
/// which keeps the larger of the two. As in Java, events for a node that is down are lost, so
/// its timer stops for good.
///
/// The handlers only change their own node, so this is a [`LocalProtocol`], which can also run
/// in time windows (`simulation.threads=1`).
pub struct MaxPush {
    period: i64,
}

#[derive(Clone)]
pub enum Message {
    Timer,
    Push(f64),
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Timer => "user.Timer",
            Message::Push(_) => "user.Push",
        }
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        Some(Box::new(self.clone()))
    }
}

impl MaxPush {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let name = format!("{prefix}.period");
        let period = sim.config.get_long(&name)?;
        if period < 1 {
            return Err(SimError::illegal_parameter(name, "must be at least 1"));
        }
        Ok(MaxPush { period })
    }
}

impl LocalProtocol for MaxPush {
    /// The value.
    type Node = f64;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        "user.MaxPush"
    }

    fn message(&self, value: &mut f64, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        match message {
            Message::Timer => {
                if let Some(peer) = ctx.random_neighbor()? {
                    ctx.send(peer, Message::Push(*value))?;
                }
                ctx.send_self(self.period, Message::Timer)?;
            }
            Message::Push(received) => *value = value.max(received),
        }
        Ok(())
    }

    fn value(value: &f64) -> Option<f64> {
        Some(*value)
    }

    fn set_value(node: &mut f64, value: f64) {
        *node = value;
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
        let period = sim.protocols.column::<Local<MaxPush>>(self.pid)?.protocol().period;
        for i in 0..sim.network.size() {
            let delay = sim.rng.next_long_bound(period);
            sim.add_event(delay, Box::new(Message::Timer), sim.network.get(i), self.pid)?;
        }
        Ok(false)
    }
}
