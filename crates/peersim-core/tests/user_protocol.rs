//! A protocol and a control written outside the crate, registered under their own class
//! names and run in-process.

use peersim_core::*;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

/// Every node and one random neighbour both take the larger of their two values.
struct MaxGossip {
    value: Vec<i64>,
}

impl<R: SimRng> Protocol<R> for MaxGossip {
    fn java_class(&self) -> &'static str {
        "user.MaxGossip"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.value.push(self.value[from.slot()]);
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for MaxGossip {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        // the column that is running is reached through self, never through the simulator
        assert!(sim.protocols.get(pid).is_err());
        let linkable = sim.protocols.linkable(sim.linkable_pid(pid)?)?;
        let degree = linkable.degree(node, &sim.network);
        if degree > 0 {
            let r = sim.rng.next_int_bound(degree as i32) as usize;
            let peer = linkable.neighbor(node, r, &sim.network);
            let max = self.value[node.slot()].max(self.value[peer.slot()]);
            self.value[node.slot()] = max;
            self.value[peer.slot()] = max;
        }
        Ok(())
    }
}

/// Numbers the nodes, then reports how many hold the largest number.
struct Count {
    pid: Pid,
    seeded: bool,
}

impl<R: SimRng> Control<R> for Count {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let size = sim.network.size();
        let column = sim.protocols.column_mut::<MaxGossip>(self.pid)?;
        if !self.seeded {
            for (i, node) in sim.network.nodes().iter().enumerate() {
                column.value[node.slot()] = i as i64;
            }
            self.seeded = true;
        }
        let top = size as i64 - 1;
        let holders = sim
            .network
            .nodes()
            .iter()
            .filter(|n| column.value[n.slot()] == top)
            .count();
        sim.println(format_args!("{} {holders}", sim.time()));
        Ok(holders == size)
    }
}

#[derive(Clone, Default)]
struct Captured(Rc<RefCell<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn user_components_run_under_the_cycle_engine() {
    let mut properties = Properties::new();
    properties
        .load_parsed(
            "random.seed 7\nsimulation.cycles 50\nnetwork.size 200\n\
             protocol.lnk IdleProtocol\nprotocol.max MaxGossip\nprotocol.max.linkable lnk\n\
             init.rnd WireKOut\ninit.rnd.protocol lnk\ninit.rnd.k 4\n\
             control.count user.Count\ncontrol.count.protocol max\n",
        )
        .unwrap();
    let mut registry = Registry::new();
    registry.protocol("user.MaxGossip", |_, _| {
        Ok(Box::new(MaxGossip { value: vec![0] }))
    });
    registry.control("user.Count", |prefix, sim| {
        let pid = sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid;
        Ok(Box::new(Count { pid, seeded: false }))
    });
    let stdout = Captured::default();
    let config = Config::new(properties).unwrap();
    let mut sim = Sim::untraced(config, registry, Box::new(stdout.clone()));
    assert_eq!(engine::run(&mut sim), Ok(Some(engine::Engine::CycleDriven)));
    sim.finish().unwrap();

    let text = String::from_utf8(stdout.0.borrow().clone()).unwrap();
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines[0], "0 1");
    let last = lines.last().unwrap();
    assert!(last.ends_with(" 200"), "did not converge: {last}");
    assert!(lines.len() < 50, "the control's stop was not honoured");
}

#[test]
fn cleanup_reaches_checked_out_protocols_and_runs_before_reset() {
    struct Cleanup(Rc<RefCell<Vec<NodeId>>>);

    impl<R: SimRng> Protocol<R> for Cleanup {
        fn java_class(&self) -> &'static str {
            "user.Cleanup"
        }

        fn clone_node(&mut self, _: NodeId) {}

        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            None
        }

        fn on_kill(&mut self, node: NodeId) {
            self.0.borrow_mut().push(node);
        }
    }

    let mut properties = Properties::new();
    properties.load_parsed("network.size 3\nprotocol.p user.Cleanup\n").unwrap();
    let mut registry = Registry::new();
    registry.protocol("user.Cleanup", |_, _| Ok(Box::new(Cleanup(Rc::default()))));
    let mut sim = Sim::untraced(
        Config::new(properties).unwrap(),
        registry,
        Box::new(std::io::sink()),
    );
    sim.reset_network().unwrap();
    let killed = Rc::clone(&sim.protocols.column::<Cleanup>(0).unwrap().0);
    let nodes = sim.network.nodes().to_vec();
    sim.with_protocol(0, |_, sim| sim.remove_last_node()).unwrap();
    assert_eq!(*killed.borrow(), [nodes[2]]);
    sim.reset_network().unwrap();
    assert_eq!(*killed.borrow(), [nodes[2], nodes[1], nodes[0]]);
}

