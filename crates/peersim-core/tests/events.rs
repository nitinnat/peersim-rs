//! Timers that can be cancelled, the order of controls and events at the same time, and the
//! counters of events.

use peersim_core::results::{self, Outcome};
use peersim_core::*;

fn mix(state: &mut u64, value: u64) {
    *state = (*state ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23);
}

enum Message {
    Hello { value: u64, from: NodeId },
    /// With the number of the timer.
    Timeout(u64),
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        match self {
            Message::Hello { .. } => "user.Hello",
            Message::Timeout(_) => "user.Timeout",
        }
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        if let Message::Hello { from, .. } = self {
            visit(*from);
        }
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        match *self {
            Message::Hello { value, from } => Some(Box::new(Message::Hello { value, from })),
            Message::Timeout(_) => None,
        }
    }

    fn held_while_down(&self) -> bool {
        matches!(self, Message::Timeout(_))
    }
}

#[derive(Clone, Default)]
struct Node {
    /// Depends on all that the node did and in which order.
    state: u64,
    timer: Option<Timer>,
    timers: u64,
    /// The time of the last event, and how many there were at that time.
    last: (i64, u32),
    processed: u64,
}

/// Every message starts the timeout of a node again, and a node that times out says hello to
/// another one. Without `cancels` it ignores the old timers instead.
struct Watch {
    cancels: bool,
}

impl Watch {
    fn note(&self, node: &mut Node, value: u64, time: i64) {
        mix(&mut node.state, value ^ (time as u64) << 32);
        let before = if node.last.0 == time { node.last.1 } else { 0 };
        node.last = (time, before + 1);
        node.processed += 1;
    }

    fn restart(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.timers += 1;
        let delay = 20 + ctx.rng().next_long_bound(60);
        let timeout = Message::Timeout(node.timers);
        if !self.cancels {
            return ctx.send_self(delay, timeout);
        }
        if let Some(timer) = node.timer.replace(ctx.set_timer(delay, timeout)?) {
            ctx.cancel(timer);
        }
        Ok(())
    }
}

impl LocalProtocol for Watch {
    type Node = Node;
    type Message = Message;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "user.Watch"
    }

    fn cycle(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.note(node, 1, ctx.time());
        self.restart(node, ctx)
    }

    fn message(&self, node: &mut Node, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        match message {
            Message::Timeout(timer) if timer != node.timers => return Ok(()),
            Message::Timeout(_) => {
                self.note(node, 2, ctx.time());
                if let Some(peer) = ctx.random_neighbor()? {
                    ctx.send(peer, Message::Hello { value: node.state, from: ctx.node() })?;
                }
            }
            Message::Hello { value, from } => {
                self.note(node, value ^ ctx.network().id(from) as u64, ctx.time());
            }
        }
        self.restart(node, ctx)
    }

    fn on_up(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.restart(node, ctx)
    }
}

/// Prints how many events of its time it can see, and sends one more of these without delay.
struct Look {
    prefix: String,
    pid: Pid,
}

impl<R: SimRng> Control<R> for Look {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let now = sim.time();
        let watch = sim.protocols.column::<Local<Watch>>(self.pid)?;
        let seen = |&&node: &&NodeId| watch.node(node).last.0 == now;
        let seen = sim.network.nodes().iter().filter(seen).count();
        sim.println(format_args!("{}: {now} {seen}", self.prefix));
        let hello = Message::Hello { value: 5, from: sim.network.get(0) };
        // to a node that has nothing else to do at this time
        let quiet = sim.network.size() - 1 - sim.config.get_int(&format!("{}.node", self.prefix))? as usize;
        sim.add_event(0, Box::new(hello), sim.network.get(quiet), self.pid)?;
        Ok(false)
    }

    /// The times depend on the configuration and on the network.
    fn schedule(&mut self, sim: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
        let first = sim.network.size() as i64;
        let step = sim.config.get_long(&format!("{}.every", self.prefix)).ok()?;
        Some(Box::new((0..).map(move |i| first + i * step)))
    }
}

/// Prints the state of the network and of the generator at the end.
struct End(Pid);

