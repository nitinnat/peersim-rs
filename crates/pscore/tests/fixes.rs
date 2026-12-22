//! Defects of PeerSim 1.0.5 that are fixed unless `compat_1_0_5` is set.

use javarand::JavaRandom;
use psconfig::{Config, Properties};
use pscore::{
    engine, throw, CdProtocol, Control, NodeId, Pid, Protocol, Registry, Sim, SimError,
    SimResult, SimRng, SingleValue, TraceObserver,
};
use pstrace::NullTracer;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

type Rng = JavaRandom<TraceObserver<NullTracer>>;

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

fn run(config: &str, registry: Registry<Rng>, compat: bool) -> (SimResult<()>, Vec<String>) {
    let mut properties = Properties::new();
    properties.compat_1_0_5 = compat;
    properties.load_parsed(config).unwrap();
    let stdout = Captured::default();
    let mut sim = Sim::new(
        Config::new(properties).unwrap(),
        registry,
        JavaRandom::with_observer(0, TraceObserver(NullTracer)),
        Box::new(stdout.clone()),
        0,
    );
    let result = pscore::catch(|| engine::run(&mut sim)).and_then(|r| r).map(|_| ());
    sim.finish().unwrap();
    let text = String::from_utf8(stdout.0.borrow().clone()).unwrap();
    (result, text.lines().filter(|l| !l.is_empty()).map(String::from).collect())
}

#[test]
fn uniform_initializer_respects_min() {
    let config = "random.seed 1\nsimulation.cycles 1\nnetwork.size 1\n\
        protocol.v SingleValueHolder\n\
        control.grow DynamicNetwork\ncontrol.grow.add 50\ncontrol.grow.maxsize 51\n\
        control.grow.init.0 UniformDistribution\n\
        control.grow.init.0.protocol v\ncontrol.grow.init.0.min 100\ncontrol.grow.init.0.max 101\n\
        init.v LinearDistribution\ninit.v.protocol v\ninit.v.max 100\ninit.v.min 100\n\
        control.o SingleValueObserver\ncontrol.o.protocol v\n";
    let min = |compat| -> f64 {
        let (result, lines) = run(config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines.last().unwrap().split(' ').nth(1).unwrap().parse().unwrap()
    };
    assert!(min(false) >= 100.0);
    assert!(min(true) < 1.0);
}

#[test]
fn small_neighbor_lists_grow() {
    let config = "random.seed 1\nsimulation.cycles 1\nnetwork.size 10\n\
        protocol.l IdleProtocol\nprotocol.l.capacity 0\n\
        init.w WireKOut\ninit.w.protocol l\ninit.w.k 4\n";
    assert_eq!(run(config, Registry::new(), false).0, Ok(()));
    assert!(run(config, Registry::new(), true).0.is_err());
}

/// Holds its own index, except that node 0 has no value.
struct Partial(usize);

impl<R: SimRng> Protocol<R> for Partial {
    fn java_class(&self) -> &'static str {
        "user.Partial"
    }

    fn clone_node(&mut self, _: NodeId) {
        self.0 += 1;
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(self)
    }
}

impl SingleValue for Partial {
    fn value(&self, node: NodeId) -> f64 {
        if node.slot() == 1 {
            throw(SimError::Java {
                class: "java.lang.UnsupportedOperationException",
                message: None,
            });
        }
        7.0
    }

    fn set_value(&mut self, _: NodeId, _: f64) {}
}

#[test]
fn observer_skips_nodes_without_a_value() {
    let config = "random.seed 1\nsimulation.cycles 1\nnetwork.size 5\n\
        protocol.p user.Partial\ncontrol.o SingleValueObserver\ncontrol.o.protocol p\n";
    let registry = || {
        let mut registry = Registry::new();
        registry.protocol("user.Partial", |_, _| Ok(Box::new(Partial(0))));
        registry
    };
    let (result, lines) = run(config, registry(), false);
    assert_eq!(result, Ok(()));
    assert!(lines[0].starts_with("control.o: 7.0 7.0 4 7.0"), "{}", lines[0]);
    assert!(run(config, registry(), true).0.is_err());
}

/// Prints the time of every cycle.
struct Ticks;

impl<R: SimRng> Protocol<R> for Ticks {
    fn java_class(&self) -> &'static str {
        "user.Ticks"
    }

    fn clone_node(&mut self, _: NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Ticks {
    fn next_cycle(&mut self, _: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        sim.println(sim.time());
        Ok(())
    }
}

/// Takes the only node down at time 15 and up again at time 35.
struct Outage;

impl<R: SimRng> Control<R> for Outage {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let node = sim.network.get(0);
        match sim.time() {
            15 => sim.network.set_up(node, false),
            35 => sim.network.set_up(node, true),
            _ => return Ok(false),
        }?;
        Ok(false)
    }
}

#[test]
fn cycle_events_can_outlive_an_outage() {
    let ticks = |options: &str, compat| {
        let mut registry = Registry::new();
        registry.protocol("user.Ticks", |_, _| Ok(Box::new(Ticks)));
        registry.control("user.Outage", |_, _| Ok(Box::new(Outage)));
        let config = format!(
            "random.seed 1\nsimulation.endtime 60\nnetwork.size 1\n\
             protocol.t user.Ticks\nprotocol.t.step 10\n\
             init.s CDScheduler\ninit.s.protocol t\ninit.s.nextcycle NextCycleEvent\n{options}\
             control.x user.Outage\ncontrol.x.step 5\n"
        );
        let (result, lines) = run(&config, registry, compat);
        assert_eq!(result, Ok(()));
        lines.iter().map(|l| l.parse().unwrap()).collect::<Vec<i64>>()
    };
    let schedule = "init.s.nextcycle.persistschedule\n";
    let both = "init.s.nextcycle.persistschedule\ninit.s.nextcycle.persistexec\n";
    assert_eq!(ticks("", false), [0, 10]);
    assert_eq!(ticks(schedule, false), [0, 10, 40, 50]);
    assert_eq!(ticks(both, false), [0, 10, 20, 30, 40, 50]);
    assert_eq!(ticks(both, true), [0, 10]);
}
