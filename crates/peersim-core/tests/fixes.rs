//! Defects of PeerSim 1.0.5 that are fixed unless `compat_1_0_5` is set.

use peersim_javarand::JavaRandom;
use peersim_config::{Config, Properties};
use peersim_core::{
    engine, throw, CdProtocol, Control, NodeId, Pid, Protocol, Registry, Sim, SimError,
    SimResult, SimRng, SingleValue, TraceObserver,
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
    let result = peersim_core::catch(|| engine::run(&mut sim)).and_then(|r| r).map(|_| ());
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

/// Clocks near 1.7e9 seconds, off by up to 10.
#[test]
fn variance_does_not_cancel() {
    let config = "random.seed 1\nsimulation.cycles 30\nnetwork.size 1000\n\
        protocol.lnk IdleProtocol\n\
        protocol.avg example.aggregation.AverageFunction\nprotocol.avg.linkable lnk\n\
        init.net WireKOut\ninit.net.protocol lnk\ninit.net.k 20\n\
        init.clock UniformDistribution\ninit.clock.protocol avg\n\
        init.clock.min 1700000000\ninit.clock.max 1700000010\n\
        control.o example.aggregation.AverageObserver\ncontrol.o.protocol avg\n\
        control.o.accuracy 0.01\n";
    let variances = |compat| -> Vec<f64> {
        let (result, lines) = run(config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines.iter().map(|line| line.split(' ').nth(6).unwrap().parse().unwrap()).collect()
    };
    let fixed = variances(false);
    assert!((7.5..9.0).contains(&fixed[0]), "{fixed:?}");
    assert!(fixed.windows(2).all(|pair| (0.2..0.4).contains(&(pair[1] / pair[0]))), "{fixed:?}");
    let (last, before) = fixed.split_last().unwrap();
    assert!(*last <= 1e-4 && before.iter().all(|&variance| variance > 1e-4), "{fixed:?}");
    let compat = variances(true);
    assert!(compat[0] > 1000.0 || compat[0] == 0.0, "{compat:?}");
}

#[test]
fn clustering_is_zero_below_two_neighbors() {
    let output = |size, wiring: &str, compat| {
        let config = format!(
            "random.seed 1\nsimulation.cycles 1\nnetwork.size {size}\nprotocol.l IdleProtocol\n\
             init.w {wiring}\ninit.w.protocol l\n\
             control.a GraphStats\ncontrol.a.protocol l\ncontrol.a.undir\ncontrol.a.nc -1\n\
             control.b Clustering\ncontrol.b.protocol l\ncontrol.b.undir\n"
        );
        let (result, lines) = run(&config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines.join("\n")
    };
    assert_eq!(
        output(5, "WireStar", false),
        "control.a: 0.0 \ncontrol.b: 0.0 0.0 5 0.0 0.0 5 5"
    );
    assert!(output(5, "WireStar", true).starts_with("control.a: 0.8 \ncontrol.b: 0.0 1.0 5 0.8 "));
    let isolated = "WireKOut\ninit.w.k 0";
    assert!(output(5, isolated, false).starts_with("control.a: 0.0 "));
    assert!(output(5, isolated, true).starts_with("control.a: NaN "));
    let clique = "WireKOut\ninit.w.k 4";
    assert_eq!(output(5, clique, false), output(5, clique, true));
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

#[test]
fn logical_operators_and_comparisons_give_integers() {
    let value = |expression: &str, compat| {
        let mut properties = Properties::new();
        properties.compat_1_0_5 = compat;
        properties.set("x", expression);
        Config::new(properties).unwrap().get_int("x")
    };
    for (expression, expected) in [
        ("1 && 0", 0),
        ("1 && 2.5", 1),
        ("0 || 0", 0),
        ("0 || 3", 1),
        ("1 < 2", 1),
        ("2 <= 1.5", 0),
        ("2 > 2", 0),
        ("2 >= 2.0", 1),
        ("3 == 3.0", 1),
        ("3 != 3", 0),
        ("5 * (1 < 2 && !(2 < 1))", 5),
    ] {
        assert_eq!(value(expression, false).ok(), Some(expected), "{expression}");
        assert!(value(expression, true).is_err(), "{expression}");
    }
}

#[test]
fn continuation_removes_only_the_backslash() {
    let value = |text: &str, compat| {
        let mut properties = Properties::new();
        properties.compat_1_0_5 = compat;
        properties.load_parsed(text).ok()?;
        properties.get("x").map(String::from)
    };
    assert_eq!(value("x one\\\ntwo\n", false).as_deref(), Some("one two"));
    assert_eq!(value("x one\\\ntwo\n", true).as_deref(), Some("on two"));
    for compat in [false, true] {
        assert_eq!(value("x one \\\ntwo\n", compat).as_deref(), Some("one two"));
    }
    assert_eq!(value("\\\nx one\n", false).as_deref(), Some("one"));
    assert_eq!(value("\\\nx one\n", true), None);
}

#[test]
fn overloaded_nodes_find_underloaded_peers() {
    // only node 1 has a neighbor, and it is the overloaded one
    let config = "random.seed 1\nsimulation.cycles 1\nnetwork.size 2\n\
        protocol.l IdleProtocol\n\
        protocol.b example.loadbalance.AvgBalance\nprotocol.b.linkable l\n\
        init.w WireStar\ninit.w.protocol l\n\
        init.v LinearDistribution\ninit.v.protocol b\ninit.v.min 0\ninit.v.max 10\n\
        control.o SingleValueObserver\ncontrol.o.protocol b\ncontrol.o.at -1\ncontrol.o.FINAL\n";
    let last = |compat| {
        let (result, lines) = run(config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines.last().unwrap().clone()
    };
    assert!(last(false).starts_with("control.o: 1.0 9.0 "), "{}", last(false));
    assert!(last(true).starts_with("control.o: 0.0 10.0 "), "{}", last(true));
}

#[test]
fn every_balancer_computes_its_average_in_every_experiment() {
    let config = "random.seed 1\nsimulation.cycles 1\nsimulation.experiments 2\nnetwork.size 5\n\
        protocol.l IdleProtocol\n\
        protocol.a example.loadbalance.AvgBalance\nprotocol.a.linkable l\n\
        protocol.b example.loadbalance.AvgBalance\nprotocol.b.linkable l\n\
        init.w WireStar\ninit.w.protocol l\n\
        init.a UniformDistribution\ninit.a.protocol a\ninit.a.max 100\n\
        init.b UniformDistribution\ninit.b.protocol b\ninit.b.max 1000\n";
    let averages = |compat| {
        let (result, mut lines) = run(config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines.retain(|line| line.starts_with("AVG only once"));
        lines.sort();
        lines.dedup();
        lines.len()
    };
    assert_eq!((averages(false), averages(true)), (4, 1));
}

const STAR: &str = "random.seed 1\nsimulation.cycles 1\nnetwork.size 100\n\
    protocol.l IdleProtocol\ninit.w WireStar\ninit.w.protocol l\n";

#[test]
fn undirected_observers_see_changes_within_a_cycle() {
    let config = format!(
        "{STAR}control.a DegreeStats\ncontrol.a.protocol l\ncontrol.a.undir\n\
         control.b Shuffle\n\
         control.c DegreeStats\ncontrol.c.protocol l\ncontrol.c.undir\n"
    );
    let unchanged = |compat| {
        let (result, lines) = run(&config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines[0].strip_prefix("control.a") == lines[1].strip_prefix("control.c")
    };
    assert!(unchanged(false));
    assert!(!unchanged(true));
}

#[test]
fn random_removal_follows_its_own_shuffles() {
    let config = format!(
        "{STAR}control.r RandRemoval\ncontrol.r.protocol l\ncontrol.r.undir\ncontrol.r.n 5\n"
    );
    // node 0 is the hub at first, so a stale graph keeps every prefix connected
    let always_connected = |compat| {
        let (result, lines) = run(&config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        lines[1..].iter().all(|line| line.ends_with(" 1.0"))
    };
    assert!(!always_connected(false));
    assert!(always_connected(true));
}

/// Prints the latency of protocols 0 and 1.
struct Latencies;

impl<R: SimRng> Control<R> for Latencies {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let node = sim.network.get(0);
        for pid in 0..2 {
            let latency = sim.latency(pid, node, node)?;
            sim.println(latency);
        }
        Ok(false)
    }
}

#[test]
fn each_transport_keeps_its_local_delay() {
    let config = "random.seed 1\nsimulation.endtime 1\nnetwork.size 1\n\
        protocol.a E2ETransport\nprotocol.a.local 5\n\
        protocol.b E2ETransport\nprotocol.b.local 50\n\
        control.l user.Latencies\ncontrol.l.at 0\n";
    let latencies = |compat| {
        let mut registry = Registry::new();
        registry.control("user.Latencies", |_, _| Ok(Box::new(Latencies)));
        let (result, lines) = run(config, registry, compat);
        assert_eq!(result, Ok(()));
        lines
    };
    assert_eq!(latencies(false), ["10", "100"]);
    assert_eq!(latencies(true), ["100", "100"]);
}

#[test]
fn scale_free_nodes_link_to_both_ends_of_an_edge() {
    let stats = |k, compat| {
        let config = format!(
            "random.seed 1\nsimulation.cycles 1\nnetwork.size 1000\nprotocol.l IdleProtocol\n\
             init.w WireScaleFreeDM\ninit.w.protocol l\ninit.w.k {k}\n\
             control.d DegreeStats\ncontrol.d.protocol l\ncontrol.d.undir\n"
        );
        let (result, lines) = run(&config, Registry::new(), compat);
        assert_eq!(result, Ok(()));
        let field = |i| lines[0].split(' ').nth(i).unwrap().parse::<f64>().unwrap();
        (field(1), field(4))
    };
    // a triangle, then two edges per node
    assert_eq!(stats(1, false), (2.0, 2.0 * (3.0 + 2.0 * 997.0) / 1000.0));
    assert_eq!(stats(1, true), (1.0, 2.0));
    let (min, mean) = stats(2, false);
    assert!(min >= 2.0 && (7.5..=8.0).contains(&mean), "{min} {mean}");
    assert!(stats(2, true).1 < 4.0);
}

/// Prints the network size.
struct Size;

impl<R: SimRng> Control<R> for Size {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.println(sim.network.size());
        Ok(false)
    }
}

#[test]
fn churn_carries_fractions_of_a_node() {
    let sizes = |add: &str, compat| {
        let mut registry = Registry::new();
        registry.control("user.Size", |_, _| Ok(Box::new(Size)));
        let config = format!(
            "random.seed 1\nsimulation.cycles 1000\nnetwork.size 1000\nprotocol.l IdleProtocol\n\
             control.a DynamicNetwork\ncontrol.a.add {add}\ncontrol.b user.Size\n"
        );
        let (result, lines) = run(&config, registry, compat);
        assert_eq!(result, Ok(()));
        lines.iter().map(|l| l.parse().unwrap()).collect::<Vec<i64>>()
    };
    let last = |add, compat| *sizes(add, compat).last().unwrap();
    for (add, rate, compat) in [
        ("-0.0001", -0.0001f64, 1000),
        ("-0.0004", -0.0004, 1000),
        ("-0.0016", -0.0016, 312),
        ("0.0004", 0.0004, 1000),
    ] {
        let expected = 1000.0 * (1.0 + rate).powi(1000);
        assert!((last(add, false) as f64 - expected).abs() < 2.0, "{add}");
        assert_eq!(last(add, true), compat, "{add}");
    }
    assert_eq!(sizes("1.25", false)[..5], [1001, 1003, 1004, 1005, 1006]);
    assert_eq!(sizes("3", false), sizes("3", true));
}

#[test]
fn churn_replaces_at_most_every_node() {
    let config = "random.seed 1\nsimulation.cycles 10\nnetwork.size 1\nprotocol.l IdleProtocol\n\
        control.a DynamicNetwork\ncontrol.a.add 1.25\ncontrol.a.substitute\n";
    for compat in [false, true] {
        assert_eq!(run(config, Registry::new(), compat).0, Ok(()));
    }
}