impl<R: SimRng> Control<R> for End {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let watch = sim.protocols.column::<Local<Watch>>(self.0)?;
        let mut all = 0;
        let mut processed = 0;
        for &node in sim.network.nodes() {
            mix(&mut all, watch.node(node).state);
            mix(&mut all, sim.network.id(node) as u64);
            processed += watch.node(node).processed;
        }
        let draw = sim.rng.next_long();
        sim.println(format_args!("end: {all:x} {} {draw}", sim.time()));
        sim.println(format_args!("processed: {processed} {}", sim.events_processed_by(self.0)));
        assert_eq!(sim.events_processed(), sim.events_processed_by(self.0));
        Ok(false)
    }
}

/// Tries every way to cancel, on timers in the queue of the simulation.
struct Cancel(Pid);

impl<R: SimRng> Control<R> for Cancel {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let pid = self.0;
        let node = sim.network.get(0);
        let mut add = |delay| sim.add_timer(delay, Box::new(Message::Hello { value: 7, from: node }), node, pid);
        let (soon, second, late) = (add(1)?, add(1)?, add(1_000_000)?);
        assert!(add(-1).is_err());
        assert!(sim.cancel(soon));
        assert!(!sim.cancel(soon));
        assert!(!sim.cancel(late), "is not in the queue");
        // takes the place of the first one
        let third = sim.add_timer(1, Box::new(Message::Hello { value: 8, from: node }), node, pid)?;
        assert_ne!(soon, third);
        assert!(!sim.cancel(soon));
        assert!(sim.cancel(third));
        let watch = sim.protocols.column_mut::<Local<Watch>>(pid)?;
        watch.node_mut(node).timer = Some(second);
        Ok(false)
    }
}

/// A timer that `Cancel` has set before the first window can also be cancelled later.
struct CancelLater(Pid);

impl<R: SimRng> Control<R> for CancelLater {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let node = sim.network.get(1);
        let hello = Message::Hello { value: 9, from: node };
        let timers = sim.statics::<Vec<Timer>>();
        if let Some(timer) = timers.pop() {
            assert!(sim.cancel(timer));
            assert!(!sim.cancel(timer));
        }
        let timer = sim.add_timer(100, Box::new(hello), node, self.0)?;
        sim.statics::<Vec<Timer>>().push(timer);
        Ok(false)
    }
}

/// A cancelled timer is all that happens in the run.
struct OnlyCancel(Pid);

impl<R: SimRng> Control<R> for OnlyCancel {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let timer = sim.add_timer(50, Box::new(Message::Timeout(0)), sim.network.get(0), self.0)?;
        assert!(sim.cancel(timer));
        Ok(false)
    }
}

/// Takes every other node down.
struct Down;

impl<R: SimRng> Control<R> for Down {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for i in (0..sim.network.size()).step_by(2) {
            sim.network.set_up(sim.network.get(i), false)?;
        }
        Ok(false)
    }
}

struct Mine<const REUSE: bool>;

fn pid<R: SimRng>(sim: &Sim<R>) -> SimResult<Pid> {
    Ok(sim.config.lookup_pid("w")? as Pid)
}

impl<const REUSE: bool> cli::Components for Mine<REUSE> {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.protocol("user.Watch", |prefix, sim| {
            let cancels = !sim.config.contains(&format!("{prefix}.ignores"));
            Ok(Box::new(Local::new(Watch { cancels }, Node::default())))
        });
        registry.control("user.Look", |prefix, sim| {
            Ok(Box::new(Look { prefix: prefix.to_string(), pid: pid(sim)? }))
        });
        registry.control("user.End", |_, sim| Ok(Box::new(End(pid(sim)?))));
        registry.control("user.Cancel", |_, sim| Ok(Box::new(Cancel(pid(sim)?))));
        registry.control("user.OnlyCancel", |_, sim| Ok(Box::new(OnlyCancel(pid(sim)?))));
        registry.control("user.Down", |_, _| Ok(Box::new(Down)));
        registry.control("user.CancelLater", |_, sim| Ok(Box::new(CancelLater(pid(sim)?))));
        registry.reuse_slots = REUSE;
    }
}

const BASE: &str = "random.seed 4\nnetwork.size 200\nsimulation.endtime 3000\n\
    protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\n\
    protocol.t.mindelay 5\nprotocol.t.maxdelay 40\n\
    protocol.w user.Watch\nprotocol.w.linkable l\nprotocol.w.transport t\nprotocol.w.step 500\n\
    init.a WireKOut\ninit.a.protocol l\ninit.a.k 5\n\
    init.b CDScheduler\ninit.b.protocol w\ninit.b.randstart\n\
    control.z user.End\ncontrol.z.at -1\ncontrol.z.FINAL\n";

