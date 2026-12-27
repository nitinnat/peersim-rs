//! Crashes and downtime: the stock controls, the hooks of protocols, held events and the detector.

use peersim_core::*;
use std::sync::Mutex;

const NORMAL: &str = "simulation.endtime 1000\n";
const WINDOWS: &str = "simulation.endtime 1000\nsimulation.threads 1\n";
const CYCLES: &str = "simulation.cycles 1000\n";

fn try_run(config: &str, registry: Registry<UntracedRng>) -> (SimResult<()>, Sim<UntracedRng>) {
    let mut properties = Properties::new();
    properties.load_parsed(&format!("random.seed 1\n{config}")).unwrap();
    let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
    let result = engine::run(&mut sim).map(drop);
    (result, sim)
}

fn run(config: &str, registry: Registry<UntracedRng>) -> Sim<UntracedRng> {
    let (result, sim) = try_run(config, registry);
    if let Err(error) = result {
        panic!("{}\n{config}", error.message());
    }
    sim
}

/// What happened to the nodes, by the order in which they were told: time, ID, what, and for a
/// death the number of neighbors.
#[derive(Default)]
struct Watcher {
    log: Mutex<Vec<(i64, i64, &'static str, usize)>>,
}

#[derive(Clone)]
enum Message {
    /// Is held.
    Alarm,
    /// Is not.
    Timer,
}

impl Event for Message {
    fn java_class(&self) -> &'static str {
        "user.Message"
    }

    fn held_while_down(&self) -> bool {
        matches!(self, Message::Alarm)
    }
}

impl Watcher {
    fn log(&self, what: &'static str, neighbors: usize, ctx: &impl LocalCtx<Message>) -> SimResult<()> {
        self.log.lock().unwrap().push((ctx.time(), ctx.network().id(ctx.node()), what, neighbors));
        Ok(())
    }
}

impl LocalProtocol for Watcher {
    type Node = bool;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        "user.Watcher"
    }

    fn message(&self, _: &mut bool, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.log(if message.held_while_down() { "alarm" } else { "timer" }, 0, ctx)
    }

    fn on_kill(&self, killed: &mut bool) {
        *killed = true;
    }

    fn on_down(&self, _: &mut bool, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.log("down", 0, ctx)
    }

    fn on_up(&self, _: &mut bool, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        ctx.send_self(7, Message::Timer)?;
        self.log("up", 0, ctx)
    }

    fn on_death(&self, killed: &mut bool, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        assert!(!*killed);
        self.log("death", ctx.degree()?, ctx)
    }
}

/// Sets an alarm and a timer for every node.
struct Start;

impl<R: SimRng> Control<R> for Start {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for i in 0..sim.network.size() {
            for message in [Message::Alarm, Message::Timer] {
                sim.add_event(150, Box::new(message), sim.network.get(i), 1)?;
            }
        }
        Ok(false)
    }
}

const WATCHED: &str = "network.size 40\nprotocol.0l IdleProtocol\nprotocol.1w user.Watcher\nprotocol.1w.linkable 0l\n\
    init.w WireKOut\ninit.w.protocol 0l\ninit.w.k 3\n";

fn watcher() -> Registry<UntracedRng> {
    let mut registry = Registry::new();
    registry.protocol("user.Watcher", |_, _| Ok(Box::new(Local::new(Watcher::default(), false))));
    registry.control("user.Start", |_, _| Ok(Box::new(Start)));
    registry
}

fn log(config: &str) -> Vec<(i64, i64, &'static str, usize)> {
    let sim = run(&format!("{WATCHED}{config}"), watcher());
    let log = sim.protocols.column::<Local<Watcher>>(1).unwrap().protocol().log.lock().unwrap().clone();
    log
}

