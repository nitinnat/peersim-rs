use crate::error::{catch, SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, NodeInitializer, Pid};
use crate::reflect::{find_action, RunFn};
use crate::sim::{Sim, SimRng};

/// `peersim.dynamics.MethodInvoker`: calls a `void` method without arguments on one
/// protocol, or on every protocol that has it.
pub struct MethodInvoker<R: SimRng> {
    methods: Vec<(Pid, RunFn<R>)>,
}

impl<R: SimRng> MethodInvoker<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let parameter = format!("{prefix}.method");
        let name = sim.config.get_string(&parameter)?;
        let protocol = format!("{prefix}.protocol");
        let mut methods = Vec::new();
        if sim.config.contains(&protocol) {
            let pid = sim.config.get_pid(&protocol)? as Pid;
            let run = find_action(sim.protocols.get(pid)?, &name).map_err(|e| {
                SimError::illegal_parameter(
                    parameter,
                    format!("java.lang.NoSuchMethodException: {e}"),
                )
            })?;
            methods.push((pid, run));
        } else {
            for pid in 0..sim.protocols.prototype_size()? {
                if let Ok(run) = find_action(sim.protocols.get(pid)?, &name) {
                    methods.push((pid, run));
                }
            }
            if methods.is_empty() {
                return Err(SimError::illegal_parameter(
                    parameter,
                    format!("No protocols found that implement 'void {name}()'"),
                ));
            }
        }
        Ok(MethodInvoker { methods })
    }
}

impl<R: SimRng> NodeInitializer<R> for MethodInvoker<R> {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        for (pid, run) in &self.methods {
            sim.state.node = node;
            sim.state.pid = *pid;
            // an exception of the reflective call is printed and ends the run
            catch(|| run(sim.protocols.get_mut(*pid)?, node))
                .and_then(|result| result)
                .map_err(|e| match e {
                    SimError::Unsupported(_) | SimError::Exit { .. } => e,
                    _ => SimError::Exit {
                        code: 1,
                        stderr: format!("java.lang.reflect.InvocationTargetException\nCaused by: {e}"),
                    },
                })?;
        }
        Ok(())
    }
}

impl<R: SimRng> Control<R> for MethodInvoker<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut i = 0;
        while i < sim.network.size() {
            self.initialize(sim.network.get(i), sim)?;
            i += 1;
        }
        Ok(false)
    }
}