#[test]
fn control_starts_a_protocol_that_tells_its_events_apart() {
    struct Ping(NodeId);
    struct Pong;

    impl Event for Ping {
        fn java_class(&self) -> &'static str {
            "user.Ping"
        }
    }

    impl Event for Pong {
        fn java_class(&self) -> &'static str {
            "user.Pong"
        }
    }

    #[derive(Default)]
    struct Join {
        pings: usize,
        pongs: usize,
    }

    impl Join {
        fn start<R: SimRng>(&self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
            let first = sim.network.get(0);
            sim.add_event(1, Box::new(Ping(node)), first, pid)
        }
    }

    impl<R: SimRng> Protocol<R> for Join {
        fn java_class(&self) -> &'static str {
            "user.Join"
        }

        fn clone_node(&mut self, _: NodeId) {}

        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            None
        }

        fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
            Some(self)
        }
    }

    impl<R: SimRng> EdProtocol<R> for Join {
        fn process_event(
            &mut self,
            _: NodeId,
            pid: Pid,
            event: Box<dyn Event>,
            sim: &mut Sim<R>,
        ) -> SimResult<()> {
            if event.is::<Pong>() {
                self.pongs += 1;
            } else if let Some(ping) = event.downcast_ref::<Ping>() {
                self.pings += 1;
                sim.add_event(1, Box::new(Pong), ping.0, pid)?;
            }
            Ok(())
        }
    }

    struct Start;

    impl<R: SimRng> Control<R> for Start {
        fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
            for node in sim.network.nodes().to_vec() {
                sim.with_column::<Join, _>(0, |join, sim| join.start(node, 0, sim))?;
            }
            let cast = sim.with_column::<MaxGossip, _>(0, |_, _| Ok(()));
            assert_eq!(cast, sim.protocols.column::<MaxGossip>(0).map(|_| ()));
            assert!(cast.is_err());
            Ok(false)
        }
    }

    let mut properties = Properties::new();
    properties
        .load_parsed(
            "random.seed 1\nsimulation.endtime 10\nnetwork.size 3\n\
             protocol.join user.Join\ninit.start user.Start\n",
        )
        .unwrap();
    let mut registry = Registry::new();
    registry.protocol("user.Join", |_, _| Ok(Box::new(Join::default())));
    registry.control("user.Start", |_, _| Ok(Box::new(Start)));
    let mut sim = Sim::untraced(
        Config::new(properties).unwrap(),
        registry,
        Box::new(std::io::sink()),
    );
    engine::run(&mut sim).unwrap();
    let join = sim.protocols.column::<Join>(0).unwrap();
    assert_eq!((join.pings, join.pongs), (3, 3));
}

/// Runs a control with these times in both engines and both modes, checks that they agree,
/// and returns the times it ran at.
fn run_scheduled(times: &str, options: &str) -> (SimResult<()>, Vec<i64>) {
    struct Replay {
        times: Vec<i64>,
    }

    impl<R: SimRng> Control<R> for Replay {
        fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
            sim.println(sim.time());
            Ok(sim.time() == 7)
        }

        fn schedule(&mut self, _: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
            Some(Box::new(std::mem::take(&mut self.times).into_iter()))
        }
    }

    let run = |duration: &str, compat| {
        let mut properties = Properties::new();
        properties.compat_1_0_5 = compat;
        properties
            .load_parsed(&format!(
                "random.seed 1\n{duration} 10\nnetwork.size 1\n\
                 control.r user.Replay\ncontrol.r.times {times}\n{options}"
            ))
            .unwrap();
        let mut registry = Registry::new();
        registry.control("user.Replay", |prefix, sim| {
            let times = sim.config.get_string(&format!("{prefix}.times"))?;
            let times = times.split_terminator(',').map(|time| time.parse().unwrap()).collect();
            Ok(Box::new(Replay { times }))
        });
        let stdout = Captured::default();
        let mut sim = Sim::untraced(
            Config::new(properties).unwrap(),
            registry,
            Box::new(stdout.clone()),
        );
        let result = engine::run(&mut sim).map(|_| ());
        let text = String::from_utf8(stdout.0.borrow().clone()).unwrap();
        let ran = text.lines().filter(|l| !l.is_empty()).map(|l| l.parse().unwrap()).collect();
        (result, ran)
    };
    let expected = run("simulation.cycles", false);
    assert_eq!(run("simulation.cycles", true), expected);
    assert_eq!(run("simulation.endtime", false), expected);
    assert_eq!(run("simulation.endtime", true), expected);
    expected
}