fn nodes(log: &[(i64, i64, &'static str, usize)], time: i64, what: &str) -> Vec<i64> {
    let mut ids: Vec<_> = log.iter().filter(|entry| (entry.0, entry.2) == (time, what)).map(|entry| entry.1).collect();
    ids.sort();
    ids
}

#[test]
fn a_mass_crash_takes_its_share_once() {
    for engine in [NORMAL, WINDOWS, CYCLES] {
        let config = format!("{engine}control.c MassCrash\ncontrol.c.at 100\ncontrol.c.fraction 0.3\n");
        let sim = run(&format!("{WATCHED}{config}"), watcher());
        assert_eq!(sim.network.size(), 28);
        let log = log(&config);
        assert_eq!(nodes(&log, 100, "death").len(), 12);
        assert_eq!(log.len(), 12);
        // their links are still there
        assert!(log.iter().all(|entry| entry.3 == 3));
    }
}

#[test]
fn a_mass_crash_can_end() {
    for engine in [NORMAL, WINDOWS, CYCLES] {
        let config = format!(
            "{engine}control.c MassCrash\ncontrol.c.from 100\ncontrol.c.step 200\ncontrol.c.until 400\n\
             control.c.fraction 0.25\ncontrol.c.downtime 250\n"
        );
        let log = log(&config);
        // the second crash takes a quarter of the 30 that are up
        for (down, up, count) in [(100, 350, 10), (300, 550, 8)] {
            assert_eq!(nodes(&log, down, "down").len(), count);
            assert_eq!(nodes(&log, down, "down"), nodes(&log, up, "up"));
        }
        assert_eq!(log.iter().filter(|entry| entry.2 != "timer").count(), 36);
    }
}

#[test]
fn held_events_wait_and_others_are_lost() {
    for engine in [NORMAL, WINDOWS] {
        let crash = "init.s user.Start\ncontrol.c MassCrash\ncontrol.c.at 100\ncontrol.c.fraction 0.5\n";
        let log = log(&format!("{engine}{crash}control.c.downtime 250\n"));
        let down = nodes(&log, 100, "down");
        assert_eq!(down.len(), 20);
        assert_eq!(nodes(&log, 150, "alarm").len(), 20);
        assert_eq!(nodes(&log, 150, "alarm"), nodes(&log, 150, "timer"));
        assert_eq!(nodes(&log, 350, "alarm"), down);
        // the one that `on_up` sets
        assert_eq!(nodes(&log, 357, "timer"), down);
        assert_eq!(log.len(), 20 * 6);
    }
}

#[test]
fn the_controls_leave_the_random_numbers_of_the_run_alone() {
    let controls = "control.a MassCrash\ncontrol.a.at 10\ncontrol.a.fraction 0.1\n\
        control.b RandomDepartures\ncontrol.b.step 1\ncontrol.b.lifetime 500\n\
        control.c RandomOutages\ncontrol.c.step 1\ncontrol.c.uptime 100\ncontrol.c.downtime 20\n";
    let config = "network.size 100\nprotocol.l IdleProtocol\ninit.w WireKOut\ninit.w.protocol l\ninit.w.k 3\n";
    for engine in [NORMAL, CYCLES] {
        let mut with = run(&format!("{config}{engine}{controls}"), Registry::new());
        let mut without = run(&format!("{config}{engine}"), Registry::new());
        assert!(with.network.size() < 60);
        assert_eq!(with.rng.next_long(), without.rng.next_long());
    }
}

/// The times between the entries `from` and `to` of each node.
fn durations(log: &[(i64, i64, &'static str, usize)], from: &str, to: &str) -> Vec<f64> {
    let mut started = std::collections::HashMap::new();
    let mut durations = Vec::new();
    for &(time, id, what, _) in log {
        if what == from {
            started.insert(id, time);
        } else if what == to {
            durations.extend(started.remove(&id).map(|start| (time - start) as f64));
        }
    }
    durations
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

#[test]
fn outages_have_the_given_means() {
    for engine in ["", "simulation.threads 1\n"] {
        let log = log(&format!(
            "{engine}simulation.endtime 400000\nnetwork.size 200\ncontrol.o RandomOutages\ncontrol.o.step 10\n\
             control.o.uptime 900\ncontrol.o.downtime 100\n"
        ));
        for (from, to, expected) in [("down", "up", 100.0), ("up", "down", 900.0)] {
            let times = durations(&log, from, to);
            assert!(times.len() > 70_000);
            assert!((mean(&times) / expected - 1.0).abs() < 0.02, "{from}: {}", mean(&times));
            // exponential: the deviation is about the mean
            let squares: Vec<_> = times.iter().map(|time| time * time).collect();
            let deviation = (mean(&squares) - expected * expected).sqrt();
            assert!((deviation / expected - 1.0).abs() < 0.08, "{from}: {deviation}");
        }
    }
}

#[test]
fn departures_have_the_given_mean() {
    for engine in ["", "simulation.threads 1\n"] {
        let log = log(&format!(
            "{engine}simulation.endtime 20000\nnetwork.size 20000\ncontrol.d RandomDepartures\ncontrol.d.step 10\n\
             control.d.lifetime 1000\n"
        ));
        assert_eq!(log.len(), 20_000);
        let times: Vec<_> = log.iter().map(|entry| entry.0 as f64).collect();
        assert!((mean(&times) / 1000.0 - 1.0).abs() < 0.03, "{}", mean(&times));
    }
}

#[test]
fn a_step_can_be_as_long_as_the_mean() {
    let log = log(&format!("{NORMAL}control.o RandomOutages\ncontrol.o.step 100\ncontrol.o.uptime 100\ncontrol.o.downtime 100\n"));
    assert_eq!([nodes(&log, 100, "down").len(), nodes(&log, 200, "up").len(), nodes(&log, 300, "down").len()], [40; 3]);
}

#[test]
fn outages_end_after_the_last_time_of_the_schedule() {
    for engine in [NORMAL, WINDOWS, CYCLES] {
        let log = log(&format!(
            "{engine}control.o RandomOutages\ncontrol.o.from 10\ncontrol.o.step 10\ncontrol.o.until 500\n\
             control.o.uptime 100\ncontrol.o.downtime 30\n"
        ));
        let times = |what: &str| log.iter().filter(|entry| entry.2 == what).map(|entry| entry.0).collect::<Vec<_>>();
        let (down, up) = (times("down"), times("up"));
        assert!(down.len() > 100 && down.len() == up.len());
        assert!(down[down.len() - 1] < 500 && up[up.len() - 1] >= 500);
        assert!(up.iter().all(|time| time % 10 == 0));
    }
}

#[test]
fn wrong_parameters_are_named() {
    for (config, expected) in [
        ("MassCrash\ncontrol.c.at 1\ncontrol.c.fraction 1.1\n", "control.c.fraction"),
        ("MassCrash\ncontrol.c.fraction 1\n", "control.c.step"),
        ("MassCrash\ncontrol.c.at 1\ncontrol.c.fraction 1\ncontrol.c.downtime 0\n", "control.c.downtime"),
        ("RandomDepartures\ncontrol.c.step 1\ncontrol.c.lifetime 0\n", "control.c.lifetime"),
        ("RandomDepartures\ncontrol.c.at 1\ncontrol.c.lifetime 9\n", "control.c.at"),
        ("RandomOutages\ncontrol.c.step 5\ncontrol.c.uptime 5\ncontrol.c.downtime 4\n", "control.c.downtime"),
        ("MassCrash\ncontrol.c.at 1\ncontrol.c.fraction 0\nprotocol.2 DelayedFailureDetector\nprotocol.2.delay -1\n", "protocol.2.delay"),
        ("MassCrash\ncontrol.c.at 1\ncontrol.c.fraction 0\nprotocol.2 DelayedFailureDetector\nprotocol.2.delay 5\nprotocol.2.maxdelay 4\n", "protocol.2.maxdelay"),
    ] {
        let (result, _) = try_run(&format!("{WATCHED}{NORMAL}control.c {config}"), watcher());
        let error = result.unwrap_err().message();
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

/// Changes the network from inside a handler of its own, and from a hook.
struct Suicidal {
    log: Vec<String>,
}

impl<R: SimRng> Protocol<R> for Suicidal {
    fn java_class(&self) -> &'static str {
        "user.Suicidal"
    }

    fn clone_node(&mut self, _: NodeId) {}

    fn on_kill(&mut self, node: NodeId) {
        self.log.push(format!("kill {}", node.slot()));
    }

    fn on_down(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        assert!(sim.protocols.get(pid).is_err());
        self.log.push(format!("down {}", node.slot()));
        sim.kill(sim.network.get(1))?;
        sim.set_up(node, true)
    }

    fn on_up(&mut self, node: NodeId, _: Pid, _: &mut Sim<R>) -> SimResult<()> {
        self.log.push(format!("up {}", node.slot()));
        Err(SimError::runtime("up"))
    }

    fn on_death(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        self.log.push(format!("death {} {:?}", node.slot(), sim.network.fail_state(node)));
        Ok(())
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Suicidal {
    fn next_cycle(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        sim.set_up(node, false)?;
        sim.set_up(node, false)?;
        self.log.push("end of the cycle".to_string());
        Ok(())
    }
}

#[test]
fn a_running_protocol_is_told_when_its_handler_returns() {
    let mut registry = Registry::new();
    registry.protocol("user.Suicidal", |_, _| Ok(Box::new(Suicidal { log: Vec::new() })));
    let (result, sim) = try_run("simulation.cycles 1\nnetwork.size 2\nprotocol.s user.Suicidal\n", registry);
    assert_eq!(result, Err(SimError::runtime("up")));
    let log = &sim.protocols.column::<Suicidal>(0).unwrap().log;
    assert_eq!(*log, ["end of the cycle", "down 1", "death 2 Dead", "kill 2", "up 1"]);
}

#[test]
fn the_end_of_an_experiment_is_no_death() {
    static DEATHS: Mutex<[usize; 2]> = Mutex::new([0; 2]);

    struct Counter;

    impl<R: SimRng> Protocol<R> for Counter {
        fn java_class(&self) -> &'static str {
            "user.Counter"
        }

        fn clone_node(&mut self, _: NodeId) {}

        fn on_kill(&mut self, _: NodeId) {
            DEATHS.lock().unwrap()[0] += 1;
        }

        fn on_death(&mut self, _: NodeId, _: Pid, _: &mut Sim<R>) -> SimResult<()> {
            DEATHS.lock().unwrap()[1] += 1;
            Ok(())
        }

        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            None
        }
    }

    let mut registry = Registry::new();
    registry.protocol("user.Counter", |_, _| Ok(Box::new(Counter)));
    let config = "simulation.experiments 2\nnetwork.size 10\nprotocol.c user.Counter\n\
        control.c MassCrash\ncontrol.c.at 1\ncontrol.c.fraction 0.2\n";
    run(&format!("{CYCLES}{config}"), registry);
    assert_eq!(*DEATHS.lock().unwrap(), [12, 4]);
}

/// Asks at every time whether each neighbor is suspected, and keeps the first time for each.
struct Suspicious;

impl LocalProtocol for Suspicious {
    type Node = Vec<Option<i64>>;
    type Message = Message;
    const CYCLES: bool = false;

    fn java_class(&self) -> &'static str {
        "user.Suspicious"
    }

    fn message(&self, first: &mut Self::Node, _: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        first.resize(ctx.degree()?, None);
        for (i, first) in first.iter_mut().enumerate() {
            match ctx.suspects(ctx.neighbor(i)?)? {
                true => first.get_or_insert(ctx.time()),
                false => continue,
            };
        }
        ctx.send_self(1, Message::Timer)
    }
}

#[test]
fn a_detector_notices_after_its_delay() {
    let config = "network.size 200\nprotocol.0l IdleProtocol\nprotocol.1s user.Suspicious\nprotocol.1s.linkable 0l\n\
        init.w WireKOut\ninit.w.protocol 0l\ninit.w.k 5\ninit.x user.Start\n\
        control.c MassCrash\ncontrol.c.at 200\ncontrol.c.fraction 0.3\n";
    let detector = "protocol.1s.detector 2f\nprotocol.2f DelayedFailureDetector\nprotocol.2f.delay 100\n";
    let range = "protocol.2f.maxdelay 300\n";
    // a short outage goes unnoticed
    let short = "control.c.downtime 99\n";
    for (detector, first, last) in [
        (String::new(), 200, 200),
        (detector.to_string(), 300, 300),
        (format!("{detector}{range}"), 300, 500),
        (format!("{detector}{short}"), 0, 0),
    ] {
        for engine in [NORMAL, WINDOWS] {
            let mut registry = Registry::new();
            registry.protocol("user.Suspicious", |_, _| Ok(Box::new(Local::new(Suspicious, Vec::new()))));
            registry.control("user.Start", |_, _| Ok(Box::new(Start)));
            let sim = run(&format!("{engine}{config}{detector}"), registry);
            let column = sim.protocols.column::<Local<Suspicious>>(1).unwrap();
            let links = sim.protocols.linkable(0).unwrap();
            let mut times = Vec::new();
            for &node in sim.network.nodes().iter().filter(|_| last > 0) {
                for (i, &first) in column.node(node).iter().enumerate() {
                    let up = sim.network.is_up(links.neighbor(node, i, &sim.network));
                    assert_eq!(first.is_none(), up);
                    times.extend(first);
                }
            }
            if last == 0 {
                assert!(sim.network.nodes().iter().all(|&node| column.node(node).iter().all(Option::is_none)));
                continue;
            }
            times.sort();
            assert!(times.len() > 100);
            // the check at the time of the crash can come before it
            assert!(times[0] - first <= 5 && last - times[times.len() - 1] <= 5 && times[times.len() - 1] <= last + 1, "{times:?}");
            assert!(times[0] >= first);
            if last - first == 200 {
                let mean = times.iter().sum::<i64>() / times.len() as i64;
                assert!((380..420).contains(&mean), "{mean}");
            }
        }
    }
}

/// Remembers the last node it heard from, answers late, and holds its timers.
struct Friends;

struct Greeting {
    from: NodeId,
    id: i64,
}

impl Event for Greeting {
    fn java_class(&self) -> &'static str {
        "user.Greeting"
    }

    fn node_refs(&self, visit: &mut dyn FnMut(NodeId)) {
        visit(self.from);
    }

    fn held_while_down(&self) -> bool {
        true
    }
}

impl LocalProtocol for Friends {
    type Node = (f64, Option<(NodeId, i64)>);
    type Message = Greeting;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "user.Friends"
    }

    fn cycle(&self, _: &mut Self::Node, ctx: &mut impl LocalCtx<Greeting>) -> SimResult<()> {
        let greeting = Greeting { from: ctx.node(), id: ctx.network().id(ctx.node()) };
        match ctx.random_neighbor()? {
            Some(peer) => ctx.send(peer, greeting),
            None => Ok(()),
        }
    }

    fn message(&self, node: &mut Self::Node, message: Greeting, ctx: &mut impl LocalCtx<Greeting>) -> SimResult<()> {
        if let Some((friend, id)) = node.1.replace((message.from, message.id)) {
            assert_eq!(ctx.network().id(friend), id);
        }
        assert_eq!(ctx.network().id(message.from), message.id);
        node.0 = (node.0 * 0.5 + message.id as f64 + ctx.time() as f64).rem_euclid(1e6);
        Ok(())
    }

    fn on_up(&self, node: &mut Self::Node, ctx: &mut impl LocalCtx<Greeting>) -> SimResult<()> {
        if let Some((from, id)) = node.1 {
            ctx.send_self(500, Greeting { from, id })?;
        }
        Ok(())
    }

    fn value(node: &Self::Node) -> Option<f64> {
        Some(node.0)
    }

    fn node_refs(node: &Self::Node, visit: &mut dyn FnMut(NodeId)) {
        node.1.iter().for_each(|&(friend, _)| visit(friend));
    }

    fn on_kill(&self, node: &mut Self::Node) {
        node.1 = None;
    }
}

#[test]
fn slots_are_reused_while_nodes_go_down_and_come_back() {
    let config = "network.size 200\nsimulation.endtime 40000\n\
        protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\nprotocol.t.mindelay 50\nprotocol.t.maxdelay 900\n\
        protocol.v user.Friends\nprotocol.v.linkable l\nprotocol.v.transport t\nprotocol.v.step 100\n\
        init.w WireKOut\ninit.w.protocol l\ninit.w.k 5\ninit.x CDScheduler\ninit.x.protocol v\n\
        init.x.nextcycle NextCycleEvent\ninit.x.nextcycle.persistschedule\n\
        control.a RandomOutages\ncontrol.a.step 20\ncontrol.a.uptime 1000\ncontrol.a.downtime 1000\n\
        control.b RandomDepartures\ncontrol.b.step 100\ncontrol.b.lifetime 2000\n\
        control.c DynamicNetwork\ncontrol.c.add 10\ncontrol.c.step 100\ncontrol.c.init.0 RandNI\n\
        control.c.init.0.protocol l\ncontrol.c.init.0.k 5\ncontrol.c.init.1 CDScheduler\ncontrol.c.init.1.protocol v\n";
    let outcome = |engine: &str, reuse| {
        let mut registry = Registry::new();
        registry.protocol("user.Friends", |_, _| Ok(Box::new(Local::new(Friends, (0.0, None)))));
        registry.reuse_slots = reuse;
        let sim = run(&format!("{config}{engine}"), registry);
        let values = sim.protocols.single_value(2).unwrap();
        let nodes: Vec<_> = sim.network.nodes().iter().map(|&node| (sim.network.id(node), values.value(node))).collect();
        (nodes, sim.network.slots())
    };
    for engine in ["", "simulation.threads 1\n", "simulation.threads 4\n"] {
        let (nodes, slots) = outcome(engine, true);
        let (expected, all) = outcome(engine, false);
        assert_eq!(nodes, expected);
        assert!(all > 4_000 && slots < 3_000, "{slots} of {all}");
    }
    assert_eq!(outcome("simulation.threads 1\n", true), outcome("simulation.threads 4\n", true));
}

/// Brings a node back up, or kills it, when it goes down. The other kind only listens.
struct Medic {
    does: &'static str,
    log: Vec<&'static str>,
}

impl<R: SimRng> Protocol<R> for Medic {
    fn java_class(&self) -> &'static str {
        "user.Medic"
    }

    fn clone_node(&mut self, _: NodeId) {}

    fn on_kill(&mut self, _: NodeId) {
        self.log.push("kill");
    }

    fn on_down(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        self.log.push("down");
        match self.does {
            "revive" => sim.set_up(node, true),
            "kill" => sim.kill(node),
            _ => Ok(()),
        }
    }

    fn on_up(&mut self, _: NodeId, _: Pid, _: &mut Sim<R>) -> SimResult<()> {
        self.log.push("up");
        Ok(())
    }

    fn on_death(&mut self, _: NodeId, _: Pid, _: &mut Sim<R>) -> SimResult<()> {
        self.log.push("death");
        throw(SimError::runtime("death"))
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }
}

#[test]
fn all_protocols_see_the_changes_in_order() {
    for (does, expected) in [("revive", vec!["down", "up"]), ("kill", vec!["down", "death", "kill"])] {
        let mut registry = Registry::new();
        registry.protocol("user.Reviver", |_, _| Ok(Box::new(Medic { does: "revive", log: Vec::new() })));
        registry.protocol("user.Killer", |_, _| Ok(Box::new(Medic { does: "kill", log: Vec::new() })));
        registry.protocol("user.Listener", |_, _| Ok(Box::new(Medic { does: "", log: Vec::new() })));
        let class = if does == "kill" { "user.Killer" } else { "user.Reviver" };
        let config = format!("simulation.cycles 0\nnetwork.size 1\nprotocol.a {class}\nprotocol.b user.Listener\n");
        let mut sim = run(&config, registry);
        // a throw is an error like any other, and later changes still get through
        for _ in 0..2 {
            let result = sim.set_up(sim.network.get(0), false);
            assert_eq!(result.is_err(), does == "kill");
            for pid in [0, 1] {
                assert_eq!(std::mem::take(&mut sim.protocols.column_mut::<Medic>(pid).unwrap().log), expected);
            }
            if does == "kill" {
                break;
            }
        }
    }
}

#[test]
fn final_runs_change_nothing() {
    for control in [
        "MassCrash\ncontrol.c.at 10\ncontrol.c.fraction 0.5\ncontrol.c.downtime 5",
        "RandomDepartures\ncontrol.c.step 10\ncontrol.c.until 100\ncontrol.c.lifetime 500",
        "RandomOutages\ncontrol.c.step 10\ncontrol.c.until 100\ncontrol.c.uptime 100\ncontrol.c.downtime 20",
    ] {
        for engine in [NORMAL, WINDOWS, CYCLES] {
            let config = format!("{engine}control.c {control}\n");
            assert_eq!(log(&format!("{config}control.c.FINAL\n")), log(&config));
        }
    }
}

#[test]
fn classes_of_users_have_the_short_names_first() {
    struct Mine;

    impl<R: SimRng> Control<R> for Mine {
        fn execute(&mut self, _: &mut Sim<R>) -> SimResult<bool> {
            Err(SimError::runtime("mine"))
        }
    }

    for (class, expected) in [
        ("MassCrash", Err(SimError::runtime("mine"))),
        ("failures.MassCrash\ncontrol.c.at 1\ncontrol.c.fraction 0.5", Ok(())),
    ] {
        let mut registry = watcher();
        registry.control("user.MassCrash", |_, _| Ok(Box::new(Mine)));
        assert_eq!(try_run(&format!("{WATCHED}{CYCLES}control.c {class}\n"), registry).0, expected);
    }
}
