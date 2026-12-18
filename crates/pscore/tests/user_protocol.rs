//! A protocol and a control written outside the crate, registered under their own class
//! names and run in-process.

use javarand::JavaRandom;
use psconfig::{Config, Properties};
use pscore::{
    engine, CdProtocol, Control, NodeId, Pid, Protocol, Registry, Sim, SimResult, SimRng,
    TraceObserver,
};
use pstrace::NullTracer;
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
    let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
    let config = Config::new(properties).unwrap();
    let mut sim = Sim::new(config, registry, rng, Box::new(stdout.clone()), 0);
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

        fn on_kill(&mut self, node: NodeId) {
            self.0.borrow_mut().push(node);
        }
    }

    let mut properties = Properties::new();
    properties.load_parsed("network.size 3\nprotocol.p user.Cleanup\n").unwrap();
    let mut registry = Registry::new();
    registry.protocol("user.Cleanup", |_, _| Ok(Box::new(Cleanup(Rc::default()))));
    let mut sim = Sim::new(
        Config::new(properties).unwrap(),
        registry,
        JavaRandom::with_observer(0, TraceObserver(NullTracer)),
        Box::new(std::io::sink()),
        0,
    );
    sim.reset_network().unwrap();
    let killed = Rc::clone(&sim.protocols.column::<Cleanup>(0).unwrap().0);
    let nodes = sim.network.nodes().to_vec();
    sim.with_protocol(0, |_, sim| sim.remove_last_node()).unwrap();
    assert_eq!(*killed.borrow(), [nodes[2]]);
    sim.reset_network().unwrap();
    assert_eq!(*killed.borrow(), [nodes[2], nodes[1], nodes[0]]);
}