#[test]
fn control_supplies_its_own_schedule() {
    assert_eq!(run_scheduled("0,1,4,12", ""), (Ok(()), vec![0, 1, 4]));
    assert_eq!(run_scheduled("", ""), (Ok(()), vec![]));
    // the configured times are not used
    assert_eq!(run_scheduled("3", "control.r.step 1\n"), (Ok(()), vec![3]));
    // it stops the run at 7
    assert_eq!(run_scheduled("2,7,8", ""), (Ok(()), vec![2, 7]));
    // the time after that is not taken
    assert_eq!(run_scheduled("7,1", ""), (Ok(()), vec![7]));
    let experiments = run_scheduled("2,5", "simulation.experiments 2\n");
    assert_eq!(experiments, (Ok(()), vec![2, 5, 2, 5]));
}

#[test]
fn control_with_its_own_schedule_still_runs_after_the_simulation() {
    let (result, ran) = run_scheduled("3,7", "control.r.FINAL\n");
    assert_eq!(result, Ok(()));
    assert_eq!(ran, [3, 7, 7]);
}

#[test]
fn own_schedule_must_increase() {
    let error = |message: &str| Err(SimError::illegal_argument(message));
    assert_eq!(
        run_scheduled("4,2", ""),
        (error("control.r: schedule has time 2 after 4"), vec![4])
    );
    assert_eq!(
        run_scheduled("4,4", ""),
        (error("control.r: schedule has time 4 after 4"), vec![4])
    );
    assert_eq!(
        run_scheduled("-3", ""),
        (error("control.r: schedule has negative time -3"), vec![])
    );
}

/// Every node creates one node from its handler, which starts with its creator's value.
struct Spawner {
    value: Vec<i64>,
}

impl Spawner {
    fn spawn<R: SimRng>(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        let slots = sim.network.slots();
        assert!(sim.clone_node(node).unwrap_err().to_string().contains("clone_node_with"));
        assert!(sim.clone_node_with(node, pid + 1, self).is_err());
        assert_eq!(sim.network.slots(), slots);

        self.value[node.slot()] = 7;
        let new = sim.clone_node_with(node, pid, self)?;
        self.value[node.slot()] = 8;
        assert_eq!(self.value[new.slot()], 7);
        assert_eq!((sim.state.node, sim.network.index(new)), (new, sim.network.index(node)));
        assert_eq!(sim.protocols.linkable(pid + 1)?.degree(new, &sim.network), 0);
        self.value[new.slot()] = 9;
        sim.network.add(new)?;
        sim.println(sim.network.size());
        Ok(())
    }
}

struct Spawn;

impl Event for Spawn {
    fn java_class(&self) -> &'static str {
        "user.Spawn"
    }
}

impl<R: SimRng> Protocol<R> for Spawner {
    fn java_class(&self) -> &'static str {
        "user.Spawner"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.value.push(self.value[from.slot()]);
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }

    fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Spawner {
    fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        if self.value[node.slot()] == 0 {
            self.spawn(node, pid, sim)?;
        }
        Ok(())
    }
}

impl<R: SimRng> EdProtocol<R> for Spawner {
    fn process_event(
        &mut self,
        node: NodeId,
        pid: Pid,
        _: Box<dyn Event>,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        self.spawn(node, pid, sim)
    }
}

