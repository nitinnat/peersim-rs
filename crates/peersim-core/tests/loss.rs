//! Lost and duplicated messages, and the counts of transports.

use peersim_core::components::faults::FaultyTransport;
use peersim_core::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Every cycle sends a numbered message to a random neighbor. A node adds up what it gets.
#[derive(Default)]
struct Numbers {
    received: AtomicU64,
    /// Whether messages can be duplicated.
    copies: bool,
}

struct Number {
    value: u64,
    copies: bool,
}

impl Event for Number {
    fn java_class(&self) -> &'static str {
        "user.Number"
    }

    fn size(&self) -> u64 {
        self.value % 7
    }

    fn clone_event(&self) -> Option<Box<dyn Event>> {
        self.copies.then(|| Box::new(Number { ..*self }) as Box<dyn Event>)
    }
}

impl LocalProtocol for Numbers {
    /// How many were sent, and a hash of what arrived.
    type Node = (u64, u64);
    type Message = Number;
    const CYCLES: bool = true;

    fn java_class(&self) -> &'static str {
        "user.Numbers"
    }

    fn cycle(&self, node: &mut (u64, u64), ctx: &mut impl LocalCtx<Number>) -> SimResult<()> {
        node.0 += 1;
        match ctx.random_neighbor()? {
            Some(peer) => ctx.send(peer, Number { value: node.0, copies: self.copies }),
            None => Ok(()),
        }
    }

    fn message(&self, node: &mut (u64, u64), message: Number, ctx: &mut impl LocalCtx<Number>) -> SimResult<()> {
        self.received.fetch_add(1, Relaxed);
        node.1 = (node.1 ^ message.value ^ ctx.time() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(9);
        Ok(())
    }
}

/// Time, transport, IDs of both ends, protocol and number.
type Record = (i64, Pid, i64, i64, Pid, u64);

/// Keeps all lost messages.
struct Watch;

#[derive(Default)]
struct Seen(Rc<RefCell<Vec<Record>>>);

impl<R: SimRng> Control<R> for Watch {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let seen = Rc::clone(&sim.statics::<Seen>().0);
        sim.on_loss(move |loss| {
            let value = loss.event.downcast_ref::<Number>().unwrap().value;
            let (from, to) = (loss.network.id(loss.src), loss.network.id(loss.dest));
            seen.borrow_mut().push((loss.time, loss.transport, from, to, loss.pid, value));
        });
        Ok(false)
    }
}

const BASE: &str = "random.seed 1\nnetwork.size 200\nsimulation.endtime 20000\n\
    protocol.l IdleProtocol\nprotocol.t UniformRandomTransport\n\
    protocol.t.mindelay 10\nprotocol.t.maxdelay 60\n\
    protocol.v user.Numbers\nprotocol.v.linkable l\nprotocol.v.transport t\n\
    protocol.v.step 100\nprotocol.v.until 19000\n\
    init.w WireKOut\ninit.w.protocol l\ninit.w.k 5\n\
    init.x user.Watch\ninit.y CDScheduler\ninit.y.protocol v\ninit.y.randstart\n";

const FAULTY: &str = "protocol.f FaultyTransport\nprotocol.f.transport t\nprotocol.v.transport f\n";

const ALL: &str = "protocol.f.drop 0.02\nprotocol.f.maxdrop 0.3\nprotocol.f.duplicate 0.1\n\
    protocol.f.burst.start 0.05\nprotocol.f.burst.stop 0.2\nprotocol.f.burst.drop 0.9\n";

struct Ended {
    sim: Sim<UntracedRng>,
    output: String,
    lost: Vec<Record>,
}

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

fn run_with(config: &str, compat: bool) -> SimResult<Ended> {
    let mut registry = Registry::new();
    registry.protocol("user.Numbers", |prefix, sim| {
        let copies = !sim.config.contains(&format!("{prefix}.single"));
        Ok(Box::new(Local::new(Numbers { copies, ..Numbers::default() }, (0, 0))))
    });
    registry.control("user.Watch", |_, _| Ok(Box::new(Watch)));
    let mut properties = Properties::new();
    properties.compat_1_0_5 = compat;
    properties.load_parsed(config).unwrap();
    let buffer = Buffer::default();
    let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(buffer.clone()));
    engine::run(&mut sim)?;
    sim.finish().unwrap();
    let lost = sim.statics::<Seen>().0.take();
    let output = String::from_utf8(buffer.0.take()).unwrap();
    Ok(Ended { sim, output, lost })
}

