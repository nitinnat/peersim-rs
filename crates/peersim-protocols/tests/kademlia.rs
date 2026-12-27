//! Kademlia against published results:
//!
//! - Maymounkov and Mazières, "Kademlia: A Peer-to-peer Information System Based on the XOR
//!   Metric", IPTPS 2002.
//! - Stutzbach and Rejaie, "Improving Lookup Performance over a Widely-Deployed DHT", INFOCOM
//!   2006 (technical report CIS-TR-2005-005): a formula for the hops, and measurements in Kad.
//! - Falkner, Piatek, John, Krishnamurthy and Anderson, "Profiling a Million User DHT", IMC 2007:
//!   stale contacts and timeouts in Azureus.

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

fn try_run(file: &str, changes: &str, compat: bool, reuse_slots: bool) -> SimResult<Ended> {
    let mut args = vec![format!("{}/configs/{file}", env!("CARGO_MANIFEST_DIR"))];
    args.extend(changes.split_whitespace().map(String::from));
    let properties = Properties::from_args(&args, compat).unwrap().properties;
    let mut registry = Registry::new();
    Library::register(&mut registry);
    assert!(registry.reuse_slots);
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

/// The numbers in the last line of an observer that had something to measure.
fn last(output: &str, control: &str) -> Vec<f64> {
    let line = output.lines().rfind(|line| line.starts_with(control) && !line.contains("NaN")).unwrap();
    line.split(' ').skip(1).map(|value| value.parse().unwrap()).collect()
}

#[derive(Debug)]
struct Lookups {
    ended: f64,
    given_up: f64,
    success: f64,
    hops: f64,
    max_hops: f64,
    latency: f64,
    requests: f64,
    timeouts: f64,
}

fn lookups(output: &str) -> Lookups {
    let all = last(output, "control.lookups");
    let [_, ended, given_up, success, hops, max_hops, latency, median, p95, requests, timeouts] = all[..] else {
        panic!("{all:?}");
    };
    assert!(median <= p95);
    Lookups { ended, given_up, success, hops, max_hops, latency, requests, timeouts }
}

/// 10,000 lookups in a network without churn or loss, one request at a time.
fn stable(size: u32, k: i32, b: i32) -> Lookups {
    let changes = "protocol.dht.alpha=1 simulation.endtime=110000 control.load.until=100000 \
                   control.lookups.from=109999";
    let output = run("kademlia.txt", &format!("{changes} network.size={size} protocol.dht.k={k} protocol.dht.b={b}"));
    let result = lookups(&output);
    assert_eq!((result.ended, result.given_up), (10_000.0, 0.0));
    result
}

/// Stutzbach and Rejaie, equation 4: the bits by which a hop gets closer in a bucket with `k`
/// contacts, on top of the `b` that the bucket is chosen by. They count whole digits.
fn extra_bits(b: i32, k: i32) -> f64 {
    let at_least = |digits: i32| 1.0 - (1.0 - 0.5f64.powi(b * digits)).powi(k);
    f64::from(b) * (1..60).map(at_least).sum::<f64>()
}

#[test]
fn the_formula_gives_the_published_values() {
    // section III-A: 1, about log2(k) + 0.3327, 5.7 bits per hop for k = 20, and 4.27 for Pastry
    assert!((extra_bits(1, 1) - 1.0).abs() < 1e-9);
    assert!((extra_bits(1, 1024) - 10.3327).abs() < 0.001);
    assert!((1.0 + extra_bits(1, 20) - 5.7).abs() < 0.05);
    assert!((4.0 + extra_bits(4, 1) - 4.27).abs() < 0.005);
}

/// The paper has log2(n) / b plus a small constant as the most hops. On average they are
/// log2(n) / (b + extra_bits(b, k)).
#[test]
fn hops_grow_with_the_network_as_published() {
    for (k, b) in [(1, 1), (2, 1), (8, 1), (20, 1), (1, 2), (1, 4)] {
        let (small, large) = (stable(1 << 10, k, b), stable(1 << 14, k, b));
        assert_eq!((small.success, large.success), (1.0, 1.0));
        assert_eq!((small.timeouts, large.timeouts), (0.0, 0.0));
        let most = |bits: f64| bits / f64::from(b) + 3.0;
        assert!(small.max_hops <= most(10.0) && large.max_hops <= most(14.0), "k {k}, b {b}: {small:?} {large:?}");
        let bits = f64::from(b) + extra_bits(b, k);
        let expected = 4.0 / bits;
        let grown = large.hops - small.hops;
        assert!((grown / expected - 1.0).abs() < 0.08, "k {k}, b {b}: {grown} hops more, not {expected}");
        let expected = 14.0 / bits;
        assert!((large.hops - expected).abs() < 0.4, "k {k}, b {b}: {} hops, not {expected}", large.hops);
    }
}

/// Lookups with 5% of the nodes replaced every minute and no lost messages.
fn churn(changes: &str) -> (Lookups, Vec<f64>) {
    let output = run(
        "kademlia_churn.txt",
        &format!("protocol.net.drop=0 control.churn.add=0.05 control.load.count=3 control.lookups.step=2400000 {changes}"),
    );
    (lookups(&output), last(&output, "control.tables"))
}

/// Stutzbach and Rejaie, section IV: with stale contacts, 3 parallel requests are far faster than
/// 1, more gain little, and the cost rises. Hops drop slightly.
#[test]
fn parallel_requests_hide_timeouts() {
    let [one, three, five] = [1, 3, 5].map(|alpha| churn(&format!("protocol.dht.alpha={alpha}")).0);
    for result in [&one, &three, &five] {
        assert!(result.success > 0.98 && result.timeouts > 5.0, "{result:?}");
    }
    assert!(three.latency < 0.6 * one.latency, "{one:?} {three:?}");
    assert!(five.latency < three.latency, "{three:?} {five:?}");
    assert!(one.latency - three.latency > 3.0 * (three.latency - five.latency), "{one:?} {three:?} {five:?}");
    assert!(three.hops < one.hops && three.hops > 0.8 * one.hops, "{one:?} {three:?}");
    assert!(one.requests < five.requests);
}

/// The paper chooses k so that k nodes are unlikely to fail within a refresh interval, and so
/// lookups fail only with small buckets.
#[test]
fn larger_buckets_survive_churn() {
    let [two, five, twenty] = [2, 5, 20].map(|k| churn(&format!("protocol.dht.k={k}")).0);
    assert!(two.success < 0.8, "{two:?}");
    assert!((0.8..1.0).contains(&five.success), "{five:?}");
    assert!(twenty.success > 0.99, "{twenty:?}");
    assert!(two.hops > five.hops && five.hops > twenty.hops, "{two:?} {five:?} {twenty:?}");
}

/// Falkner et al., sections 3 and 4: churn makes contacts stale, and waiting for them is what
/// makes lookups slow.
#[test]
fn churn_costs_time_and_not_success() {
    let [none, some, much] = [0.0, 0.01, 0.05].map(|share| churn(&format!("control.churn.add={share}")));
    let up = |(_, tables): &(Lookups, Vec<f64>)| tables[3];
    assert_eq!((none.0.timeouts, up(&none)), (0.0, 1.0));
    assert!(up(&some) < 0.95 && up(&much) < up(&some) - 0.1, "{some:?} {much:?}");
    assert!(none.0.latency < some.0.latency && 1.5 * some.0.latency < much.0.latency, "{none:?} {some:?} {much:?}");
    assert!(much.0.success > 0.98, "{much:?}");
}

/// Reaching the closest node takes a request to it and its answer, and neither is sent again.
#[test]
fn loss_of_messages() {
    let run = |changes| lookups(&run("kademlia_churn.txt", &format!("control.churn.add=0 {changes}")));
    let one = run("protocol.net.drop=0.2 control.load.count=5 control.lookups.step=2400000");
    assert!((one.success - 0.64).abs() < 0.06, "{one:?}");
    let many = run("protocol.net.drop=0.2 control.load.count=5 control.lookups.step=2400000 control.load.replicas=10");
    assert!(many.success > 0.99, "{many:?}");
}

/// The buckets are as full as those of `KademliaInit`, but with nodes that are closer to each
/// other. Salah, Roos and Strufe, "A Lightweight Approach for Improving the Lookup Performance in
/// Kademlia-type Systems" (2014), show that lookups then take more hops.
#[test]
fn joining_builds_the_tables_of_a_stable_network() {
    let output = run("kademlia_churn.txt", "protocol.net.drop=0 control.churn.add=0");
    let tables = last(&output, "control.tables");
    assert!(tables[3] == 1.0 && tables[4] > 0.99, "{tables:?}");
    let joined = lookups(&output);
    assert_eq!(joined.success, 1.0);
    let changes = "network.size=1000 control.lookups.from=59999 control.tables=KademliaTables \
                   control.tables.protocol=dht control.tables.step=60000";
    for b in [1, 2, 3, 5] {
        let output = run("kademlia.txt", &format!("{changes} protocol.dht.b={b}"));
        assert_eq!(last(&output, "control.tables")[3..], [1.0, 1.0]);
        let stable = lookups(&output);
        assert_eq!(stable.success, 1.0);
        assert!(b > 1 || (0.1..0.6).contains(&(joined.hops - stable.hops)), "{stable:?} {joined:?}");
    }
}

#[test]
fn time_windows_give_the_same_statistics() {
    let changes = "control.load.count=5 control.lookups.step=2400000";
    let normal = run("kademlia_churn.txt", changes);
    let windows = run("kademlia_churn.txt", &format!("{changes} simulation.threads=1"));
    assert_ne!(normal, windows);
    let (a, b) = (lookups(&normal), lookups(&windows));
    assert!(a.ended > 11_000.0 && b.ended > 11_000.0);
    assert!((a.success - b.success).abs() < 0.01, "{a:?} {b:?}");
    for (a, b) in [(a.hops, b.hops), (a.latency, b.latency), (a.requests, b.requests)] {
        assert!((a / b - 1.0).abs() < 0.04, "{a} {b}");
    }
}

#[test]
fn the_seed_fixes_the_run() {
    for engine in ["", "simulation.threads=1"] {
        let changes = format!("network.size=300 control.churn.add=0.05 {engine}");
        let first = run("kademlia_churn.txt", &changes);
        assert_eq!(first, run("kademlia_churn.txt", &changes));
        assert_eq!(first, try_run("kademlia_churn.txt", &changes, false, false).unwrap().output);
        assert_ne!(first, run("kademlia_churn.txt", &format!("{changes} random.seed=43")));
    }
    let compat = try_run("kademlia.txt", "network.size=300", true, true).unwrap().output;
    assert_eq!(compat, run("kademlia.txt", "network.size=300"));
}

#[test]
fn dead_nodes_do_not_stay_in_memory() {
    let changes = "network.size=200 control.churn.add=0.05 simulation.endtime=60000000 control.load.step=60000";
    let ended = try_run("kademlia_churn.txt", changes, false, true).unwrap();
    let slots = ended.sim.network.slots();
    // almost 10,000 nodes have joined
    assert!(slots < 2_500, "{slots}");
}

/// A node that finds none of its contacts tries again.
#[test]
fn nodes_join_in_spite_of_heavy_loss() {
    let changes = "network.size=300 protocol.net.drop=0.6 control.churn.add=0";
    let lossy = run("kademlia_churn.txt", changes);
    assert!(last(&lossy, "control.tables")[4] > 0.5, "{lossy}");
}

/// Every lost message drops a contact, and a bucket of a small network has no replacements.
#[test]
fn small_networks_survive_loss() {
    for size in [2, 3, 5] {
        for seed in 1..=8 {
            let changes = format!(
                "network.size={size} random.seed={seed} protocol.net.drop=0.2 control.churn.add=0 \
                 control.load.replicas=10"
            );
            let output = run("kademlia_churn.txt", &changes);
            let result = lookups(&output);
            assert!(result.success > 0.5, "{size} nodes, seed {seed}: {output}");
        }
    }
}

/// Half of the nodes is down in the middle of the joins, and later nodes come and go all the time.
#[test]
fn nodes_that_were_down_go_on() {
    let changes = "network.size=500 control.churn.add=0 control.crash=MassCrash control.crash.at=300000 \
                   control.crash.fraction=0.5 control.crash.downtime=200000 control.outages=RandomOutages \
                   control.outages.from=900500 control.outages.step=1000 control.outages.uptime=300000 \
                   control.outages.downtime=30000 control.outages.until=3400000 control.load.until=3500000 \
                   control.lookups.from=3599999 control.lookups.step=1";
    for engine in ["", "simulation.threads=1"] {
        let output = run("kademlia_churn.txt", &format!("{changes} {engine}"));
        let lookups = lookups(&output);
        // every second one from 600 to 3500
        assert_eq!(lookups.ended + lookups.given_up, 2_900.0);
        assert!(lookups.given_up > 0.0 && lookups.success > 0.97, "{lookups:?}");
        let [_, nodes, _, live, filled] = last(&output, "control.tables")[..] else { panic!() };
        assert_eq!(nodes, 500.0);
        assert!(live > 0.99 && filled > 0.8, "{live} {filled}");
    }
}

#[test]
fn wrong_parameters_are_named() {
    for (parameter, value) in [
        ("protocol.dht.k", "0"),
        ("protocol.dht.alpha", "0"),
        ("protocol.dht.b", "9"),
        ("protocol.dht.stale", "0"),
        ("protocol.dht.cache", "-1"),
        ("protocol.dht.timeout", "0"),
        ("protocol.dht.refresh", "0"),
        ("init.join.within", "0"),
        ("control.churn.init.0.contacts", "0"),
        ("control.load.replicas", "0"),
    ] {
        let error = try_run("kademlia_churn.txt", &format!("{parameter}={value}"), false, true).err().unwrap();
        assert!(error.message().contains(parameter), "{}", error.message());
    }
}

#[test]
fn observers_report_what_they_print() {
    let file = format!("{}/configs/kademlia_churn.txt", env!("CARGO_MANIFEST_DIR"));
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
    assert_eq!(columns("control.tables"), ["nodes", "contacts", "live", "filled"]);
    assert_eq!(columns("control.lookups")[..5], ["lookups", "given_up", "success", "hops", "max_hops"]);
}