const CHURN: &str = "control.d DynamicNetwork\ncontrol.d.add -30\ncontrol.d.from 100\ncontrol.d.step 90\n\
    control.e DynamicNetwork\ncontrol.e.add 30\ncontrol.e.from 150\ncontrol.e.step 90\n\
    control.e.init.0 RandNI\ncontrol.e.init.0.protocol l\ncontrol.e.init.0.k 5\n\
    control.e.init.1 CDScheduler\ncontrol.e.init.1.protocol w\n";

/// Only messages go through it, because a timeout cannot be duplicated.
const FAULTS: &str = "protocol.f FaultyTransport\nprotocol.f.transport t\nprotocol.w.transport f\n\
    protocol.f.drop 0.1\nprotocol.f.duplicate 0.3\nprotocol.f.burst.start 0.05\nprotocol.f.burst.stop 0.2\n";

/// Timeouts wait for their nodes, which start them again when they are back.
const OUTAGES: &str = "control.o RandomOutages\ncontrol.o.step 7\ncontrol.o.uptime 300\ncontrol.o.downtime 60\n\
    init.b.nextcycle NextCycleEvent\ninit.b.nextcycle.persistschedule\n";

fn outcome<const REUSE: bool>(config: &str, compat: bool) -> Outcome {
    let mut properties = Properties::new();
    properties.compat_1_0_5 = compat;
    properties.load_parsed(config).unwrap();
    results::run::<Mine<REUSE>>(properties)
}

fn run(config: &str) -> Vec<String> {
    let outcome = outcome::<false>(config, false);
    assert_eq!(outcome.result, Ok(()), "{config}");
    outcome.stdout.lines().filter(|line| !line.is_empty()).map(str::to_string).collect()
}

/// Both engines, the second one with several numbers of threads.
const ENGINES: [&str; 4] = ["", "simulation.threads 1\n", "simulation.threads 3\n", "simulation.threads auto\n"];

#[test]
fn a_cancelled_timer_is_like_one_that_does_nothing() {
    for engine in ENGINES {
        for options in ["", CHURN, FAULTS, OUTAGES, &format!("{CHURN}{FAULTS}{OUTAGES}simulation.control-order last\n")] {
            let config = format!("{BASE}{options}{engine}");
            let cancelled = run(&config);
            let ignored = run(&format!("{config}protocol.w.ignores\n"));
            // all but the time of the last event, which can be an ignored timer
            let end = |lines: &[String]| {
                let (state, rest) = lines[0].rsplit_once(' ').unwrap();
                (state.rsplit_once(' ').unwrap().0.to_string(), rest.to_string())
            };
            assert_eq!(end(&cancelled), end(&ignored), "{config}");
            assert_ne!(cancelled[1], ignored[1], "no timer was cancelled");
        }
    }
}

#[test]
fn the_nodes_of_timers_keep_their_slots() {
    for engine in ENGINES {
        let config = format!("{BASE}{CHURN}{FAULTS}{OUTAGES}{engine}");
        let (kept, reused) = (outcome::<false>(&config, false), outcome::<true>(&config, false));
        assert_eq!(kept.result, Ok(()));
        assert_eq!(kept.stdout, reused.stdout);
    }
}

#[test]
fn a_cancelled_timer_does_not_stop_the_clock() {
    let config = "random.seed 1\nnetwork.size 2\nsimulation.endtime 1000\nprotocol.w user.Watch\n\
        init.c user.OnlyCancel\ncontrol.z user.End\ncontrol.z.at -1\ncontrol.z.FINAL\n";
    for engine in ENGINES {
        let lines = run(&format!("{config}{engine}"));
        assert_eq!(lines[0].split(' ').nth(2), Some("0"));
        assert_eq!(lines[1], "processed: 0 0");
    }
}

#[test]
fn controls_can_cancel_timers_in_both_engines() {
    for engine in ENGINES {
        for order in ["", "simulation.control-order last\n"] {
            // 100 is also the delay of the timers
            let config = format!("{BASE}init.c user.Cancel\ncontrol.c user.CancelLater\ncontrol.c.step 99\n{order}{engine}");
            run(&config);
        }
    }
}

