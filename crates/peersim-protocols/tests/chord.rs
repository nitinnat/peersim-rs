//! Chord against published results:
//!
//! - Stoica, Morris, Karger, Kaashoek and Balakrishnan, "Chord: A Scalable Peer-to-peer Lookup
//!   Service for Internet Applications", SIGCOMM 2001.
//! - Stoica, Morris, Liben-Nowell, Karger, Kaashoek, Dabek and Balakrishnan, "Chord: A Scalable
//!   Peer-to-peer Lookup Protocol for Internet Applications", IEEE/ACM Transactions on
//!   Networking, 2003. Called ToN here.

use peersim_core::cli::Components;
use peersim_core::*;
use peersim_protocols::chord::{Chord, Outcome};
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

impl Ended {
    fn chord(&self) -> &Chord {
        let pid = self.sim.config.lookup_pid("dht").unwrap() as Pid;
        self.sim.protocols.column::<Local<Chord>>(pid).unwrap().protocol()
    }

    fn outcomes(&self) -> Vec<Outcome> {
        self.chord().results().ended.clone()
    }

    /// The IDs of the nodes in the order of the ring.
    fn ring(&self) -> Vec<u64> {
        let nodes = self.sim.network.nodes().iter();
        let mut keys: Vec<_> = nodes.map(|&node| self.chord().key(node, &self.sim.network)).collect();
        keys.sort_unstable();
        keys
    }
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

fn run(file: &str, changes: &str) -> Ended {
    try_run(file, changes, false, true).unwrap()
}

/// The numbers in the last line of an observer.
fn last(output: &str, control: &str) -> Vec<f64> {
    let line = output.lines().rfind(|line| line.starts_with(control)).unwrap();
    line.split(' ').skip(1).map(|value| value.parse().unwrap()).collect()
}

/// `joined`, `successor`, `predecessor`, `successors`, `fingers` and `live` of `ChordRing`.
fn ring(output: &str) -> [f64; 6] {
    last(output, "control.ring")[2..].try_into().unwrap()
}

fn mean(outcomes: &[Outcome], value: impl Fn(&Outcome) -> u32) -> f64 {
    outcomes.iter().map(|o| f64::from(value(o))).sum::<f64>() / outcomes.len() as f64
}

fn success(outcomes: &[Outcome]) -> f64 {
    mean(outcomes, |o| o.correct.into())
}

/// 10,000 lookups at a time when the share `failed` of the nodes has just failed, without
/// stabilization.
fn lookups(size: u32, successors: u32, failed: f64) -> Ended {
    let ended = run(
        "chord.txt",
        &format!(
            "network.size={size} protocol.dht.successors={successors} \
             control.fail=DynamicNetwork control.fail.add=-{failed} control.fail.at=0 \
             control.load.from=1 control.load.step=60000 control.load.count=10000 simulation.endtime=600000 \
             control.load.until=2"
        ),
    );
    assert_eq!((ended.outcomes().len(), ended.chord().results().given_up), (10_000, 0));
    ended
}

/// SIGCOMM figure 10 and ToN figure 10: the path length is about log2(n) / 2, and distributed as
/// the ones among log2(n) random bits.
#[test]
fn path_length_in_a_stable_ring() {
    for bits in [3, 6, 10, 12, 14] {
        let outcomes = lookups(1 << bits, 1, 0.0).outcomes();
        assert_eq!((success(&outcomes), mean(&outcomes, |o| o.timeouts)), (1.0, 0.0));
        let hops = mean(&outcomes, |o| o.hops);
        assert!((hops - f64::from(bits) / 2.0).abs() < 0.3, "{bits}: {hops}");
        assert!(outcomes.iter().all(|o| o.hops <= bits + 3));

        if bits >= 10 {
            let mut binomial = 0.5f64.powi(bits as i32);
            let mut difference = 0.0;
            for ones in 0..=bits {
                difference += (mean(&outcomes, |o| (o.hops == ones).into()) - binomial).abs() / 2.0;
                binomial *= f64::from(bits - ones) / f64::from(ones + 1);
            }
            assert!(difference < 0.08, "{bits}: {difference}");
        }
    }
}

/// ToN section V-D and table II.
#[test]
fn lookups_after_simultaneous_failures() {
    for (failed, path, timeouts) in
        [(0.0, 3.84, 0.0), (0.1, 4.03, 0.60), (0.2, 4.22, 1.17), (0.3, 4.44, 2.02), (0.4, 4.69, 3.23), (0.5, 5.09, 5.10)]
    {
        let outcomes = lookups(1_000, 20, failed).outcomes();
        assert!(success(&outcomes) > 0.999, "{failed}");
        let measured = (mean(&outcomes, |o| o.hops), mean(&outcomes, |o| o.timeouts));
        assert!((measured.0 / path - 1.0).abs() < 0.08, "{failed}: {measured:?}");
        // here also those of the request to the successor of the key
        let most = 1.1 * timeouts + failed / (1.0 - failed);
        assert!((0.8 * timeouts..=most).contains(&measured.1), "{failed}: {measured:?}");
    }
}

/// SIGCOMM figure 11: keys that are not copied to other nodes are lost with the share of the nodes
/// that fail, and no others.
#[test]
fn lost_keys_match_failed_nodes() {
    let before = lookups(10_000, 20, 0.0).ring();
    for failed in [0.05, 0.1, 0.2] {
        let ended = lookups(10_000, 20, failed);
        let lost = mean(&ended.outcomes(), |o| {
            let holder = before[before.partition_point(|&id| id < o.key) % before.len()];
            (o.found != Some(holder)).into()
        });
        assert!((lost - failed).abs() < 0.015, "{failed}: {lost}");
    }
}

/// ToN section IV-E.3: all r successors of a node fail with probability p^r. The predecessor of a
/// random key has a long gap after it more often than other nodes, so for it the probability is
/// p^r (1 + r (1 - p)). The lookup fails there, and may fail at another node on the path.
#[test]
fn short_successor_lists_break() {
    for (successors, failed) in [(1, 0.1), (1, 0.3), (3, 0.3), (3, 0.5), (5, 0.5)] {
        let missed = 1.0 - success(&lookups(10_000, successors, failed).outcomes());
        let lost = failed.powi(successors as i32) * (1.0 + f64::from(successors) * (1.0 - failed));
        assert!((0.9..2.0).contains(&(missed / lost)), "{successors} {failed}: {missed}, {lost}");
    }
}

/// About 1,000 nodes, of which `rate` leave with a word and as many join in a second.
fn churn(rate: f64) -> (Ended, Vec<Outcome>) {
    let ended = run(
        "chord.txt",
        &format!(
            "network.size=1000 protocol.dht.stabilize=30000 simulation.endtime=6000000 \
             control.churn=ChordChurn control.churn.protocol=dht control.churn.step=1000 \
             control.churn.joins={rate} control.churn.leaves={rate} \
             control.churn.init.0=ChordJoin control.churn.init.0.protocol=dht \
             control.load.count=4 control.load.step=1000 control.load.from=1000000 \
             control.ring=ChordRing control.ring.protocol=dht control.ring.step=1000000"
        ),
    );
    let outcomes = ended.outcomes();
    assert!(outcomes.len() > 19_900);
    (ended, outcomes)
}

/// ToN section V-E and table III. A round renews one finger here, and one of the fingers or
/// successors there. So a finger is renewed about three times as often, and the timeouts have to
/// be compared through the formula of that section.
#[test]
fn lookups_while_nodes_join_and_leave() {
    let mut timeouts = 0.0;
    for (rate, path, failures) in [(0.05, 3.90, 0.0), (0.2, 3.81, 0.0005), (0.4, 4.06, 0.0015)] {
        let (_, outcomes) = churn(rate);
        assert!(1.0 - success(&outcomes) <= failures + 0.001, "{rate}: {}", success(&outcomes));
        let hops = mean(&outcomes, |o| o.hops);
        assert!((hops / path - 1.0).abs() < 0.08, "{rate}: {hops}");

        // departures of a node, and lookups by which a finger is renewed or used
        let (nodes, entries) = (1_000.0, 1_000f64.log2());
        let departures = rate / nodes;
        let uses = hops / (30.0 * entries) + 4.0 * hops / (nodes * entries);
        let expected = hops * departures / (departures + uses);
        let measured = mean(&outcomes, |o| o.timeouts);
        // the paper measured 0.05 where the formula has 0.041, and 0.46 where it has 0.31
        assert!((1.0..2.0).contains(&(measured / expected)), "{rate}: {measured}, {expected}");
        assert!(measured > timeouts);
        timeouts = measured;
    }
}

/// SIGCOMM section 6.5: 500 nodes that fail without a word, a round of all fingers every 30
/// seconds, and lookups that fail at the first dead node. The paper estimates that k failures
/// between two rounds let 5 k / 500 of the lookups fail. Its figure 12 has about twice as many,
/// with an older version of the stabilization.
#[test]
fn lookups_that_meet_failed_nodes() {
    for rate in [0.02, 0.1] {
        let ended = run(
            "chord_churn.txt",
            &format!(
                "network.size=500 protocol.net.drop=0 protocol.dht.retries=0 protocol.dht.fix=64 \
                 simulation.endtime=7800000 control.load.count=5 \
                 control.churn.joins={rate} control.churn.leaves={rate}"
            ),
        );
        let failed = mean(&ended.outcomes(), |o| (o.timeouts > 0 || !o.correct).into());
        let expected = 5.0 * 30.0 * rate / 500.0;
        assert!((0.5..1.3).contains(&(failed / expected)), "{rate}: {failed}, {expected}");
    }
}

/// ToN theorem IV.3: after the last join, stabilization leads to one ring of all nodes.
#[test]
fn joins_end_in_one_ring() {
    for size in [1, 2, 3, 10, 100, 2_000] {
        // also if all join within a second, most before any round
        for within in [1_000, 600_000] {
            let changes = format!(
                "network.size={size} init.join.within={within} protocol.net.drop=0 \
                 control.churn.joins=0 control.churn.leaves=0"
            );
            let ended = run("chord_churn.txt", &changes);
            let found = ring(&ended.output);
            assert!(found.iter().skip(1).all(|share| *share == 1.0 || share.is_nan()), "{changes}: {found:?}");
            assert_eq!((found[0], found[1], found[2]), (f64::from(size), 1.0, 1.0));
            assert_eq!(success(&ended.outcomes()[1_800..]), 1.0);
        }
    }
}

#[test]
fn lost_messages_are_sent_again() {
    let run = |retries| {
        let changes = format!(
            "protocol.net.drop=0.1 protocol.dht.retries={retries} control.churn.joins=0 control.churn.leaves=0"
        );
        success(&run("chord_churn.txt", &changes).outcomes()[600..])
    };
    let (none, three) = (run(0), run(3));
    assert!(none < 0.8 && three > 0.98, "{none} {three}");
}

#[test]
fn time_windows_give_the_same_statistics() {
    let run = |engine| run("chord_churn.txt", &format!("control.load.count=5 {engine}"));
    let (normal, windows) = (run(""), run("simulation.threads=1"));
    assert_ne!(normal.output, windows.output);
    let (a, b) = (normal.outcomes(), windows.outcomes());
    assert!((success(&a) - success(&b)).abs() < 0.005);
    for value in [|o: &Outcome| o.hops, |o: &Outcome| o.latency as u32, |o: &Outcome| o.requests] {
        let ratio = mean(&a, value) / mean(&b, value);
        assert!((ratio - 1.0).abs() < 0.04, "{ratio}");
    }
}

#[test]
fn the_seed_fixes_the_run() {
    for engine in ["", "simulation.threads=1"] {
        for churn in ["", "control.churn=DynamicNetwork control.churn.add=0.001 control.churn.substitute"] {
            let changes = format!("network.size=300 {churn} {engine}");
            let first = run("chord_churn.txt", &changes).output;
            assert_eq!(first, run("chord_churn.txt", &changes).output);
            assert_eq!(first, try_run("chord_churn.txt", &changes, false, false).unwrap().output);
            assert_ne!(first, run("chord_churn.txt", &format!("{changes} random.seed=43")).output);
        }
    }
    let compat = try_run("chord.txt", "network.size=300", true, true).unwrap().output;
    assert_eq!(compat, run("chord.txt", "network.size=300").output);
}

#[test]
fn dead_nodes_do_not_stay_in_memory() {
    let changes = "network.size=200 simulation.endtime=60000000 control.load.step=60000";
    let ended = run("chord_churn.txt", changes);
    // almost 10,000 nodes have joined
    let slots = ended.sim.network.slots();
    assert!(slots < 1_500, "{slots}");
}

/// Networks that all nodes may leave go on when others come.
#[test]
fn small_networks_survive_churn() {
    for size in [1, 2, 3, 5] {
        for seed in 1..=10 {
            for leaves in [
                "control.churn.leaves=0.01",
                "control.churn.leaves=0 control.leave=ChordChurn control.leave.protocol=dht \
                 control.leave.leaves=0.01 control.leave.from=600000 control.leave.step=1000",
            ] {
                let changes = format!(
                    "network.size={size} random.seed={seed} protocol.net.drop=0 \
                     control.churn.joins=0.02 {leaves}"
                );
                let ended = run("chord_churn.txt", &changes);
                let ring = ring(&ended.output);
                assert!(ring[0] > 0.0 && ring[1] > 0.7, "{changes}: {}", ended.output);
                let outcomes = ended.outcomes();
                assert!(success(&outcomes[outcomes.len() / 2..]) > 0.95, "{changes}: {}", ended.output);
            }
        }
    }
}

/// Half of the nodes is down in the middle of the joins, and later nodes come and go all the time.
#[test]
fn nodes_that_were_down_come_back_into_the_ring() {
    let changes = "network.size=500 control.churn.joins=0 control.churn.leaves=0 control.crash=MassCrash \
                   control.crash.at=300000 control.crash.fraction=0.5 control.crash.downtime=200000 \
                   control.outages=RandomOutages control.outages.from=900500 control.outages.step=1000 \
                   control.outages.uptime=300000 control.outages.downtime=30000 control.outages.until=3000000";
    for engine in ["", "simulation.threads=1"] {
        let ended = run("chord_churn.txt", &format!("{changes} {engine}"));
        let line = last(&ended.output, "control.ring");
        assert_eq!(line[1..5], [500.0, 500.0, 1.0, 1.0], "{line:?}");
        let results = ended.chord().results();
        // one starts every second from 600 on, and few are under way at the end
        assert!((2_998..=3_000).contains(&(results.ended.len() + results.given_up)));
        assert!(results.given_up > 0);
    }
}

/// The first node is down while the others join, so they start a ring without it.
#[test]
fn a_node_that_was_alone_joins_the_ring_of_the_others() {
    let changes = "network.size=100 control.churn.joins=0 control.churn.leaves=0 control.crash=MassCrash \
                   control.crash.at=3000 control.crash.fraction=1 control.crash.downtime=300000";
    for engine in ["", "simulation.threads=1"] {
        let ended = run("chord_churn.txt", &format!("{changes} {engine}"));
        let line = last(&ended.output, "control.ring");
        assert_eq!(line[1..5], [100.0, 100.0, 1.0, 1.0], "{line:?}");
    }
}

#[test]
fn wrong_parameters_are_named() {
    for (parameter, value) in [
        ("protocol.dht.successors", "0"),
        ("protocol.dht.fix", "-1"),
        ("protocol.dht.timeout", "0"),
        ("protocol.dht.retries", "-1"),
        ("protocol.dht.stabilize", "0"),
        ("init.join.within", "0"),
        ("control.churn.joins", "-1"),
        ("control.churn.leaves", "701"),
        ("control.churn.init.0.contacts", "0"),
        ("control.load.count", "-1"),
    ] {
        let error = try_run("chord_churn.txt", &format!("{parameter}={value}"), false, true).err().unwrap();
        assert!(error.message().contains(parameter), "{}", error.message());
    }
}

#[test]
fn joins_need_stabilization() {
    let changes = "init.new=ChordJoin init.new.protocol=dht init.new.within=1000";
    let error = try_run("chord.txt", changes, false, true).err().unwrap();
    assert!(error.message().contains("protocol.dht.stabilize"), "{}", error.message());
}

#[test]
fn observers_report_what_they_print() {
    let file = format!("{}/configs/chord_churn.txt", env!("CARGO_MANIFEST_DIR"));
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
    assert_eq!(columns("control.lookups")[..5], ["lookups", "given_up", "success", "hops", "hops_p01"]);
    let ring = ["nodes", "joined", "successor", "predecessor", "successors", "fingers", "live"];
    assert_eq!(columns("control.ring"), ring);
}
