//! What a program sets up before a run: node classes, constructors with data, random streams and
//! regular graphs.

use peersim_core::cli::Components;
use peersim_core::results::{self, Outcome};
use peersim_core::*;
use std::rc::Rc;

fn run<C: Components>(config: &str, compat: bool) -> Outcome {
    let mut properties = Properties::new();
    properties.compat_1_0_5 = compat;
    properties.load_parsed(config).unwrap();
    results::run::<C>(properties)
}

fn lines<C: Components>(config: &str, compat: bool) -> Vec<String> {
    let outcome = run::<C>(config, compat);
    assert_eq!(outcome.result, Ok(()), "{}", outcome.stderr);
    outcome.stdout.lines().filter(|line| !line.is_empty()).map(String::from).collect()
}

/// Prints what `text` makes of the simulation.
struct Print<F>(F);

impl<R: SimRng, F: FnMut(&mut Sim<R>) -> SimResult<String>> Control<R> for Print<F> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let line = (self.0)(sim)?;
        sim.println(line);
        Ok(false)
    }
}

#[derive(Default)]
struct Zone(i32);

struct Mine;

impl Components for Mine {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.node("user.ZoneNode", |prefix, sim| {
            assert_eq!(sim.protocols.prototype_size(), Ok(0));
            sim.statics::<Zone>().0 *= sim.config.get_int(&format!("{prefix}.zone"))?;
            Ok(())
        });
        registry.static_init("user.ZoneNode", |sim| {
            sim.statics::<Zone>().0 = 2;
            Ok(())
        });
        registry.control("user.Zone", |_, _| {
            Ok(Box::new(Print(|sim: &mut Sim<R>| Ok(sim.statics::<Zone>().0.to_string()))))
        });
        let data = Rc::new(vec![1, 2, 3]);
        registry.control("user.Data", move |_, _| {
            let data = Rc::clone(&data);
            Ok(Box::new(Print(move |sim: &mut Sim<R>| {
                Ok(format!("{} {}", data[sim.cycle()? as usize], Rc::strong_count(&data)))
            })))
        });
        // draws from the shared generator as often as `noise` says, which must not matter
        registry.control("user.Draw", |prefix, sim| {
            let noise = sim.config.get_int("noise")?;
            let mut own = sim.stream(prefix);
            let nodes = sim.node_streams(prefix);
            Ok(Box::new(Print(move |sim: &mut Sim<R>| {
                for _ in 0..noise {
                    sim.rng.next_int();
                }
                let last = sim.network.get(sim.network.size() - 1);
                let mut node = nodes.node(last, &sim.network, 0);
                Ok(format!("{} {}", own.next_int(), node.next_int()))
            })))
        });
        registry.protocol("user.Walk", |prefix, sim| {
            let peers = sim.node_streams(prefix);
            Ok(Box::new(Local::new(Walk { peers }, (0, 0.0))))
        });
    }
}

const BASE: &str = "random.seed 1\nsimulation.cycles 3\nnetwork.size 4\n";

#[test]
fn a_registered_node_class_can_be_named() {
    for compat in [false, true] {
        let config = format!("{BASE}control.z user.Zone\nnetwork.node");
        assert_eq!(lines::<Mine>(&format!("{config} ZoneNode\nnetwork.node.zone 7\n"), compat), ["14"; 3]);
        assert_eq!(lines::<Mine>(&format!("{config} GeneralNode\n"), compat), ["0"; 3]);
        let missing = run::<Mine>(&format!("{config} ZoneNode\n"), compat).result.unwrap_err().to_string();
        assert!(missing.contains("network.node.zone"), "{missing}");
        let other = run::<Mine>(&format!("{config} IdleProtocol\n"), compat).result.unwrap_err().to_string();
        assert!(other.contains("peersim.core.Node"), "{other}");
    }
}

#[test]
fn a_constructor_can_hold_data() {
    assert_eq!(lines::<Mine>(&format!("{BASE}control.d user.Data\n"), false), ["1 2", "2 2", "3 2"]);
}