/// All nodes have a cycle every 10 units of time, and nothing else but what the controls send.
const STEPS: &str = "random.seed 4\nnetwork.size 200\nsimulation.endtime 1000\n\
    protocol.t UniformRandomTransport\nprotocol.t.mindelay 5\nprotocol.t.maxdelay 5\n\
    protocol.l IdleProtocol\nprotocol.w user.Watch\nprotocol.w.linkable l\nprotocol.w.transport t\n\
    protocol.w.step 10\ninit.b CDScheduler\ninit.b.protocol w\n\
    control.a user.Look\ncontrol.a.every 10\ncontrol.a.node 0\n\
    control.b user.Look\ncontrol.b.every 10\ncontrol.b.node 1\n";

/// What the controls `a` and `b` saw at each time.
fn seen(config: &str) -> Vec<[usize; 2]> {
    let lines = run(config);
    let seen: Vec<usize> = lines.iter().map(|line| line.rsplit(' ').next().unwrap().parse().unwrap()).collect();
    assert_eq!(seen.len(), 160);
    assert!(lines[0].starts_with("control.a: 200 ") && lines[159].starts_with("control.b: 990 "));
    seen.chunks(2).map(|pair| [pair[0], pair[1]]).collect()
}

#[test]
fn controls_run_before_or_after_all_events_of_their_time() {
    for engine in ENGINES {
        for (order, expected) in [("first", 0), ("last", 200)] {
            let config = format!("{STEPS}{engine}simulation.control-order {order}\n");
            assert_eq!(seen(&config), [[expected; 2]; 80], "{engine}{order}");
        }
    }
    for engine in &ENGINES[1..] {
        assert_eq!(seen(&format!("{STEPS}{engine}")), [[0; 2]; 80]);
    }
}

/// What a control schedules without delay runs before the next control if controls run last, and
/// after all of them if they run first.
#[test]
fn events_that_controls_schedule_without_delay() {
    // only the controls send, so each sees only what the other one has sent
    let config = STEPS.replace("init.b CDScheduler\ninit.b.protocol w\n", "");
    for engine in ENGINES {
        for (order, expected) in [("first", [0, 0]), ("last", [0, 1])] {
            // windows of one unit of time have run to their end when the control schedules
            for delay in ["", "protocol.t.mindelay 1\nprotocol.t.maxdelay 1\n"] {
                let config = format!("{config}{delay}{engine}simulation.control-order {order}\n");
                assert_eq!(seen(&config), [expected; 80], "{engine}{order}");
            }
        }
    }
}

/// The order of PeerSim, as documented at `ControlOrder`.
#[test]
fn by_default_the_first_controls_run_before_most_events() {
    let mut controls = String::new();
    for i in 0..129 {
        controls += &format!("control.c{i:03} user.Look\ncontrol.c{i:03}.every 10\ncontrol.c{i:03}.node 0\n");
    }
    let config = STEPS.split("control.a").next().unwrap().to_string() + &controls;
    for compat in [false, true] {
        let outcome = outcome::<false>(&config, compat);
        let mean = |control: &str| {
            let lines = outcome.stdout.lines().filter(|line| line.starts_with(control));
            let seen: Vec<f64> = lines.map(|line| line.rsplit(' ').next().unwrap().parse().unwrap()).collect();
            assert_eq!(seen.len(), 80);
            seen.iter().sum::<f64>() / seen.len() as f64
        };
        let (first, middle) = (mean("control.c000"), mean("control.c128"));
        assert!((0.0..1.6).contains(&first), "{first} of 200");
        assert!((95.0..105.0).contains(&middle), "{middle} of 200");
    }
}

#[test]
fn control_orders_that_cannot_work_are_refused() {
    let error = |options: &str, compat| {
        let error = outcome::<false>(&format!("{STEPS}{options}"), compat).result.unwrap_err().to_string();
        assert!(error.contains("simulation.control-order"), "{error}");
        error
    };
    let first = "simulation.control-order first\n";
    assert!(error(first, true).contains("PEERSIM_COMPAT=1.0.5"));
    assert!(error("simulation.control-order middle\n", false).contains("first, last"));
    assert!(error(&format!("{first}simulation.cycles 3\n"), false).contains("event-driven"));
    assert!(error(&format!("{first}simulation.timebits 30\n"), false).contains("fewer than 30"));
}

#[test]
fn counters_count_what_the_protocol_does() {
    for engine in ENGINES.iter().flat_map(|engine| [engine.to_string(), format!("{FAULTS}{OUTAGES}{engine}")]) {
        let config = format!("{BASE}{engine}control.y user.Down\ncontrol.y.at 1000\nsimulation.experiments 2\n");
        let lines = run(&config);
        let counts: Vec<_> = lines.iter().filter_map(|line| line.strip_prefix("processed: ")).collect();
        assert_eq!(counts.len(), 2);
        for counts in counts {
            let (own, counted) = counts.split_once(' ').unwrap();
            assert_eq!(own, counted, "{engine}");
            assert_ne!(own, "0");
        }
    }
}

