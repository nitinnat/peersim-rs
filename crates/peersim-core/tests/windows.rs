//! Event-driven runs in time windows (`simulation.threads`).

use peersim_core::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Averages like `AverageED`, and counts messages.
#[derive(Default)]
struct Counted {
    sent: AtomicU64,
    received: AtomicU64,
}

struct Value {
    value: f64,
    sender: Option<NodeId>,
}

impl Event for Value {
    fn java_class(&self) -> &'static str {
        "user.Value"
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        self.sender.into_iter().for_each(visit);
    }
}

impl LocalProtocol for Counted {
    type Node = f64;
    type Message = Value;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "user.Counted"
    }

    fn cycle(&self, value: &mut f64, ctx: &mut impl LocalCtx<Value>) -> SimResult<()> {
        if let Some(peer) = ctx.random_neighbor()? {
            self.sent.fetch_add(1, Relaxed);
            let sender = Some(ctx.node());
            ctx.send(peer, Value { value: *value, sender })?;
        }
        Ok(())
    }

    fn message(&self, value: &mut f64, message: Value, ctx: &mut impl LocalCtx<Value>) -> SimResult<()> {
        self.received.fetch_add(1, Relaxed);
        if let Some(sender) = message.sender {
            self.sent.fetch_add(1, Relaxed);
            ctx.send(sender, Value { value: *value, sender: None })?;
        }
        *value = (*value + message.value) / 2.0;
        Ok(())
    }

    fn value(value: &f64) -> Option<f64> {
        Some(*value)
    }

    fn set_value(node: &mut f64, value: f64) {
        *node = value;
    }
}

/// Fails at the first message from its time on, with a `throw` or an `Err`.
struct Failing {
    after: i64,
    throws: bool,
}

impl LocalProtocol for Failing {
    type Node = ();
    type Message = Value;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "user.Failing"
    }

    fn cycle(&self, _: &mut (), ctx: &mut impl LocalCtx<Value>) -> SimResult<()> {
        let delay = ctx.rng().next_long_bound(50);
        ctx.send_self(delay, Value { value: 0.0, sender: None })
    }

    fn message(&self, _: &mut (), _: Value, ctx: &mut impl LocalCtx<Value>) -> SimResult<()> {
        if ctx.time() < self.after {
            return Ok(());
        }
        let node = ctx.network().id(ctx.node());
        let error = SimError::illegal_argument(format!("node {node} at {}", ctx.time()));
        if self.throws {
            throw(error);
        }
        Err(error)
    }
}

struct Nothing;

impl<R: SimRng> Control<R> for Nothing {
    fn execute(&mut self, _: &mut Sim<R>) -> SimResult<bool> {
        Ok(false)
    }
}

/// Runs a cycle of the first node.
struct ExtraCycle;

impl<R: SimRng> Control<R> for ExtraCycle {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let pid = sim.config.lookup_pid("v")? as Pid;
        sim.next_cycle(pid, sim.network.get(0))?;
        Ok(false)
    }
}

const BASE: &str = "random.seed 1\nnetwork.size 300\nsimulation.endtime 10000\n\
    protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\n\
    protocol.t.mindelay 10\nprotocol.t.maxdelay 100\n\
    protocol.v user.Counted\nprotocol.v.linkable l\nprotocol.v.transport t\nprotocol.v.step 1000\n\
    init.w WireKOut\ninit.w.protocol l\ninit.w.k 5\n\
    init.x LinearDistribution\ninit.x.protocol v\ninit.x.min 1\ninit.x.max 100\n\
    init.y CDScheduler\ninit.y.protocol v\ninit.y.randstart\n\
    control.v SingleValueObserver\ncontrol.v.protocol v\ncontrol.v.step 1000\ncontrol.v.FINAL\n";

const LOSS: &str = "protocol.t2 UnreliableTransport\nprotocol.t2.transport t\nprotocol.t2.drop 0.2\n\
    protocol.v.transport t2\n";

const CHURN: &str = "control.d DynamicNetwork\ncontrol.d.add -15\ncontrol.d.from 100\ncontrol.d.step 500\n\
    control.e DynamicNetwork\ncontrol.e.add 15\ncontrol.e.from 350\ncontrol.e.step 500\n\
    control.e.init.0 RandNI\ncontrol.e.init.0.protocol l\ncontrol.e.init.0.k 5\n\
    control.e.init.1 UniformDistribution\ncontrol.e.init.1.protocol v\n\
    control.e.init.1.min 40\ncontrol.e.init.1.max 60\n\
    control.e.init.2 CDScheduler\ncontrol.e.init.2.protocol v\ncontrol.e.init.2.randstart\n";

