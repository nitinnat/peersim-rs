//! How a protocol column leaves `sim.protocols` while its code runs, and comes back.

use peersim_core::*;
use peersim_kernel::RandPermutation;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Captured(Rc<RefCell<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn config(text: &str) -> Config {
    let mut properties = Properties::new();
    properties.load_parsed(text).unwrap();
    Config::new(properties).unwrap()
}

/// Counts the calls for each node, and in the cycle changes the network at random.
struct Chaos {
    calls: Vec<i64>,
    killed: Vec<NodeId>,
    throws: bool,
}

impl Default for Chaos {
    fn default() -> Self {
        Chaos { calls: vec![0], killed: Vec::new(), throws: false }
    }
}

impl<R: SimRng> Protocol<R> for Chaos {
    fn java_class(&self) -> &'static str {
        "user.Chaos"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.calls.push(self.calls[from.slot()]);
    }

    fn on_kill(&mut self, node: NodeId) {
        self.calls[node.slot()] = -100;
        self.killed.push(node);
        if self.throws {
            throw(SimError::runtime("on_kill"));
        }
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Chaos {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        assert!(sim.protocols.get(pid).is_err());
        assert_eq!(sim.state.pid, pid);
        self.calls[node.slot()] += 1;
        let size = sim.network.size();
        let line = format!(
            "{pid} {} {:?} {} {} {size} {}",
            sim.network.id(node),
            sim.state.node,
            sim.state.cycle_t()?,
            self.calls[node.slot()],
            self.killed.len()
        );
        sim.println(line);
        let other = sim.rng.next_int_bound(size as i32) as usize;
        match sim.rng.next_int_bound(12) {
            0 if size > 5 => drop(sim.remove_node(other)?),
            1 => sim.network.set_up(sim.network.get(other), false)?,
            2 => sim.network.set_up(node, false)?,
            3 | 4 => {
                let new = sim.clone_node_with(node, pid, self)?;
                sim.network.add(new)?;
            }
            5 if size > 5 => {
                let i = sim.network.index(node) as usize;
                sim.remove_node(i)?;
            }
            6 if sim.config.contains("reset") && sim.rng.next_int_bound(10) == 0 => {
                if let Some(class) = sim.config.properties().get("swap.a").map(String::from) {
                    sim.config.set_property("protocol.a", &class);
                }
                if let Some(class) = sim.config.properties().get("swap.b").map(String::from) {
                    sim.config.set_property("protocol.b", &class);
                }
                sim.reset_network()?;
                sim.statics::<Resets>().0 += 1;
                if let Ok(column) = sim.protocols.column::<Chaos>(pid) {
                    assert_eq!(column.calls, [0; 31]);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Default)]
struct Resets(u32);

/// The cycle as Java writes it, with one checkout per call.
struct PlainCycle {
    permutation: RandPermutation,
}

impl<R: SimRng> Control<R> for PlainCycle {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let cycle = i64::from(sim.state.cycle()?);
        let shuffle = sim.config.contains("control.c.shuffle");
        if shuffle {
            self.permutation.reset(sim.network.size());
        }
        let names = sim.config.get_names("protocol")?;
        let mut j = 0;
        while j < sim.network.size() {
            let node = if sim.config.contains("control.c.getpair") {
                let size = sim.network.java_size();
                sim.network.get(sim.rng.next_int_bound(size) as usize)
            } else if shuffle {
                match self.permutation.next(&mut KernelRng(&mut sim.rng)) {
                    Some(index) => sim.network.get(index),
                    None => {
                        return Err(SimError::Java {
                            class: "java.util.NoSuchElementException",
                            message: None,
                        })
                    }
                }
            } else {
                sim.network.get(j)
            };
            j += 1;
            if !sim.network.is_up(node) {
                continue;
            }
            sim.state.node = node;
            sim.state.set_cycle_t(j as i32 - 1);
            let resets = sim.statics::<Resets>().0;
            for (pid, name) in names.iter().enumerate() {
                if !sim.scheduler(name, true)?.active(cycle) {
                    continue;
                }
                sim.state.pid = pid;
                sim.next_cycle(pid, node)?;
                // the slot of the dead node is another node's now
                if sim.statics::<Resets>().0 != resets || !sim.network.is_up(node) {
                    break;
                }
            }
        }
        Ok(false)
    }
}

/// Prints the global state and the state of all nodes.
struct Dump;

impl<R: SimRng> Control<R> for Dump {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut text = format!(
            "{} {:?} {} {}\n",
            sim.state.pid,
            sim.state.node,
            sim.state.cycle_t()?,
            sim.rng.next_int_bound(1000)
        );
        for pid in 0..sim.protocols.len() {
            if let Ok(chaos) = sim.protocols.column::<Chaos>(pid) {
                text += &format!("{:?} {:?}\n", chaos.calls, chaos.killed);
            }
        }
        for &node in sim.network.nodes() {
            text += &format!("{} {}, ", sim.network.id(node), sim.network.is_up(node));
        }
        sim.println(text);
        Ok(false)
    }
}

struct Grow;

impl<R: SimRng> Control<R> for Grow {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let node = sim.clone_node(NodeId::PROTOTYPE)?;
        sim.network.add(node)?;
        sim.println(sim.network.size());
        Ok(false)
    }
}

fn registry() -> Registry<UntracedRng> {
    let mut registry = Registry::new();
    registry.protocol("user.Chaos", |_, _| Ok(Box::new(Chaos::default())));
    registry.control("user.PlainCycle", |_, _| {
        Ok(Box::new(PlainCycle { permutation: RandPermutation::new() }))
    });
    registry.control("user.Grow", |_, _| Ok(Box::new(Grow)));
    registry.control("user.Dump", |_, _| Ok(Box::new(Dump)));
    registry
}

#[test]
fn a_cycle_equals_one_checkout_per_node() {
    let run = |cycle: &str, text: &str| {
        let stdout = Captured::default();
        let text = format!(
            "{text}simulation.nodefaultcycle\nnetwork.size 30\n\
             control.c {cycle}\ncontrol.d user.Dump\n"
        );
        let mut sim = Sim::untraced(config(&text), registry(), Box::new(stdout.clone()));
        let result = catch(|| engine::run(&mut sim)).and_then(|result| result);
        let output = String::from_utf8(stdout.0.borrow().clone()).unwrap();
        (format!("{result:?}"), output)
    };
    let mut lines = 0;
    for protocols in [
        "protocol.a user.Chaos\n",
        "protocol.a IdleProtocol\nprotocol.b user.Chaos\n",
        "protocol.a user.Chaos\nprotocol.b IdleProtocol\n",
        "protocol.a user.Chaos\nprotocol.b IdleProtocol\nprotocol.b.step 2\n",
        "protocol.a user.Chaos\nprotocol.b user.Chaos\nprotocol.b.step 2\n",
        "protocol.a user.Chaos\nprotocol.b DaemonProtocol\nprotocol.b.cstep 7\n\
         protocol.b.control.x user.Dump\n",
        "protocol.b DaemonProtocol\nprotocol.b.cstep 7\nprotocol.b.control.x user.Dump\n",
        "protocol.b IdleProtocol\n",
        // the reset brings protocols of other classes
        "protocol.a user.Chaos\nprotocol.b IdleProtocol\nswap.b user.Chaos\n",
        "protocol.a user.Chaos\nprotocol.a.cstep 7\nprotocol.a.control.x user.Grow\n\
         swap.a DaemonProtocol\n",
    ] {
        for order in ["", "control.c.getpair\n", "control.c.shuffle\n"] {
            for reset in ["", "reset\n"] {
                for seed in 0..10 {
                    let text = format!(
                        "random.seed {seed}\nsimulation.cycles 6\n{protocols}{order}{reset}"
                    );
                    let expected = run("user.PlainCycle", &text);
                    assert_eq!(run("FullNextCycle", &text), expected, "{text}");
                    lines += expected.1.lines().count();
                }
            }
        }
    }
    assert!(lines > 40_000, "{lines}");
}

fn network() -> Sim<UntracedRng> {
    let text = "network.size 3\nprotocol.a user.Chaos\nprotocol.b user.Chaos\n";
    let mut sim = Sim::untraced(config(text), registry(), Box::new(std::io::sink()));
    sim.reset_network().unwrap();
    sim
}

#[test]
fn a_reset_in_a_callback_replaces_the_column() {
    let mut sim = network();
    let old = sim.network.nodes().to_vec();
    sim.with_column::<Chaos, _>(0, |outer, sim| {
        outer.calls[0] = 5;
        sim.with_column::<Chaos, _>(1, |_, sim| {
            sim.reset_network()?;
            sim.with_column::<Chaos, _>(0, |new, sim| {
                assert_eq!(new.calls, [0; 4]);
                sim.remove_last_node()?;
                Ok(())
            })?;
            // the nodes of the old network are not killed in the new column
            let killed = &sim.protocols.column::<Chaos>(0)?.killed;
            assert_eq!(*killed, [old[2]]);
            Ok(())
        })
    })
    .unwrap();
    for pid in [0, 1] {
        let column = sim.protocols.column::<Chaos>(pid).unwrap();
        assert_eq!(column.calls, [0, 0, 0, -100]);
        assert_eq!(column.killed.len(), 1);
    }
}

#[test]
fn a_failed_reset_in_a_callback_is_an_error() {
    let mut sim = network();
    let result = sim.with_protocol(1, |_, sim| {
        sim.config.set_property("protocol.a", "user.Missing");
        sim.reset_network()
    });
    assert!(result.is_err());
}

#[test]
fn a_recovered_throw_returns_the_column() {
    let mut sim = network();
    let last = sim.network.get(2);
    let thrown = catch(|| {
        sim.with_column::<Chaos, ()>(0, |chaos, sim| {
            chaos.calls[0] = 5;
            sim.with_protocol(1, |_, sim| {
                sim.remove_last_node()?;
                throw(SimError::runtime("handler"))
            })
        })
    });
    assert_eq!(thrown, Err(SimError::runtime("handler")));
    for (pid, prototype) in [(0, 5), (1, 0)] {
        let column = sim.protocols.column::<Chaos>(pid).unwrap();
        assert_eq!(column.calls, [prototype, 0, 0, -100]);
        assert_eq!(column.killed, [last]);
    }
}

#[test]
fn a_throw_of_on_kill_returns_the_column() {
    for handler_throws in [false, true] {
        let mut sim = network();
        let thrown = catch(|| {
            sim.with_column::<Chaos, ()>(0, |chaos, sim| {
                chaos.throws = true;
                sim.remove_last_node()?;
                sim.remove_last_node()?;
                if handler_throws {
                    throw(SimError::runtime("handler"));
                }
                Ok(())
            })
        });
        let message = if handler_throws { "handler" } else { "on_kill" };
        assert_eq!(thrown, Err(SimError::runtime(message)));
        assert_eq!(sim.protocols.column::<Chaos>(0).unwrap().killed.len(), 2);
    }
}