#[test]
fn the_event_counter_reports_columns() {
    let config = format!("{BASE}protocol.v user.Watch\nprotocol.v.step 500\ncontrol.n EventCounter\ncontrol.n.step 1000\n");
    for engine in ENGINES {
        let outcome = outcome::<false>(&format!("{config}{engine}"), false);
        assert_eq!(outcome.result, Ok(()));
        let rows: Vec<_> = outcome.rows.iter().filter(|row| row.control == "control.n").collect();
        assert_eq!(rows.len(), 3);
        let get = |column| rows[2].get(column).and_then(Value::as_f64).unwrap();
        assert!(get("events") > 0.0);
        assert_eq!(get("events"), get("events_w"));
        assert_eq!(get("events_v"), 0.0);
        assert!(rows[2].get("events_l").is_none());
        let line = format!("control.n: {0} 0 {0}", get("events"));
        assert!(outcome.stdout.lines().any(|printed| printed == line), "{line}\n{}", outcome.stdout);
    }
    let cycles = outcome::<false>("random.seed 1\nnetwork.size 1\nsimulation.cycles 1\ncontrol.n EventCounter\n", false);
    assert!(cycles.result.unwrap_err().to_string().contains("event-driven"));
}

/// Every message of `AverageED` that arrives is processed, and every cycle.
#[test]
fn counters_count_each_copy_and_no_lost_message() {
    let config = "random.seed 4\nnetwork.size 200\nsimulation.endtime 5000\n\
        protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\nprotocol.t.mindelay 5\nprotocol.t.maxdelay 40\n\
        protocol.f FaultyTransport\nprotocol.f.transport t\n\
        protocol.a AverageED\nprotocol.a.linkable l\nprotocol.a.transport f\nprotocol.a.step 100\nprotocol.a.until 4000\n\
        init.w WireKOut\ninit.w.protocol l\ninit.w.k 5\ninit.c CDScheduler\ninit.c.protocol a\n\
        control.n EventCounter\ncontrol.n.at -1\ncontrol.n.FINAL\n\
        control.o TrafficObserver\ncontrol.o.protocol f\ncontrol.o.at -1\ncontrol.o.FINAL\n";
    for engine in ENGINES {
        let counts = |faults: &str| {
            let mut properties = Properties::new();
            properties.load_parsed(&format!("{config}{engine}{faults}")).unwrap();
            let outcome = results::run::<cli::Stock>(properties);
            assert_eq!(outcome.result, Ok(()));
            assert!(outcome.rows.iter().all(|row| row.is_final));
            let get = |control: &str, column: &str| {
                let row = outcome.rows.iter().find(|row| row.control == control).unwrap();
                row.get(column).and_then(Value::as_f64).unwrap()
            };
            (get("control.n", "events_a"), ["sent", "lost", "duplicated"].map(|column| get("control.o", column)))
        };
        // only the cycles are left
        let (cycles, [sent, lost, _]) = counts("protocol.f.drop 1\n");
        assert_eq!((sent, lost), (cycles, cycles));
        let (events, [sent, lost, duplicated]) = counts("protocol.f.drop 0.2\nprotocol.f.duplicate 0.3\n");
        assert!(lost > 0.0 && duplicated > 0.0);
        assert_eq!(events, cycles + sent - lost + duplicated, "{engine}");
    }
}

/// Held timers have no class of their own, which a trace needs. The cancelled ones have none.
#[test]
fn a_run_with_held_timers_can_be_traced() {
    let trace = std::env::temp_dir().join(format!("held-{}.trace", std::process::id()));
    let path = trace.to_str().unwrap();
    let options = ["--trace-out", path, "--trace-mode", "full", "--trace-step", "1000"];
    let mut args = options.map(String::from).to_vec();
    args.extend(format!("{BASE}{OUTAGES}").lines().map(|line| line.replacen(' ', "=", 1)));
    assert_eq!(cli::run::<Mine<false>>(args), 0);
    let text = std::fs::read(&trace).unwrap();
    std::fs::remove_file(&trace).unwrap();
    assert!(String::from_utf8_lossy(&text).contains("user.Timeout"));
}