#[derive(Clone, Default)]
struct Buffer(Rc<RefCell<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Ended {
    output: String,
    sim: Sim<UntracedRng>,
}

fn run_with(config: &str, compat: bool, reuse_slots: bool) -> SimResult<Ended> {
    let mut registry = Registry::new();
    registry.protocol("user.Counted", |_, _| Ok(Box::new(Local::new(Counted::default(), 0.0))));
    registry.protocol("user.Failing", |prefix, sim| {
        let after = sim.config.get_long(&format!("{prefix}.after"))?;
        let throws = sim.config.contains(&format!("{prefix}.throws"));
        Ok(Box::new(Local::new(Failing { after, throws }, ())))
    });
    registry.control("user.ExtraCycle", |_, _| Ok(Box::new(ExtraCycle)));
    registry.control("user.Nothing", |_, _| Ok(Box::new(Nothing)));
    registry.reuse_slots = reuse_slots;
    let mut properties = Properties::new();
    properties.compat_1_0_5 = compat;
    properties.load_parsed(config).unwrap();
    let buffer = Buffer::default();
    let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(buffer.clone()));
    engine::run(&mut sim)?;
    sim.finish().unwrap();
    let output = String::from_utf8(buffer.0.take()).unwrap();
    Ok(Ended { output, sim })
}

fn run(config: &str) -> SimResult<Ended> {
    run_with(config, false, false)
}

fn in_windows(config: &str) -> String {
    format!("{config}simulation.threads 1\n")
}

/// The exact values of all nodes, and the number of messages sent and received.
fn state(ended: &Ended) -> (Vec<(i64, u64)>, u64, u64) {
    let network = &ended.sim.network;
    let column = ended.sim.protocols.column::<Local<Counted>>(pid(ended)).unwrap();
    let values = network.nodes().iter().map(|&n| (network.id(n), column.node(n).to_bits()));
    let counter = |counter: &AtomicU64| counter.load(Relaxed);
    (values.collect(), counter(&column.protocol().sent), counter(&column.protocol().received))
}

fn pid(ended: &Ended) -> Pid {
    ended.sim.config.lookup_pid("v").unwrap() as Pid
}

#[test]
fn a_seed_fixes_the_run() {
    let config = in_windows(&format!("{BASE}{LOSS}{CHURN}"));
    let first = run(&config).unwrap();
    assert_eq!(state(&run(&config).unwrap()), state(&first));
    assert_eq!(run(&config).unwrap().output, first.output);
    let other = run(&config.replace("random.seed 1\n", "random.seed 2\n")).unwrap();
    assert_ne!(other.output, first.output);
    // the engine without windows has other random numbers
    let normal = run(&format!("{BASE}{LOSS}{CHURN}")).unwrap();
    assert_ne!(normal.output, first.output);
}

/// Large enough for the threads to start.
#[test]
fn threads_do_not_change_the_output() {
    let config = format!("{BASE}{LOSS}{CHURN}")
        .replace("network.size 300\n", "network.size 60000\n")
        .replace("simulation.endtime 10000\n", "simulation.endtime 3000\n")
        .replace("add 15", "add 3000")
        .replace("add -15", "add -3000");
    let run = |threads: &str| run_with(&format!("{config}simulation.threads {threads}\n"), false, true).unwrap();
    let expected = run("1");
    for threads in ["2", "3", "8", "15", "auto"] {
        let ended = run(threads);
        assert!(state(&ended) == state(&expected), "{threads} threads");
        assert_eq!(ended.output, expected.output);
    }
}

/// A control ends the window, so this splits the run into windows of any length.
#[test]
fn the_length_of_the_windows_does_not_matter() {
    let base = in_windows(&format!("{BASE}{CHURN}")).replace("mindelay 10\n", "mindelay 90\n");
    for cycles in ["", "init.y.nextcycle RandNextCycle\n", "init.y.nextcycle RegRandNextCycle\n"] {
        let config = format!("{base}{cycles}").replace("protocol.v.step 1000", "protocol.v.step 7");
        let expected = state(&run(&config).unwrap());
        for step in [1, 13, 64, 1000] {
            let split = format!("{config}control.n user.Nothing\ncontrol.n.step {step}\n");
            assert_eq!(state(&run(&split).unwrap()), expected, "{cycles} step {step}");
        }
    }
}

