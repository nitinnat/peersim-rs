//! What can only be seen from inside: the safety checks, and the state of the servers at the end.

use super::*;

fn try_run(changes: &str) -> (SimResult<()>, Sim<UntracedRng>) {
    let mut args = vec![concat!(env!("CARGO_MANIFEST_DIR"), "/configs/raft_faults.txt").to_string()];
    args.extend(changes.split_whitespace().map(String::from));
    let properties = Properties::from_args(&args, false).unwrap().properties;
    let mut registry = Registry::new();
    register(&mut registry);
    let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(std::io::sink()));
    let result = engine::run(&mut sim).map(drop);
    (result, sim)
}

fn raft(sim: &Sim<UntracedRng>) -> &Local<Raft> {
    sim.protocols.column(sim.config.lookup_pid("raft").unwrap() as Pid).unwrap()
}

/// Faults for two minutes, then half a minute without any. Only the loss of messages goes on.
const CALM_END: &str = "simulation.endtime=150000 control.clients.until=120000 control.crash.until=120000 \
                        control.crashes.until=120000 control.isolate.until=120000 control.split.until=120000";

/// The parameters of a run with four clusters, and whether its network is good enough for leaders to
/// stay in office.
fn networks() -> impl Iterator<Item = (String, bool)> {
    let delays = [(1, 1), (1, 10), (1, 40), (20, 200)];
    let losses = [0.0, 0.05, 0.3];
    (1..=9).flat_map(move |size| {
        (0..12).map(move |i| {
            let ((min, max), loss) = (delays[i % 4], losses[i / 4]);
            let network = format!(
                "network.size={} init.clusters.size={size} random.seed={} protocol.raft.heartbeat=30 \
                 protocol.udp.mindelay={min} protocol.udp.maxdelay={max} protocol.net.drop={loss}",
                4 * size,
                100 * size + i,
            );
            (network, max < 100 && loss < 0.1)
        })
    })
}

/// 432 clusters of 1 to 9 servers, each through two minutes with a fault about every second.
#[test]
fn safety_holds_and_the_logs_end_up_the_same() {
    for (i, (network, good)) in networks().enumerate() {
        let engine = if i % 5 == 0 { "simulation.threads=1" } else { "" };
        let (result, sim) = try_run(&format!("{CALM_END} {network} {engine}"));
        result.unwrap_or_else(|error| panic!("{network}: {}", error.message()));
        let raft = raft(&sim);
        for cluster in raft.protocol().clusters() {
            // leaders cannot stay in office with delays as long as the timeouts
            assert!(cluster.record().committed > 0 || network.contains("maxdelay=200"), "{network}");
            if !good {
                continue;
            }
            assert!(cluster.record().has_leader(), "{network}");
            let nodes: Vec<_> = cluster.members.iter().map(|&node| raft.node(node)).collect();
            assert_eq!(nodes.iter().filter(|node| node.is_leader()).count(), 1, "{network}");
            let (last, digest) = (nodes[0].log.last(), nodes[0].log.digest(nodes[0].log.last()));
            assert!(last > 500, "{network}: {last}");
            for node in nodes {
                assert_eq!((node.log.last(), node.log.digest(last)), (last, digest), "{network}");
                // and all of them know it
                assert_eq!((node.commit, node.log.base()), (last, last), "{network}");
            }
        }
    }
}

/// How the runs of the test above end when the servers break one rule.
fn violations(rule: &str, changes: &str) -> Vec<String> {
    let runs = networks().map(|(network, _)| try_run(&format!("{CALM_END} {network} {changes} protocol.raft.broken={rule}")));
    runs.filter_map(|(result, _)| result.err()).map(|error| error.message()).collect()
}

#[test]
fn the_checker_finds_every_broken_rule() {
    // a server has to start again while the election in which it voted goes on
    let quick = "control.crashes.share=1 control.crashes.step=40 control.crashes.maxtime=5";
    // figure 8 of the paper needs leaders that crash before all their entries are sent
    let short = "protocol.raft.batch=1 control.crash.step=400 control.crash.maxtime=1000 control.clients.step=20";
    for (rule, changes, expected) in [
        ("vote", "", &["election safety"][..]),
        ("storage", quick, &["election safety"]),
        ("restriction", "", &["leader completeness", "state machine safety"]),
        ("consistency", "", &["log matching", "state machine safety"]),
        ("own_term", short, &["leader completeness", "state machine safety"]),
    ] {
        assert!(changes.is_empty() || violations("", changes).is_empty(), "{changes}");
        let found = violations(rule, changes);
        println!("{rule}: {} of 108 runs", found.len());
        assert!(!found.is_empty(), "{rule}");
        for message in &found {
            assert!(expected.iter().any(|property| message.contains(property)), "{rule}: {message}");
        }
    }
}

/// Logs, timers and the history of the checker do not grow with time.
#[test]
fn memory_does_not_grow() {
    let (result, sim) = try_run("simulation.endtime=7200000 network.size=25 control.crash.step=20000 control.isolate.step=31000");
    result.unwrap();
    let raft = raft(&sim);
    for cluster in raft.protocol().clusters() {
        assert!(cluster.record().committed > 50_000);
        for &node in &cluster.members {
            let log = &raft.node(node).log;
            assert!(log.last() - log.base() < 2_000, "{} {}", log.base(), log.last());
        }
        assert!(cluster.record().check.as_ref().unwrap().size() < 10_000);
    }
}