fn run(config: &str) -> Ended {
    run_with(config, false).unwrap()
}

impl Ended {
    fn pid(&self, name: &str) -> Pid {
        self.sim.config.lookup_pid(name).unwrap() as Pid
    }

    fn traffic(&self, name: &str) -> Traffic {
        self.sim.traffic(self.pid(name)).unwrap()
    }

    fn column(&self) -> &Local<Numbers> {
        self.sim.protocols.column(self.pid("v")).unwrap()
    }

    fn received(&self) -> u64 {
        self.column().protocol().received.load(Relaxed)
    }

    fn nodes(&self) -> Vec<(u64, u64)> {
        self.sim.network.nodes().iter().map(|&node| *self.column().node(node)).collect()
    }
}

const ENGINES: [&str; 2] = ["", "simulation.threads 1\n"];

#[test]
fn every_message_is_accounted_for() {
    let unreliable = "protocol.f UnreliableTransport\nprotocol.f.transport t\nprotocol.f.drop 0.2\nprotocol.v.transport f\n";
    let faulty = format!("{FAULTY}{ALL}");
    for (transport, engine, compat) in [
        (unreliable, "", false),
        (unreliable, "", true),
        (unreliable, ENGINES[1], false),
        (&faulty, "", false),
        (&faulty, "", true),
        (&faulty, ENGINES[1], false),
    ] {
        let ended = run_with(&format!("{BASE}{transport}{engine}"), compat).unwrap();
        let Traffic { sent, lost, duplicated } = ended.traffic("f");
        let nodes = ended.nodes();
        assert_eq!(sent.messages, nodes.iter().map(|node| node.0).sum::<u64>());
        assert_eq!(sent.size, nodes.iter().flat_map(|node| (1..=node.0).map(|value| value % 7)).sum::<u64>());
        assert!(lost.messages > sent.messages / 10, "{lost:?} of {sent:?}");
        assert_eq!(duplicated.messages > 0, transport == faulty);
        assert_eq!(ended.received(), sent.messages - lost.messages + duplicated.messages);

        assert_eq!(lost.messages, ended.lost.len() as u64);
        assert_eq!(lost.size, ended.lost.iter().map(|record| record.5 % 7).sum::<u64>());
        assert!(ended.lost.is_sorted_by_key(|record| record.0));
        assert!(ended.lost.iter().all(|record| (record.1, record.4) == (ended.pid("f"), ended.pid("v"))));
        assert_eq!(ended.sim.traffic(ended.pid("t")), None);
    }
}

#[test]
fn without_faults_nothing_changes() {
    for engine in ENGINES {
        // the protocols keep their IDs, which the random numbers in windows depend on
        let config = format!("{BASE}protocol.zz FaultyTransport\nprotocol.zz.transport t\n{engine}");
        let plain = run(&config);
        let counted = run(&format!("{config}protocol.v.transport zz\n"));
        assert_eq!(counted.nodes(), plain.nodes());
        assert_eq!(counted.traffic("zz").sent.messages, plain.received());
        assert_eq!(plain.traffic("zz"), Traffic::default());
    }
}

#[test]
fn threads_do_not_change_what_is_lost() {
    let config = format!(
        "{BASE}{FAULTY}{ALL}protocol.v.step 10\nprotocol.u UnreliableTransport\nprotocol.u.transport f\n\
         protocol.u.drop 0.1\nprotocol.v.transport u\ncontrol.o TrafficObserver\ncontrol.o.protocol f\n\
         control.o.step 90\n"
    )
    .replace("network.size 200\n", "network.size 30000\n")
    .replace("simulation.endtime 20000\n", "simulation.endtime 300\n");
    let run = |threads: &str| run(&format!("{config}simulation.threads {threads}\n"));
    let expected = run("1");
    assert!(expected.lost.len() > 10_000);
    for threads in ["2", "5", "auto"] {
        let ended = run(threads);
        assert!(ended.lost == expected.lost, "{threads} threads");
        assert!(ended.nodes() == expected.nodes(), "{threads} threads");
        assert_eq!(ended.output, expected.output);
    }
}