#[test]
fn controls_can_run_cycles() {
    let config = in_windows(BASE) + "control.c user.ExtraCycle\ncontrol.c.step 10\ncontrol.c.until 9000\n";
    let (_, sent, received) = state(&run(&config).unwrap());
    // 900 more messages and their answers than the 6,000 of the regular cycles
    assert!(sent > 7_600 && received > 7_600, "{sent} {received}");
}

#[test]
fn reused_slots_get_new_streams() {
    let config = in_windows(&format!("{BASE}{CHURN}"))
        .replace("add 15", "add 150")
        .replace("add -15", "add -150");
    let kept = run_with(&config, false, false).unwrap();
    let reused = run_with(&config, false, true).unwrap();
    assert!(reused.sim.network.slots() < kept.sim.network.slots());
    assert_eq!(state(&reused), state(&kept));
    assert_eq!(reused.output, kept.output);
}

#[test]
fn stock_and_two_protocols_run() {
    let config = in_windows(BASE).replace("user.Counted", "example.edaggregation.AverageED")
        + "protocol.w example.edaggregation.AverageED\nprotocol.w.linkable l\nprotocol.w.transport t\n\
           protocol.w.step 500\ninit.x2 LinearDistribution\ninit.x2.protocol w\ninit.x2.min 1\n\
           init.x2.max 100\ninit.y.protocol v w\ncontrol.w SingleValueObserver\ncontrol.w.protocol w\n\
           control.w.step 1000\nsimulation.experiments 2\n";
    let output = run(&config).unwrap().output;
    let variance = |name: &str, line: usize| -> f64 {
        let lines = output.lines().filter(|l| l.starts_with(name)).nth(line).unwrap();
        lines.split(' ').nth(5).unwrap().parse().unwrap()
    };
    // twice as many cycles, from the same start
    assert_eq!(variance("control.v", 0), variance("control.w", 0));
    assert!(variance("control.w", 9) < variance("control.v", 9) / 100.0);
    // the experiments differ
    assert_ne!(variance("control.v", 9), variance("control.v", 20));
}

#[test]
fn the_first_error_ends_the_run() {
    let config = "random.seed 3\nnetwork.size 500\nsimulation.endtime 5000\n\
        protocol.a user.Failing\nprotocol.a.step 100\nprotocol.a.after 2030\n\
        protocol.b user.Failing\nprotocol.b.step 100\nprotocol.b.after 2017\n\
        init.y CDScheduler\ninit.y.protocol a b\ninit.y.randstart\nsimulation.threads 1\n";
    let error = |options: &str| run(&format!("{config}{options}")).err().unwrap().message();
    let returned = error("");
    assert!(returned.ends_with(" at 2017"), "{returned}");
    for throws in ["protocol.b.throws\n", "protocol.a.throws\n", "protocol.a.throws\nprotocol.b.throws\n"] {
        assert_eq!(error(throws), returned, "{throws}");
    }
}

#[test]
fn runs_that_cannot_use_windows_are_refused() {
    let base = in_windows(BASE);
    let newscast = "protocol.v example.newscast.SimpleNewscast\nprotocol.v.cache 5\n";
    for (config, expected) in [
        (base.replace("mindelay 10", "mindelay 0"), "protocol.t (peersim.transport.UniformRandomTransport) can deliver after a delay of 0"),
        (base.clone() + LOSS + "protocol.t.mindelay 0\n", "protocol.t (peersim.transport.UniformRandomTransport) can deliver after a delay of 0"),
        (base.clone() + LOSS + "protocol.t2.transport t2\n", "protocol.t2 (peersim.transport.UnreliableTransport) is a transport over itself"),
        (base.clone() + "protocol.t peersim.transport.E2ETransport\n", "protocol.t (peersim.transport.E2ETransport) cannot be the transport"),
        (base.clone() + "protocol.v.linkable t\n", "protocol.t (peersim.transport.UniformRandomTransport) cannot be the linkable"),
        (base.clone() + newscast, "protocol.v (example.newscast.SimpleNewscast) cannot run in time windows"),
        (base.clone() + "simulation.threads 0\n", "must be at least 1"),
        (base.clone() + "simulation.threads -1\n", "must be at least 1"),
        (base.clone() + "simulation.threads auto\nprotocol.t.mindelay 0\n", "after a delay of 0"),
        (base.clone() + "simulation.cycles 5\n", "Only event-driven runs"),
    ] {
        let error = run(&config).err().unwrap_or_else(|| panic!("ran: {expected}")).to_string();
        assert!(error.contains("simulation.threads") && error.contains(expected), "{error}");
    }
    let error = run_with(&base, true, false).err().unwrap().to_string();
    assert!(error.contains("PEERSIM_COMPAT=1.0.5"), "{error}");
    assert!(run_with(BASE, true, false).is_ok());
}

