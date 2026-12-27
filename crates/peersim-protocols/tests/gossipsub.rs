//! GossipSub against published results:
//!
//! - Vyzovitis, Napora, McCormick, Dias and Psaras, "GossipSub: Attack-Resilient Message
//!   Propagation in the Filecoin and ETH2.0 Networks", 2020, arXiv:2007.02754, called "the paper"
//!   here. `configs/gossipsub.txt` has its settings.
//! - The libp2p specifications gossipsub v1.0 and v1.1.
//! - The analysis of duplicates in a mesh of degree k on ethresear.ch (topic 19921): between
//!   (k - 2) / 2 and k - 2 per node, the latter if no link is spared.

use peersim_core::cli::Components;
use peersim_core::*;
use peersim_protocols::Library;
use std::cell::RefCell;
use std::rc::Rc;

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

/// Sets the first tenth of the nodes down, or up again.
struct Outage;

impl<R: SimRng> Control<R> for Outage {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for i in 0..sim.network.size() / 10 {
            let node = sim.network.get(i);
            sim.network.set_up(node, !sim.network.is_up(node))?;
        }
        Ok(false)
    }
}

fn try_run(file: &str, changes: &str, compat: bool, reuse_slots: bool) -> SimResult<Ended> {
    let mut args = vec![format!("{}/configs/{file}", env!("CARGO_MANIFEST_DIR"))];
    args.extend(changes.split_whitespace().map(String::from));
    let properties = Properties::from_args(&args, compat).unwrap().properties;
    let mut registry = Registry::new();
    Library::register(&mut registry);
    registry.control("test.Outage", |_, _| Ok(Box::new(Outage)));
    registry.reuse_slots = reuse_slots;
    let buffer = Buffer::default();
    let mut sim = Sim::untraced(Config::new(properties).unwrap(), registry, Box::new(buffer.clone()));
    engine::run(&mut sim)?;
    sim.finish().unwrap();
    let output = String::from_utf8(buffer.0.take()).unwrap();
    Ok(Ended { output, sim })
}

fn run(file: &str, changes: &str) -> String {
    try_run(file, changes, false, true).unwrap().output
}

/// The numbers in the last line of an observer that had something to count, without the time.
fn last<const N: usize>(output: &str, control: &str) -> [f64; N] {
    let counted = |line: &&str| line.starts_with(control) && line.split(' ').nth(2) != Some("0");
    let line = output.lines().rfind(counted).unwrap();
    let values: Vec<_> = line.split(' ').skip(2).map(|value| value.parse().unwrap()).collect();
    values.try_into().unwrap()
}

#[derive(Debug)]
struct Measured {
    messages: f64,
    delivery: f64,
    complete: f64,
    hops: f64,
    latency: f64,
    p99: f64,
    max_latency: f64,
    duplicates: f64,
    pulled: f64,
    ihaves: f64,
    iwants: f64,
    connections: f64,
    degree: f64,
    min_degree: f64,
    max_degree: f64,
    mutual: f64,
}

fn measured(output: &str) -> Measured {
    let [messages, delivery, complete, hops, _, latency, _, p99, max_latency, duplicates, pulled, _, _, ihaves, iwants] =
        last(output, "control.messages");
    let [_, connections, degree, min_degree, max_degree, mutual] = last(output, "control.mesh");
    Measured {
        messages,
        delivery,
        complete,
        hops,
        latency,
        p99,
        max_latency,
        duplicates,
        pulled,
        ihaves,
        iwants,
        connections,
        degree,
        min_degree,
        max_degree,
        mutual,
    }
}

/// All messages of a run without churn, published from 10 to 50 seconds.
fn stable(changes: &str) -> Measured {
    let observe = "control.load.until=50000 control.messages.from=59999 control.mesh.from=59999";
    let result = measured(&run("gossipsub.txt", &format!("{observe} {changes}")));
    assert!(result.messages >= 40.0, "{result:?}");
    result
}

fn degree(d: u32) -> String {
    let (low, high) = (d - d / 4, d + d / 2);
    format!("protocol.pubsub.d={d} protocol.pubsub.d_low={low} protocol.pubsub.d_high={high}")
}

const LOSS: &str = "protocol.lossy=UnreliableTransport protocol.lossy.transport=net protocol.pubsub.transport=lossy \
                    protocol.lossy.drop";
const NO_FLOOD_PUBLISH: &str = "protocol.pubsub.flood_publish=false";