/// The random numbers of a sender do not depend on the engine, only what it sends does.
#[test]
fn both_engines_lose_the_same_messages_of_a_link() {
    // one neighbor for each node
    let config = format!("{BASE}{FAULTY}{ALL}init.w.k 1\n");
    let [normal, windows] = ENGINES.map(|engine| {
        let mut lost: Vec<_> = run(&format!("{config}{engine}")).lost.iter().map(|record| (record.2, record.5)).collect();
        lost.sort();
        lost.retain(|record| record.1 <= 180);
        lost
    });
    assert!(normal.len() > 1_000);
    assert_eq!(normal, windows);
}

#[test]
fn stacked_transports_each_lose_their_share() {
    let layers = "protocol.a UnreliableTransport\nprotocol.a.transport b\nprotocol.a.drop 0.3\n\
        protocol.b UnreliableTransport\nprotocol.b.transport f\nprotocol.b.drop 0.5\n\
        protocol.f FaultyTransport\nprotocol.f.transport c\nprotocol.f.drop 0.2\nprotocol.f.duplicate 0.5\n\
        protocol.c UnreliableTransport\nprotocol.c.transport t\nprotocol.c.drop 0.1\nprotocol.v.transport a\n";
    for engine in ENGINES {
        let ended = run(&format!("{BASE}{layers}{engine}"));
        let mut reached = ended.nodes().iter().map(|node| node.0).sum::<u64>();
        for (name, rate) in [("a", 0.3), ("b", 0.5), ("f", 0.2), ("c", 0.1)] {
            let Traffic { sent, lost, duplicated } = ended.traffic(name);
            assert_eq!(sent.messages, reached, "{name}");
            near(lost.messages, sent.messages, rate);
            reached = sent.messages - lost.messages + duplicated.messages;
        }
        assert_eq!(ended.received(), reached);
    }
}

fn near(count: u64, n: u64, probability: f64) {
    let share = count as f64 / n as f64;
    let error = (probability * (1.0 - probability) / n as f64).sqrt();
    assert!((share - probability).abs() < 4.0 * error, "{share} of {n}, expected {probability}");
}

#[test]
fn links_have_their_own_rates() {
    let path = std::env::temp_dir().join(format!("peersim-{}-links", std::process::id()));
    std::fs::write(&path, "# from to probability\n0 1 1.0\n\n1 0 0.25 # the way back\n").unwrap();
    let options = format!("protocol.f.drop 0.1\nprotocol.f.maxdrop 0.5\nprotocol.f.links {}\n", path.display());
    for engine in ENGINES {
        let ended = run(&format!("{BASE}{FAULTY}{options}{engine}"));
        let transport: &FaultyTransport = ended.sim.protocols.column(ended.pid("f")).unwrap();
        assert_eq!((transport.drop_of(0, 1), transport.drop_of(1, 0)), (1.0, 0.25));
        let rates: Vec<f64> = (0..200).flat_map(|a| (2..200).map(move |b| (a, b))).map(|(a, b)| transport.drop_of(a, b)).collect();
        assert!(rates.iter().all(|rate| (0.1..0.5).contains(rate)));
        let mean = rates.iter().sum::<f64>() / rates.len() as f64;
        assert!((mean - 0.3).abs() < 4.0 * 0.4 / (12.0 * rates.len() as f64).sqrt(), "{mean}");
        assert_ne!(transport.drop_of(2, 3), transport.drop_of(3, 2));

        // the 1000 links differ more than they would with one rate
        let (mut expected, mut variance) = (0.0, 0.0);
        let network = &ended.sim.network;
        let links = ended.sim.protocols.linkable(ended.pid("l")).unwrap();
        for &node in network.nodes() {
            let sent = ended.column().node(node).0 as f64;
            for i in 0..5 {
                let rate = transport.drop_of(network.id(node), network.id(links.neighbor(node, i, network)));
                expected += sent / 5.0 * rate;
                variance += sent / 5.0 * rate;
            }
        }
        let lost = ended.lost.len() as f64;
        assert!((lost - expected).abs() < 4.0 * f64::sqrt(variance), "{lost}, expected {expected}");
    }
    // the IDs of the second experiment go on after those of the first and the prototype
    let ended = run(&format!("{BASE}{FAULTY}{options}simulation.experiments 2\n"));
    let transport: &FaultyTransport = ended.sim.protocols.column(ended.pid("f")).unwrap();
    let id = |i| ended.sim.network.id(ended.sim.network.get(i));
    assert_eq!(id(0), 201);
    assert_eq!((transport.drop_of(id(0), id(1)), transport.drop_of(id(1), id(0))), (1.0, 0.25));

    std::fs::write(&path, "0 1 1.5\n").unwrap();
    let error = run_with(&format!("{BASE}{FAULTY}{options}"), false).err().unwrap().to_string();
    std::fs::remove_file(&path).unwrap();
    assert!(error.contains("line 1: must be two nodes and a probability"), "{error}");
}