/// Sends every node a `Spawn`.
struct Post;

impl<R: SimRng> Control<R> for Post {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for node in sim.network.nodes().to_vec() {
            sim.add_event(1, Box::new(Spawn), node, 0)?;
        }
        Ok(false)
    }
}

#[test]
fn a_running_protocol_creates_nodes() {
    for engine in ["simulation.cycles 1\n", "simulation.endtime 5\ninit.post user.Post\n"] {
        let mut properties = Properties::new();
        properties
            .load_parsed(&format!(
                "random.seed 1\nnetwork.size 3\n{engine}\
                 protocol.a user.Spawner\nprotocol.b IdleProtocol\n"
            ))
            .unwrap();
        let mut registry = Registry::new();
        registry.protocol("user.Spawner", |_, _| Ok(Box::new(Spawner { value: vec![0] })));
        registry.control("user.Post", |_, _| Ok(Box::new(Post)));
        let stdout = Captured::default();
        let mut sim = Sim::new(
            Config::new(properties).unwrap(),
            registry,
            JavaRandom::with_observer(0, TraceObserver(NullTracer)),
            Box::new(stdout.clone()),
            0,
        );
        engine::run(&mut sim).unwrap();
        sim.finish().unwrap();
        let text = String::from_utf8(stdout.0.borrow().clone()).unwrap();
        assert_eq!(text.split_whitespace().collect::<Vec<_>>(), ["4", "5", "6"]);
        let column = sim.protocols.column::<Spawner>(0).unwrap();
        assert_eq!(column.value, [0, 8, 8, 8, 9, 9, 9]);
    }
}

/// The state of a node is whether `on_kill` has run for it.
struct Killed(Vec<bool>);

impl<R: SimRng> Protocol<R> for Killed {
    fn java_class(&self) -> &'static str {
        "user.Killed"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.0.push(self.0[from.slot()]);
    }

    fn on_kill(&mut self, node: NodeId) {
        self.0[node.slot()] = true;
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Killed {
    fn next_cycle(&mut self, _: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        if sim.network.size() == 3 {
            let down = sim.network.get(1);
            sim.network.set_up(down, false)?;
            let clone = sim.clone_node_with(down, pid, self)?;
            assert_eq!(sim.network.fail_state(clone), FailState::Down);
            assert_eq!(sim.network.index(clone), 1);

            let dead = sim.remove_last_node()?;
            let clone = sim.clone_node_with(dead, pid, self)?;
            assert!(self.0[clone.slot()]);
            assert_eq!(sim.network.fail_state(clone), FailState::Dead);
        }
        Ok(())
    }
}

#[test]
fn a_clone_copies_the_state_its_original_has_now() {
    let mut properties = Properties::new();
    properties
        .load_parsed("random.seed 1\nsimulation.cycles 1\nnetwork.size 3\nprotocol.k user.Killed\n")
        .unwrap();
    let mut registry = Registry::new();
    registry.protocol("user.Killed", |_, _| Ok(Box::new(Killed(vec![false]))));
    let mut sim = Sim::new(
        Config::new(properties).unwrap(),
        registry,
        JavaRandom::with_observer(0, TraceObserver(NullTracer)),
        Box::new(std::io::sink()),
        0,
    );
    engine::run(&mut sim).unwrap();
    assert_eq!(sim.network.size(), 2);
}

#[test]
fn only_large_networks_prefetch_the_node_of_the_next_event() {
    struct Tick;

    impl Event for Tick {
        fn java_class(&self) -> &'static str {
            "user.Tick"
        }
    }

    #[derive(Default)]
    struct Order {
        prefetched: RefCell<Vec<NodeId>>,
        processed: Vec<NodeId>,
    }

    impl<R: SimRng> Protocol<R> for Order {
        fn java_class(&self) -> &'static str {
            "user.Order"
        }

        fn clone_node(&mut self, _: NodeId) {}

        fn prefetch(&self, node: NodeId) {
            self.prefetched.borrow_mut().push(node);
        }

        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            None
        }

        fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
            Some(self)
        }
    }

    impl<R: SimRng> EdProtocol<R> for Order {
        fn process_event(
            &mut self,
            node: NodeId,
            _: Pid,
            _: Box<dyn Event>,
            _: &mut Sim<R>,
        ) -> SimResult<()> {
            self.processed.push(node);
            Ok(())
        }
    }

    struct Start;

    impl<R: SimRng> Control<R> for Start {
        fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
            for i in 0..100 {
                sim.add_event(i % 7, Box::new(Tick), sim.network.get(i as usize), 0)?;
            }
            Ok(false)
        }
    }

    for (nodes, large) in [(1_000, false), (200_000, true)] {
        let mut properties = Properties::new();
        properties
            .load_parsed(&format!(
                "random.seed 1\nnetwork.size {nodes}\nsimulation.endtime 10\n\
                 protocol.o user.Order\ninit.s user.Start\n"
            ))
            .unwrap();
        let mut registry = Registry::new();
        registry.protocol("user.Order", |_, _| Ok(Box::new(Order::default())));
        registry.control("user.Start", |_, _| Ok(Box::new(Start)));
        let config = Config::new(properties).unwrap();
        let mut sim = Sim::untraced(config, registry, Box::new(std::io::sink()));
        engine::run(&mut sim).unwrap();
        let order = sim.protocols.column::<Order>(0).unwrap();
        assert_eq!(order.processed.len(), 100);
        let expected: &[NodeId] = if large { &order.processed } else { &[] };
        assert_eq!(*order.prefetched.borrow(), expected);
    }
}