#[test]
fn streams_do_not_depend_on_other_draws() {
    let draws = |seed, noise, control| {
        let config = format!(
            "random.seed {seed}\nsimulation.cycles 3\nsimulation.experiments 2\nnetwork.size 4\n\
             noise {noise}\ncontrol.{control} user.Draw\n"
        );
        lines::<Mine>(&config, false)
    };
    let expected = draws(1, 0, "a");
    // the noise also changes the seed of the second experiment
    assert_eq!(draws(1, 3, "a"), expected);
    let column = |i, lines: &[String]| -> Vec<String> {
        lines.iter().map(|line| line.split(' ').nth(i).unwrap().to_string()).collect()
    };
    let own = [column(0, &expected), column(0, &draws(2, 0, "a")), column(0, &draws(1, 0, "b"))].concat();
    assert_eq!(own.iter().collect::<std::collections::HashSet<_>>().len(), 18, "{own:?}");
    let node = column(1, &expected);
    assert!(node[0] == node[2] && node[3] == node[5] && node[0] != node[3] && node[0] != own[0], "{node:?}");
}

/// A node adds the numbers of its own stream, and draws others from the generator of the engine.
struct Walk {
    peers: NodeStreams,
}

struct Tick;

impl Event for Tick {
    fn java_class(&self) -> &'static str {
        "user.Tick"
    }
}

impl LocalProtocol for Walk {
    type Node = (u64, f64);
    type Message = Tick;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "user.Walk"
    }

    fn cycle(&self, (draws, sum): &mut (u64, f64), ctx: &mut impl LocalCtx<Tick>) -> SimResult<()> {
        ctx.rng().next_int();
        let mut rng = self.peers.node(ctx.node(), ctx.network(), *draws);
        *sum += rng.next_double() + f64::from(rng.next_int_bound(10));
        *draws = rng.draws();
        Ok(())
    }

    fn message(&self, _: &mut (u64, f64), _: Tick, _: &mut impl LocalCtx<Tick>) -> SimResult<()> {
        Ok(())
    }

    fn value(node: &(u64, f64)) -> Option<f64> {
        Some(node.1)
    }
}

#[test]
fn node_streams_are_the_same_in_every_engine() {
    let common = "random.seed 1\nnetwork.size 200\nprotocol.w user.Walk\n\
        control.o SingleValueObserver\ncontrol.o.protocol w\ncontrol.o.FINAL\ncontrol.o.at -1\n";
    let event_driven = format!(
        "{common}simulation.endtime 1000\nprotocol.w.step 100\nprotocol.w.linkable l\nprotocol.l IdleProtocol\n\
         protocol.w.transport t\nprotocol.t UniformRandomTransport\nprotocol.t.mindelay 10\nprotocol.t.maxdelay 20\n\
         init.s CDScheduler\ninit.s.protocol w\n"
    );
    let values = |config: &str| {
        let line = lines::<Mine>(config, false).pop().unwrap();
        line.split_once(' ').unwrap().1.to_string()
    };
    let expected = values(&format!("{common}simulation.cycles 10\n"));
    assert_eq!(values(&event_driven), expected);
    for threads in 1..=3 {
        assert_eq!(values(&format!("{event_driven}simulation.threads {threads}\n")), expected);
    }
}

#[test]
fn wires_a_regular_graph() {
    let config = |size, k| {
        format!(
            "random.seed 1\nsimulation.cycles 1\nnetwork.size {size}\nprotocol.l IdleProtocol\n\
             init.w WireRegularRandom\ninit.w.protocol l\ninit.w.k {k}\n\
             control.d DegreeStats\ncontrol.d.protocol l\n\
             control.c ConnectivityObserver\ncontrol.c.protocol l\ncontrol.c.type scc\n"
        )
    };
    for compat in [false, true] {
        for undir in ["", "init.w.undir\n"] {
            let lines = lines::<Mine>(&(config(1000, 5) + undir), compat);
            assert_eq!(lines, ["control.c: {0=1000}", "control.d: 5.0 5.0 1000 5.0 0.0 1000 1000"]);
        }
        let error = |size, k| run::<Mine>(&config(size, k), compat).result.unwrap_err().to_string();
        assert!(error(5, 3).contains("init.w.k"), "{}", error(5, 3));
        assert!(error(5, 3).contains("both numbers are odd"), "{}", error(5, 3));
        assert!(error(4, 4).contains("not less than the number of nodes"), "{}", error(4, 4));
    }
}