#[test]
fn controls_can_cut_links() {
    struct Cut;
    impl<R: SimRng> Control<R> for Cut {
        fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
            let pid = sim.config.lookup_pid("f")? as Pid;
            let transport = sim.protocols.column_mut::<FaultyTransport>(pid)?;
            assert!(transport.set_drop(0, 1, -0.5).is_err());
            for to in 0..10 {
                transport.set_drop(3, to, 1.0)?;
            }
            Ok(false)
        }
    }
    for engine in ENGINES {
        let mut registry = Registry::new();
        registry.protocol("user.Numbers", |_, _| Ok(Box::new(Local::new(Numbers::default(), (0, 0)))));
        registry.control("user.Watch", |_, _| Ok(Box::new(Watch)));
        registry.control("user.Cut", |_, _| Ok(Box::new(Cut)));
        let mut properties = Properties::new();
        properties
            .load_parsed(&format!("{BASE}{FAULTY}{engine}network.size 10\ncontrol.c user.Cut\ncontrol.c.at 5000\n"))
            .unwrap();
        let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
        engine::run(&mut sim).unwrap();
        let lost = sim.statics::<Seen>().0.take();
        assert_eq!(lost.len(), 140);
        assert!(lost.iter().all(|record| record.0 >= 5000 && record.2 == 3));
    }
}

#[test]
fn churn_with_reused_slots_keeps_the_streams() {
    let churn = "control.d DynamicNetwork\ncontrol.d.add -40\ncontrol.d.from 1000\ncontrol.d.step 500\n\
        control.e DynamicNetwork\ncontrol.e.add 40\ncontrol.e.from 1200\ncontrol.e.step 500\n\
        control.e.init.0 RandNI\ncontrol.e.init.0.protocol l\ncontrol.e.init.0.k 5\n\
        control.e.init.1 CDScheduler\ncontrol.e.init.1.protocol v\n";
    for engine in ENGINES {
        let run = |reuse: bool| {
            let mut registry = Registry::new();
            registry.protocol("user.Numbers", |_, _| {
                Ok(Box::new(Local::new(Numbers { copies: true, ..Numbers::default() }, (0, 0))))
            });
            registry.control("user.Watch", |_, sim| {
                sim.on_loss(|_| {});
                Ok(Box::new(StopWatch))
            });
            registry.reuse_slots = reuse;
            let mut properties = Properties::new();
            properties.load_parsed(&format!("{BASE}{FAULTY}{ALL}{churn}{engine}")).unwrap();
            let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
            engine::run(&mut sim).unwrap();
            let traffic = [sim.traffic(sim.config.lookup_pid("f").unwrap() as Pid).unwrap()];
            (traffic, sim.network.slots())
        };
        let (kept, reused) = (run(false), run(true));
        assert!(reused.1 < kept.1);
        assert_eq!(reused.0, kept.0);
    }
}

struct StopWatch;

impl<R: SimRng> Control<R> for StopWatch {
    fn execute(&mut self, _: &mut Sim<R>) -> SimResult<bool> {
        Ok(false)
    }
}

