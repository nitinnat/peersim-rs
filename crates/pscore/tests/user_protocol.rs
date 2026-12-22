//! A protocol and a control written outside the crate, registered under their own class
//! names and run in-process.

use pscore::*;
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

        fn schedule(&mut self) -> Option<Box<dyn Iterator<Item = i64>>> {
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