/// The paper, tables 3 and 4: D of 4, 8, 16 and 32 give 100k, 227k, 480k and 995k duplicates, a
/// p99 latency of 175, 139, 117 and 113 ms and a maximum of 245, 185, 161 and 160 ms. No message
/// was lost in any test.
#[test]
fn a_larger_mesh_costs_duplicates_and_saves_time_as_published() {
    let results = [4, 8, 16, 32].map(|d| (d, stable(&degree(d))));
    for (d, result) in &results {
        assert_eq!((result.delivery, result.complete, result.mutual), (1.0, 1.0, 1.0));
        let bounds = [d - d / 4, d + d / 2].map(f64::from);
        assert!(result.min_degree >= bounds[0] && result.max_degree <= bounds[1], "{result:?}");
        assert!(result.latency < result.p99 && result.p99 <= result.max_latency, "{result:?}");
        assert!(result.max_latency < 250.0, "{result:?}");
    }
    let [four, eight, sixteen, thirty_two] = results.map(|(_, result)| result);
    for (result, published) in [(&four, 100.0), (&sixteen, 480.0), (&thirty_two, 995.0)] {
        let ratio = result.duplicates / eight.duplicates;
        assert!((ratio / (published / 227.0) - 1.0).abs() < 0.3, "{ratio}, not {}", published / 227.0);
    }
    let saved = |from: &Measured, to: &Measured| from.p99 - to.p99;
    let steps = [saved(&four, &eight), saved(&eight, &sixteen), saved(&sixteen, &thirty_two)];
    assert!(steps[0] > steps[1] && steps[1] > steps[2] && steps[2] > 0.0, "{steps:?}");
}

/// A node sends a new message on all its links but the one it came on, so a node gets `k - 2`
/// copies too many with `k` links. The publisher's flood and pulled messages add a few.
#[test]
fn duplicates_follow_from_the_degree() {
    for d in [4, 8, 16] {
        let result = stable(&format!("{NO_FLOOD_PUBLISH} {}", degree(d)));
        let expected = result.degree - 2.0;
        assert!((result.duplicates - expected).abs() < 0.08, "{} instead of {expected}", result.duplicates);
    }
    let flooding = stable("protocol.pubsub=FloodSub");
    assert_eq!((flooding.delivery, flooding.degree, flooding.ihaves), (1.0, 0.0, 0.0));
    assert!((flooding.duplicates - (flooding.connections - 2.0)).abs() < 0.08, "{flooding:?}");
}

/// The specification: flooding takes the shortest ways and a flood of copies, and publishing to
/// all connections is faster than to the mesh.
#[test]
fn flooding_is_faster_and_costs_more() {
    let [flooding, v1_1, mesh_only] =
        ["protocol.pubsub=FloodSub", "", NO_FLOOD_PUBLISH].map(stable);
    assert!(flooding.latency < 0.7 * v1_1.latency && v1_1.latency < 0.9 * mesh_only.latency);
    assert!(flooding.p99 < v1_1.p99 && v1_1.p99 < mesh_only.p99);
    assert!(flooding.duplicates > 5.0 * v1_1.duplicates, "{flooding:?} {v1_1:?}");
}

/// In a random graph the mean distance grows with ln(n) / ln(b), where b is the mean number of
/// further links of a node at the end of a link.
#[test]
fn hops_grow_with_the_logarithm_of_the_network() {
    let changes = format!("{NO_FLOOD_PUBLISH} protocol.net.mindelay=20 protocol.net.maxdelay=20 control.load.step=1000");
    let [small, large] = [1_000, 8_000].map(|size| stable(&format!("{changes} network.size={size}")));
    for result in [&small, &large] {
        assert!((result.latency - 20.0 * result.hops).abs() < 1.0, "{result:?}");
    }
    let expected = 8f64.ln() / (large.degree - 1.0).ln();
    let grown = large.hops - small.hops;
    assert!((grown / expected - 1.0).abs() < 0.1, "{grown} hops more, not {expected}");
}

/// The specification: with a gossip factor of 0.25 and three rounds, a node hears of a message
/// from a certain neighbor with the probability 1 - 0.75^3 = 0.578. In a star the pruned nodes
/// have only the center. Peer exchange lets them build a mesh "from a small set of nodes".
#[test]
fn a_star_needs_peer_exchange() {
    let star = format!("init.a=WireStar {NO_FLOOD_PUBLISH}");
    let without = stable(&star);
    assert!((without.delivery - 0.578).abs() < 0.02, "{without:?}");
    assert!(without.pulled > 0.95, "{without:?}");
    let with = stable(&format!("{star} protocol.pubsub.px=16"));
    assert_eq!((with.delivery, with.complete), (1.0, 1.0));
    assert!(with.degree > 6.0 && with.connections < 20.0, "{with:?}");
}

