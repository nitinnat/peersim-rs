//! Slots of dead nodes are reused once nothing refers to them, which no result shows.

use peersim_javarand::JavaRandom;
use peersim_config::{Config, Properties};
use peersim_core::{
    engine, CdProtocol, Control, NodeId, Pid, Protocol, Registry, Sim, SimResult, SimRng,
    TraceObserver,
};
use peersim_trace::NullTracer;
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

/// The output of a run and the slots it ended with.
fn run(config: &str, registry: Registry<Rng>, reuse: Option<bool>) -> (String, usize) {
    let mut properties = Properties::new();
    properties.load_parsed(config).unwrap();
    let stdout = Captured::default();
    let mut sim = Sim::new(
        Config::new(properties).unwrap(),
        registry,
        JavaRandom::with_observer(0, TraceObserver(NullTracer)),
        Box::new(stdout.clone()),
        0,
    );
    sim.reuse_slots = reuse.unwrap_or(sim.reuse_slots);
    engine::run(&mut sim).unwrap();
    sim.finish().unwrap();
    let text = String::from_utf8(stdout.0.borrow().clone()).unwrap();
    (text, sim.network.slots())
}

const CHURN: &str = "random.seed 3\nnetwork.size 200\n\
    control.d DynamicNetwork\ncontrol.d.add 100\ncontrol.d.substitute\n\
    control.d.init.0 RandNI\ncontrol.d.init.0.protocol l\ncontrol.d.init.0.k 5\n\
    control.d.init.3 UniformDistribution\ncontrol.d.init.3.protocol v\n\
    control.d.init.3.max 200\ncontrol.d.init.3.min 1\n\
    init.w WireKOut\ninit.w.protocol l\ninit.w.k 5\n\
    init.v LinearDistribution\ninit.v.protocol v\ninit.v.max 200\ninit.v.min 1\n\
    control.v SingleValueObserver\ncontrol.v.protocol v\n\
    control.g DegreeStats\ncontrol.g.protocol l\ncontrol.g.linktype dead\n";

const NEWSCAST: &str = "simulation.cycles 100\n\
    protocol.l example.newscast.SimpleNewscast\nprotocol.l.cache 8\n\
    protocol.v AverageFunction\nprotocol.v.linkable l\n";

const EVENTS: &str = "simulation.endtime 10000\n\
    protocol.t UniformRandomTransport\nprotocol.t.mindelay 50\nprotocol.t.maxdelay 3000\n\
    protocol.l IdleProtocol\nprotocol.v example.edaggregation.AverageED\n\
    protocol.v.linkable l\nprotocol.v.transport t\nprotocol.v.step 100\n\
    init.x CDScheduler\ninit.x.protocol v\n\
    control.d.init.1 CDScheduler\ncontrol.d.init.1.protocol v\n\
    control.d.step 100\ncontrol.v.step 100\ncontrol.g.step 100\n";

#[test]
fn stock_churn_reuses_slots_without_a_trace() {
    for engine in [NEWSCAST, EVENTS] {
        let config = format!("{CHURN}{engine}");
        let (output, slots) = run(&config, Registry::new(), None);
        let (expected, all) = run(&config, Registry::new(), Some(false));
        assert_eq!(output, expected);
        assert!(all > 9_000 && slots < 6_000, "{slots} of {all}");
    }
}

#[test]
fn nodes_kept_by_initializers_and_observers_are_pinned() {
    let star = "control.d.init.2 StarNI\ncontrol.d.init.2.protocol l\n";
    let trace = "control.t DegreeStats\ncontrol.t.protocol l\ncontrol.t.trace\n\
        control.t.n 5\ncontrol.t.at 0\n";
    for option in [star, trace] {
        let config = format!("{CHURN}{NEWSCAST}{option}");
        let (output, slots) = run(&config, Registry::new(), None);
        let (expected, all) = run(&config, Registry::new(), Some(false));
        assert_eq!(output, expected);
        assert!(all > 9_000 && slots < 6_000, "{slots} of {all}");
    }
}

/// Remembers a random node for every node, with its ID, for good.
struct Friends {
    of: Vec<Option<(NodeId, i64)>>,
    reported: usize,
}

impl<R: SimRng> Protocol<R> for Friends {
    fn java_class(&self) -> &'static str {
        "user.Friends"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.of.push(self.of[from.slot()]);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.of[to.slot()] = self.of[from.slot()];
    }

    fn node_refs(&self, node: NodeId, visit: &mut dyn FnMut(NodeId)) {
        self.of[node.slot()].iter().for_each(|&(friend, _)| visit(friend));
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Friends {
    fn next_cycle(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let (friend, id) = *self.of[node.slot()].get_or_insert_with(|| {
            let size = sim.network.size() as i32;
            let friend = sim.network.get(sim.rng.next_int_bound(size) as usize);
            (friend, sim.network.id(friend))
        });
        assert_eq!(sim.network.id(friend), id);
        if !sim.network.is_up(friend) {
            self.reported += 1;
            sim.println(self.reported);
        }
        Ok(())
    }
}

#[test]
fn user_components_opt_in() {
    let config = CHURN.replace("add 100", "add 20")
        + "simulation.cycles 400\nprotocol.l IdleProtocol\n\
           protocol.v SingleValueHolder\nprotocol.z user.Friends\n";
    let registry = || {
        let mut registry = Registry::new();
        registry.protocol("user.Friends", |_, _| {
            Ok(Box::new(Friends { of: vec![None], reported: 0 }))
        });
        registry
    };
    let (expected, all) = run(&config, registry(), None);
    let (output, slots) = run(&config, registry(), Some(true));
    assert_eq!(output, expected);
    assert!(expected.lines().count() > 10_000);
    assert!(all > 8_000 && slots < 3_000, "{slots} of {all}");
}

/// Clones nodes that it never adds to the network.
struct Discard;

impl<R: SimRng> Control<R> for Discard {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for _ in 0..100 {
            sim.clone_node(NodeId::PROTOTYPE)?;
        }
        Ok(false)
    }
}

#[test]
fn clones_that_are_dropped_free_their_slots() {
    let config = "random.seed 1\nsimulation.cycles 100\nnetwork.size 5\n\
        protocol.l IdleProtocol\ncontrol.d user.Discard\n";
    let mut registry = Registry::new();
    registry.control("user.Discard", |_, _| Ok(Box::new(Discard)));
    let (_, slots) = run(config, registry, Some(true));
    assert!(slots < 1_500, "{slots}");
}