#[test]
fn wrong_settings_are_refused() {
    for (options, expected) in [
        ("protocol.f.drop 1.1\n", "\"protocol.f.drop\": must be between 0 and 1"),
        ("protocol.f.drop -0.1\n", "\"protocol.f.drop\": must be between 0 and 1"),
        ("protocol.f.drop 0.5\nprotocol.f.maxdrop 0.4\n", "\"protocol.f.maxdrop\": is smaller than drop"),
        ("protocol.f.duplicate 2\n", "\"protocol.f.duplicate\": must be between 0 and 1"),
        ("protocol.f.burst.start 0.1\n", "protocol.f.burst.stop"),
        ("protocol.f.burst.start 0.1\nprotocol.f.burst.stop 0\n", "\"protocol.f.burst.stop\": must be above 0"),
        ("protocol.f.transport f\n", "\"protocol.f.transport\": is this transport itself"),
        ("protocol.f.links /no/such/file\n", "\"protocol.f.links\": /no/such/file"),
        ("control.o TrafficObserver\ncontrol.o.protocol t\n", "UniformRandomTransport counts no messages"),
        ("protocol.f.duplicate 1\nprotocol.v.single\n", "user.Number cannot be duplicated"),
    ] {
        for engine in ENGINES {
            let error = run_with(&format!("{BASE}{FAULTY}{options}{engine}"), false).err();
            let error = error.unwrap_or_else(|| panic!("ran: {options}")).to_string();
            assert!(error.contains(expected), "{error}");
        }
    }
}

#[test]
fn the_observer_reports_what_it_prints() {
    let ended = run(&format!(
        "{BASE}{FAULTY}{ALL}control.o TrafficObserver\ncontrol.o.protocol f\ncontrol.o.step 5000\ncontrol.o.FINAL\n"
    ));
    let last = ended.output.lines().last().unwrap();
    let Traffic { sent, lost, duplicated } = ended.traffic("f");
    let numbers = [sent, lost, duplicated].map(|count| format!("{} {}", count.messages, count.size)).join(" ");
    assert_eq!(last, format!("control.o: {} {numbers}", ended.sim.time()));

    let mut properties = Properties::new();
    let config = format!("{BASE}{FAULTY}control.o TrafficObserver\ncontrol.o.protocol f\ncontrol.o.at 5000\n");
    let config = config.replace("user.Numbers", "example.edaggregation.AverageED").replace("init.x user.Watch\n", "");
    properties.load_parsed(&config).unwrap();
    let outcome = results::run::<cli::Stock>(properties);
    assert_eq!(outcome.result, Ok(()));
    let names: Vec<_> = outcome.rows[0].values.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["sent", "sent_size", "lost", "lost_size", "duplicated", "duplicated_size"]);
}

/// A transport of a user, which loses every third message.
#[test]
fn other_transports_can_count_too() {
    struct Third(u64);
    impl<R: SimRng> Protocol<R> for Third {
        fn java_class(&self) -> &'static str {
            "user.Third"
        }
        fn clone_node(&mut self, _: NodeId) {}
        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            None
        }
        fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
            Some(self)
        }
        fn counts_traffic(&self) -> bool {
            true
        }
    }
    impl<R: SimRng> Transport<R> for Third {
        fn send(&mut self, src: NodeId, dest: NodeId, msg: Box<dyn Event>, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
            let own = sim.config.lookup_pid("f")? as Pid;
            sim.count_sent(own, msg.as_ref());
            self.0 += 1;
            if self.0 % 3 == 0 {
                sim.count_lost(own, src, dest, msg.as_ref(), pid);
                return Ok(());
            }
            sim.add_event(10, msg, dest, pid)
        }
        fn latency(&mut self, _: NodeId, _: NodeId, _: &mut Sim<R>) -> SimResult<i64> {
            Ok(10)
        }
    }
    let mut registry = Registry::new();
    registry.protocol("user.Third", |_, _| Ok(Box::new(Third(0))));
    let config = format!("{BASE}protocol.f user.Third\nprotocol.v.transport f\n")
        .replace("user.Numbers", "example.edaggregation.AverageED")
        .replace("init.x user.Watch\n", "");
    let mut properties = Properties::new();
    properties.load_parsed(&config).unwrap();
    let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
    let calls = Rc::new(RefCell::new(0));
    let counter = Rc::clone(&calls);
    sim.on_loss(move |_| *counter.borrow_mut() += 1);
    engine::run(&mut sim).unwrap();
    let traffic = sim.traffic(sim.config.lookup_pid("f").unwrap() as Pid).unwrap();
    assert_eq!(traffic.lost.messages, traffic.sent.messages / 3);
    assert_eq!(traffic.lost.messages, *calls.borrow());
}