/// Without a mesh a message waits for a heartbeat at every hop.
#[test]
fn gossip_alone_delivers_slowly() {
    let result = stable(&format!(
        "{NO_FLOOD_PUBLISH} protocol.pubsub.d=1 protocol.pubsub.d_low=0 protocol.pubsub.d_lazy=8"
    ));
    assert_eq!((result.degree, result.pulled, result.complete), (0.0, 1.0, 1.0));
    assert!(result.latency > 1_000.0 && result.duplicates < 0.5, "{result:?}");
}

/// `d_lazy` nodes hear of recent messages in every heartbeat, or a quarter of the connections
/// outside the mesh.
#[test]
fn control_messages_are_as_specified() {
    for (d_lazy, expected) in [(12, 12.0), (8, 8.1), (0, 7.3)] {
        let output = run("gossipsub.txt", &format!("protocol.pubsub.d_lazy={d_lazy}"));
        let result = measured(&output);
        assert!((result.ihaves - expected).abs() < 0.3, "{d_lazy}: {result:?}");
        assert!(result.iwants < 0.2, "{result:?}");
        // the mesh does not change once it is built
        let [.., grafts, prunes, _, _] = last::<15>(&output, "control.messages");
        assert_eq!((grafts, prunes), (0.0, 0.0));
    }
}

/// The specification has gossip to "rectify downstream message loss".
#[test]
fn gossip_repairs_loss() {
    let lossy = |drop: f64, changes: &str| stable(&format!("{LOSS}={drop} {changes}"));
    let gentle = lossy(0.05, "");
    assert_eq!((gentle.delivery, gentle.complete), (1.0, 1.0));
    assert!(gentle.p99 < 1.2 * stable("").p99);
    let heavy = lossy(0.4, "");
    let push_only = lossy(0.4, "protocol.pubsub.mcache_gossip=0");
    assert!(push_only.complete < 0.6 && push_only.delivery > 0.99, "{push_only:?}");
    assert!(heavy.complete > 0.95 && heavy.pulled > 0.0, "{heavy:?}");
    // what gossip repairs is late by at least part of a heartbeat
    assert!(heavy.max_latency > 1_000.0 && push_only.max_latency < 500.0, "{heavy:?} {push_only:?}");
    assert!(heavy.mutual < 0.9);
}

fn churn(share: f64, changes: &str) -> Measured {
    let observe = "simulation.endtime=1800000 control.messages.from=1799999 control.mesh.from=1799999";
    let result = measured(&run("gossipsub_churn.txt", &format!("{observe} control.churn.add={share} {changes}")));
    assert!(result.messages > 1_600.0);
    result
}

/// The specification has the heartbeat to keep the mesh in shape "as peers come and go", and the
/// paper saw no message lost in any test. Without gossip, the time until links to dead nodes are
/// replaced shows.
#[test]
fn delivery_under_churn() {
    for share in [0.0, 0.01, 0.1] {
        let result = churn(share, "");
        assert!(result.delivery > 0.9999 && result.complete > 0.99, "{share}: {result:?}");
        assert!(result.p99 < 350.0, "{share}: {result:?}");
    }
    let [with, without] = ["", "protocol.pubsub.mcache_gossip=0 protocol.pubsub.flood_publish=false"]
        .map(|changes| churn(0.5, changes));
    assert!(with.delivery > 0.9995 && with.complete > 0.95, "{with:?}");
    assert!(without.complete < 0.95 && without.delivery < with.delivery, "{without:?}");
}

/// Nodes that leave after the deadline still count as missed, whenever the observer runs.
#[test]
fn leaving_late_does_not_hide_a_miss() {
    let changes = format!(
        "protocol.net.drop=0.4 protocol.pubsub.mcache_gossip=0 {NO_FLOOD_PUBLISH} control.load.until=300000 \
         control.load.step=20000 control.load.count=20 simulation.endtime=600000 control.churn.add=-900 \
         control.churn.from=315000 control.churn.until=315001 control.mesh.from=500000"
    );
    let [before, after] = [314_000, 500_000]
        .map(|from| measured(&run("gossipsub_churn.txt", &format!("{changes} control.messages.from={from}"))));
    assert!(before.delivery < 0.99, "{before:?}");
    assert_eq!((before.messages, before.delivery), (after.messages, after.delivery));
}