struct Sample {
    mean: f64,
    variance: f64,
    n: f64,
}

fn sample(values: &[f64]) -> Sample {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
    Sample { mean, variance, n }
}

/// The largest distance between the empirical distributions, for Kolmogorov and Smirnov's test.
fn ks_distance(a: &mut [f64], b: &mut [f64]) -> f64 {
    a.sort_by(f64::total_cmp);
    b.sort_by(f64::total_cmp);
    let below = |values: &[f64], x: f64| values.partition_point(|&v| v <= x) as f64 / values.len() as f64;
    let distance = |&x: &f64| (below(a, x) - below(b, x)).abs();
    a.iter().chain(b.iter()).map(distance).fold(0.0, f64::max)
}

/// Compares both engines over many seeds. For each metric, with limits set before the first run:
/// - Welch's t is below 4;
/// - the difference of the means plus three standard errors is within 1% of the mean, or 3%
///   for lost messages, which are few;
/// - the distributions are no further apart than the Kolmogorov-Smirnov test allows at 0.0001.
#[test]
fn both_engines_agree_statistically() {
    let seeds: u32 = std::env::var("WINDOWS_SEEDS").map_or(3000, |n| n.parse().unwrap());
    const METRICS: [(&str, f64); 5] = [
        ("convergence", 0.01),
        ("mean value", 0.01),
        ("sent", 0.01),
        ("received", 0.01),
        ("not received", 0.03),
    ];
    for (scenario, options) in [("plain", ""), ("loss", LOSS), ("churn", CHURN)] {
        let metrics = |config: String| {
            let ended = run(&config).unwrap();
            let lines = ended.output.lines().filter(|line| line.starts_with("control.v:"));
            let fields: Vec<Vec<f64>> = lines
                .map(|line| line.split(' ').skip(1).map(|field| field.parse().unwrap()).collect())
                .collect();
            let (first, last) = (&fields[0], &fields[fields.len() - 1]);
            let (_, sent, received) = state(&ended);
            [
                (first[4] / last[4]).ln(),
                last[3],
                sent as f64,
                received as f64,
                (sent - received) as f64,
            ]
        };
        let mut results = [vec![], vec![]];
        for seed in 0..seeds {
            // other seeds in windows, because the initial network would be the same
            let config = |seed| format!("{BASE}{options}random.seed {seed}\n");
            results[0].push(metrics(config(seed)));
            results[1].push(metrics(in_windows(&config(seed + 1_000_000))));
        }
        for (i, (metric, margin)) in METRICS.into_iter().enumerate() {
            let [mut normal, mut windows] =
                [0, 1].map(|k| results[k].iter().map(|m| m[i]).collect::<Vec<_>>());
            let (a, b) = (sample(&normal), sample(&windows));
            let error = (a.variance / a.n + b.variance / b.n).sqrt();
            let difference = b.mean - a.mean;
            let t = if difference == 0.0 { 0.0 } else { difference / error };
            let distance = ks_distance(&mut normal, &mut windows);
            let bound = (difference.abs() + 3.0 * error) / a.mean;
            let line = format!(
                "{scenario:6} {metric:13} normal {:10.4} windows {:10.4} se {error:.4} t {t:5.2} bound {:.2}% ks {distance:.3}",
                a.mean,
                b.mean,
                100.0 * bound
            );
            println!("{line}");
            assert!(t.abs() < 4.0 && bound < margin, "{line}");
            assert!(distance < 2.225 * (2.0 / f64::from(seeds)).sqrt(), "{line}");
        }
    }
}