#[test]
fn a_cycle_prefetches_the_linkable_of_its_protocol() {
    struct Tick;

    impl Event for Tick {
        fn java_class(&self) -> &'static str {
            "user.Tick"
        }
    }

    #[derive(Default)]
    struct Links(RefCell<Vec<NodeId>>);

    impl<R: SimRng> Protocol<R> for Links {
        fn java_class(&self) -> &'static str {
            "user.Links"
        }

        fn clone_node(&mut self, _: NodeId) {}

        fn prefetch(&self, node: NodeId) {
            self.0.borrow_mut().push(node);
        }

        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            None
        }
    }

    #[derive(Default)]
    struct Cycles(Vec<NodeId>);

    impl<R: SimRng> Protocol<R> for Cycles {
        fn java_class(&self) -> &'static str {
            "user.Cycles"
        }

        fn clone_node(&mut self, _: NodeId) {}

        fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
            Some(self)
        }

        fn ed(&mut self) -> Option<&mut dyn EdProtocol<R>> {
            Some(self)
        }
    }

    impl<R: SimRng> CdProtocol<R> for Cycles {
        fn next_cycle(&mut self, node: NodeId, pid: Pid, sim: &mut Sim<R>) -> SimResult<()> {
            assert_eq!(sim.linkable_pid(pid)?, 0);
            self.0.push(node);
            sim.add_event(0, Box::new(Tick), node, pid)
        }
    }

    impl<R: SimRng> EdProtocol<R> for Cycles {
        fn process_event(
            &mut self,
            _: NodeId,
            _: Pid,
            _: Box<dyn Event>,
            _: &mut Sim<R>,
        ) -> SimResult<()> {
            Ok(())
        }
    }

    let mut properties = Properties::new();
    properties
        .load_parsed(
            "random.seed 1\nnetwork.size 200000\nsimulation.endtime 1\n\
             protocol.a user.Links\nprotocol.b user.Cycles\nprotocol.b.linkable a\n\
             protocol.b.step 1\ninit.s CDScheduler\ninit.s.protocol b\n",
        )
        .unwrap();
    let mut registry = Registry::new();
    registry.protocol("user.Links", |_, _| Ok(Box::new(Links::default())));
    registry.protocol("user.Cycles", |_, _| Ok(Box::new(Cycles::default())));
    let config = Config::new(properties).unwrap();
    let mut sim = Sim::untraced(config, registry, Box::new(std::io::sink()));
    engine::run(&mut sim).unwrap();
    let cycles = &sim.protocols.column::<Cycles>(1).unwrap().0;
    assert_eq!(cycles.len(), 200_000);
    // the linkables are read from the configuration when the first cycle asks for them
    let links = sim.protocols.column::<Links>(0).unwrap();
    assert_eq!(*links.0.borrow(), cycles[1..]);
}