/// Publishers outside the topic, with a fanout in v1.0, and subscriptions that change.
#[test]
fn nodes_that_are_not_subscribed() {
    let half = "init.b.subscribers=0.5";
    for changes in [
        "control.load.publishers=10",
        "control.load.publishers=10 protocol.pubsub.flood_publish=false",
        "control.load.publishers=10 protocol.pubsub.flood_publish=false protocol.pubsub.fanout_ttl=1",
        "protocol.pubsub=FloodSub",
        "control.switch=GossipSubSwitch control.switch.protocol=pubsub control.switch.step=100",
        "control.switch=GossipSubSwitch control.switch.protocol=pubsub control.switch.step=100 protocol.pubsub.backoff=0",
        "control.switch=GossipSubSwitch control.switch.protocol=pubsub control.switch.step=100 protocol.pubsub=FloodSub",
    ] {
        let result = stable(&format!("{half} {changes}"));
        assert!(result.delivery > 0.9999 && result.complete > 0.98, "{changes}: {result:?}");
        assert!(result.mutual.is_nan() || result.mutual > 0.995, "{changes}: {result:?}");
    }
}

/// A node that was down for longer than a heartbeat joins again when a message reaches it. The
/// outage has a name before that of the workload, or it can strike between a node's choice as
/// the publisher and its publishing.
#[test]
fn nodes_that_were_down_come_back() {
    for length in [300, 3_000] {
        for engine in ["", "simulation.threads=1"] {
            let outage = format!(
                "control.blackout=test.Outage control.blackout.from=15000 control.blackout.step={length} \
                 control.blackout.until={} protocol.pubsub.detect=10000 {engine}",
                15_001 + length
            );
            let during = stable(&format!("{outage} control.load.until={}", 15_000 + length));
            assert!(during.delivery > 0.999, "{length}: {during:?}");
            let after = stable(&format!("{outage} control.load.from=20000 control.load.publishers=1000"));
            assert_eq!((after.delivery, after.complete), (1.0, 1.0), "{length}: {after:?}");
            assert!(after.min_degree >= 6.0, "{length}: {after:?}");
        }
    }
}

#[test]
fn time_windows_give_the_same_statistics() {
    let changes = "simulation.endtime=1200000 control.messages.from=1199999 control.mesh.from=1199999";
    let normal = run("gossipsub_churn.txt", changes);
    let windows = run("gossipsub_churn.txt", &format!("{changes} simulation.threads=1"));
    assert_ne!(normal, windows);
    let (a, b) = (measured(&normal), measured(&windows));
    assert_eq!((a.messages, a.delivery), (b.messages, b.delivery));
    for (a, b) in [
        (a.hops, b.hops),
        (a.latency, b.latency),
        (a.p99, b.p99),
        (a.duplicates, b.duplicates),
        (a.ihaves, b.ihaves),
        (a.degree, b.degree),
    ] {
        assert!((a / b - 1.0).abs() < 0.05, "{a} {b}");
    }
}

#[test]
fn the_seed_fixes_the_run() {
    for engine in ["", "simulation.threads=1"] {
        let changes = format!("network.size=200 simulation.endtime=900000 control.churn.add=0.1 {engine}");
        let first = run("gossipsub_churn.txt", &changes);
        assert_eq!(first, run("gossipsub_churn.txt", &changes));
        assert_eq!(first, try_run("gossipsub_churn.txt", &changes, false, false).unwrap().output);
        assert_ne!(first, run("gossipsub_churn.txt", &format!("{changes} random.seed=43")));
    }
    let compat = try_run("gossipsub.txt", "network.size=200", true, true).unwrap().output;
    assert_eq!(compat, run("gossipsub.txt", "network.size=200"));
}

#[test]
fn dead_nodes_do_not_stay_in_memory() {
    for protocol in ["GossipSub", "FloodSub"] {
        let changes = format!(
            "network.size=200 control.churn.add=0.05 simulation.endtime=60000000 control.load.step=60000 \
             protocol.pubsub={protocol}"
        );
        let ended = try_run("gossipsub_churn.txt", &changes, false, true).unwrap();
        let slots = ended.sim.network.slots();
        // almost 10,000 nodes have joined
        assert!(slots < 2_500, "{protocol}: {slots}");
    }
}

#[test]
fn small_networks() {
    for size in [1, 2, 3, 5, 10] {
        for changes in ["control.churn.add=0", "control.churn.add=0.3", "control.churn.add=0 protocol.net.drop=0.3"] {
            for engine in ["", "simulation.threads=1", "protocol.pubsub=FloodSub"] {
                let output = run("gossipsub_churn.txt", &format!("network.size={size} {changes} {engine}"));
                let result = measured(&output);
                assert!(result.messages > 500.0, "{size} nodes, {changes}: {output}");
                let enough = if changes.contains("drop") { 0.6 } else { 0.95 };
                assert!(size == 1 || result.delivery > enough, "{size} nodes, {changes}: {output}");
            }
        }
    }
}

/// `DynamicNetwork` can also only take nodes away.
/// Nodes remember messages by time and not by number, so no load makes them forget one.
#[test]
fn any_number_of_messages_can_be_under_way() {
    for protocol in ["GossipSub", "FloodSub"] {
        let burst = "control.load.count=3000 control.load.step=100000";
        let output = run("gossipsub.txt", &format!("protocol.pubsub={protocol} network.size=100 simulation.endtime=30000 {burst}"));
        let [messages, delivery, complete, ..]: [f64; 15] = last(&output, "control.messages");
        assert_eq!((messages, delivery, complete), (3000.0, 1.0, 1.0), "{protocol}");
    }
}

#[test]
fn a_network_can_shrink_to_nothing() {
    let changes = "network.size=50 control.churn.add=-1 control.churn.substitute=false control.churn.minsize=0";
    let output = run("gossipsub_churn.txt", &format!("{changes} control.churn.step=10000"));
    assert!(output.contains("control.messages"));
}

/// Their neighbors have dropped them, so no message tells them to join again.
#[test]
fn nodes_that_were_down_for_long_join_again() {
    let changes = "network.size=300 control.churn.add=0 control.crash=MassCrash control.crash.at=30000 \
                   control.crash.fraction=0.5 control.crash.downtime=600000 control.messages.from=1800000";
    for engine in ["", "simulation.threads=1"] {
        let output = run("gossipsub_churn.txt", &format!("{changes} {engine}"));
        let measured = measured(&output);
        assert!(measured.min_degree >= 3.0 && measured.delivery > 0.9999, "{measured:?}");
    }
}

#[test]
fn wrong_parameters_are_named() {
    for (parameter, value) in [
        ("protocol.pubsub.heartbeat", "0"),
        ("protocol.pubsub.d", "0"),
        ("protocol.pubsub.d_low", "7"),
        ("protocol.pubsub.d_high", "5"),
        ("protocol.pubsub.d_lazy", "-1"),
        ("protocol.pubsub.gossip_factor", "1.5"),
        ("protocol.pubsub.mcache_len", "0"),
        ("protocol.pubsub.mcache_gossip", "6"),
        ("protocol.pubsub.seen_ttl", "4999"),
        ("protocol.pubsub.flood_publish=false protocol.pubsub.fanout_ttl", "0"),
        ("protocol.pubsub.backoff", "-1"),
        ("protocol.pubsub.px", "-1"),
        ("protocol.pubsub.detect", "-1"),
        ("protocol.pubsub.deadline", "0"),
        ("init.b.within", "0"),
        ("init.b.subscribers", "2"),
        ("control.churn.init.1.subscribers", "-1"),
        ("control.load.publishers", "0"),
    ] {
        let error = try_run("gossipsub_churn.txt", &format!("{parameter}={value}"), false, true).err().unwrap();
        let parameter = parameter.split(' ').next_back().unwrap();
        assert!(error.message().contains(parameter), "{}", error.message());
    }
}

#[test]
fn observers_report_what_they_print() {
    let file = format!("{}/configs/gossipsub_churn.txt", env!("CARGO_MANIFEST_DIR"));
    let args = [file, "network.size=100".into()];
    let outcome = results::run::<Library>(Properties::from_args(&args, false).unwrap().properties);
    outcome.result.unwrap();
    let printed: Vec<_> = outcome.stdout.lines().filter(|line| line.starts_with("control.")).collect();
    let line = |row: &Row| {
        let values: String = row.values.iter().map(|(_, value)| format!(" {value}")).collect();
        format!("{}: {}{values}", row.control, row.time)
    };
    assert_eq!(outcome.rows.iter().map(line).collect::<Vec<_>>(), printed);
    let columns = |control: &str| -> Vec<_> {
        let row = outcome.rows.iter().find(|row| row.control == control).unwrap();
        row.values.iter().map(|(name, _)| name.as_str()).collect()
    };
    assert_eq!(columns("control.mesh"), ["subscribers", "connections", "degree", "min_degree", "max_degree", "mutual"]);
    assert_eq!(columns("control.messages")[..5], ["messages", "delivery", "complete", "hops", "max_hops"]);
}
