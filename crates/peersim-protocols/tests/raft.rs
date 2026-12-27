//! Raft against published results:
//!
//! - Ongaro and Ousterhout, "In Search of an Understandable Consensus Algorithm (Extended
//!   Version)", 2014: figure 16, the time to replace a crashed leader.
//! - Ongaro, "Consensus: Bridging Theory and Practice", Stanford University, 2014: chapter 9, which
//!   has formulas for split votes and election times, and the results of its simulator AvailSim.
//!
//! The safety properties are tested in `src/raft/tests.rs`.

use peersim_core::*;
use peersim_protocols::Library;

/// Clusters that lose their leader ten times, at random points of its heartbeat interval.
const ELECTIONS: &str = "
    random.seed 7
    network.size 5000
    simulation.endtime 3300000
    protocol.net UniformRandomTransport
    protocol.net.mindelay 1000
    protocol.raft Raft
    protocol.raft.transport net
    protocol.raft.mintimeout 10000
    init.clusters RaftInit
    init.clusters.protocol raft
    init.clusters.size 5
    control.crash RaftCrash
    control.crash.protocol raft
    control.crash.mintime 200000
    control.crash.from 300000
    control.crash.step 300000
    control.check RaftChecker
    control.check.protocol raft
    control.check.step 100000
    control.elections RaftObserver
    control.elections.protocol raft
    control.elections.from 3300000
    control.elections.step 1
    control.elections.FINAL
    control.each RaftFailovers
    control.each.protocol raft
    control.each.from 3300000
    control.each.step 1
    control.each.FINAL
";

fn outcome(properties: Properties) -> results::Outcome {
    let outcome = results::run::<Library>(properties);
    if let Err(error) = &outcome.result {
        panic!("{}", error.message());
    }
    outcome
}

fn run_text(text: &str, changes: &str) -> results::Outcome {
    let mut properties = Properties::new();
    properties.load_parsed(text).unwrap();
    properties.load_parsed(&changes.replace('=', " ").split("; ").collect::<Vec<_>>().join("\n")).unwrap();
    outcome(properties)
}

fn properties(file: &str, changes: &str, compat: bool) -> Properties {
    let mut args = vec![format!("{}/configs/{file}", env!("CARGO_MANIFEST_DIR"))];
    args.extend(changes.split_whitespace().map(String::from));
    Properties::from_args(&args, compat).unwrap().properties
}

fn run(file: &str, changes: &str) -> results::Outcome {
    outcome(properties(file, changes, false))
}

/// A value in the last row of a control.
fn value(outcome: &results::Outcome, control: &str, column: &str) -> f64 {
    let row = outcome.rows.iter().rfind(|row| row.control == control).unwrap();
    row.get(column).unwrap().as_f64().unwrap()
}

/// The times without a leader after a crash, sorted, and the share that took one term.
fn downtimes(outcome: &results::Outcome) -> (Vec<f64>, f64) {
    let number = |row: &Row, column| row.get(column).unwrap().as_f64().unwrap();
    let rows: Vec<_> = outcome.rows.iter().filter(|row| row.control == "control.each" && number(row, "fault") == 1.0).collect();
    let mut times: Vec<_> = rows.iter().map(|row| number(row, "downtime")).collect();
    times.sort_by(f64::total_cmp);
    let first = rows.iter().filter(|row| number(row, "terms") == 1.0).count();
    (times, first as f64 / rows.len() as f64)
}

/// The dissertation, section 9.2: how often the votes are split if `up` of `size` servers are left
/// and a message takes the share `l` of the range of the timeouts.
fn split_votes(size: i32, up: i32, l: f64) -> f64 {
    let choose = |k: i32| (1..=k).map(|i| f64::from(up - k + i) / f64::from(i)).product::<f64>();
    (up - size / 2..=up).map(|k| choose(k) * l.powi(k) * (1.0 - l).powi(up - k)).sum()
}

#[test]
fn the_formula_gives_the_published_values() {
    for (size, up, l, published) in
        [(5, 4, 0.01, 0.0006), (5, 4, 0.1, 0.052), (5, 4, 0.2, 0.181), (9, 7, 0.2, 0.15), (9, 6, 0.2, 0.35), (7, 6, 0.2, 0.10)]
    {
        assert!((split_votes(size, up, l) - published).abs() < 0.01, "{size} {up} {l}: {}", split_votes(size, up, l));
    }
}

/// The dissertation, sections 9.1 to 9.3, with timeouts from 1 to 2 and constant latencies. The
/// election time there counts from the last heartbeat, but not that this takes a latency to arrive.
#[test]
fn elections_take_as_long_as_the_formulas_say() {
    for (size, crashes, l) in [(3, 1, 0.1), (5, 1, 0.1), (5, 1, 0.2), (5, 2, 0.1), (5, 2, 0.2), (9, 1, 0.2), (9, 4, 0.1)] {
        let changes = format!(
            "network.size={}; init.clusters.size={size}; control.crash.servers={crashes}; protocol.net.mindelay={}",
            500 * size,
            10_000.0 * l
        );
        let outcome = run_text(ELECTIONS, &changes);
        let up = size - crashes;
        let split = split_votes(size, up, l);
        let first = 1.0 + 1.0 / f64::from(up + 1);
        let expected = (first + l) / (1.0 - split) + l - 0.25 + l;
        let (times, one_term) = downtimes(&outcome);
        assert!(times.len() > 4_900, "{}", times.len());
        let mean = times.iter().sum::<f64>() / times.len() as f64 / 10_000.0;
        println!("{size} servers, {crashes} crash, latency {l}: split {:.3} ({split:.3}), time {mean:.3} ({expected:.3})", 1.0 - one_term);
        assert!((1.0 - one_term - split).abs() < 0.02, "{size} {crashes} {l}: {one_term} {split}");
        // the formula lets every election start afresh, but candidates do not wait for each other
        assert!((0.92..1.02).contains(&(mean / expected)), "{size} {crashes} {l}: {mean} {expected}");
    }
}

/// The dissertation, section 9.4 and figure 9.9: 30 to 40 ms from server to server, and timeouts
/// from 300 to 600 ms. On average an election takes about 475 ms if one of five servers has failed,
/// and 650 ms if two have. In the plot these are 469 and 632, and about 91% and 68% succeed in the
/// first term. AvailSim starts with fresh timers, so half a heartbeat has to be added here, and the
/// latency of the last heartbeat taken off.
#[test]
fn elections_in_a_wide_area_network() {
    for (crashes, mean, first_term, p999) in [(1, 469.0, 0.91, 1_500.0), (2, 632.0, 0.68, 3_000.0)] {
        let changes = format!(
            "protocol.net.mindelay=3000; protocol.net.maxdelay=4000; protocol.raft.mintimeout=30000; \
             protocol.raft.heartbeat=15000; control.crash.servers={crashes}; control.crash.step=1000000; \
             control.crash.mintime=800000; control.crash.from=1000000; simulation.endtime=11000000; \
             control.each.from=11000000; control.elections.from=11000000"
        );
        let (times, one_term) = downtimes(&run_text(ELECTIONS, &changes));
        let fresh = |time: f64| time / 100.0 + 75.0 - 35.0;
        let found = fresh(times.iter().sum::<f64>() / times.len() as f64);
        let tail = fresh(times[times.len() * 999 / 1000]);
        println!("{crashes} crash: mean {found:.0} ms, first term {one_term:.3}, 99.9% {tail:.0} ms");
        assert!((found / mean - 1.0).abs() < 0.03, "{found} {mean}");
        assert!((one_term - first_term).abs() < 0.03, "{one_term} {first_term}");
        assert!(tail < p999 * 1.05, "{tail}");
    }
}

/// The paper, section 9.3 and figure 16: the time without a leader for ranges of timeouts in ms.
fn figure_16(min: i64, max: i64) -> Vec<f64> {
    let changes = format!(
        "protocol.raft.mintimeout={min}*1000 protocol.raft.maxtimeout={max}*1000 control.each=RaftFailovers \
         control.each.protocol=raft control.each.from=200000000 control.each.step=1 control.each.FINAL"
    );
    downtimes(&run("raft.txt", &changes)).0.into_iter().map(|time| time / 1000.0).collect()
}

fn share_below(times: &[f64], limit: f64) -> f64 {
    times.partition_point(|&time| time < limit) as f64 / times.len() as f64
}

/// The paper gives a median of 287 ms for 150-155 ms, a longest time of 513 ms in 1000 trials for
/// 150-200 ms and a mean of 35 ms for 12-24 ms. The rest is read off its plot. The latency of the
/// configuration was chosen to fit the first of these, because the paper only gives the time of a
/// broadcast.
#[test]
fn a_little_randomness_avoids_split_votes() {
    let median = |times: &[f64]| times[times.len() / 2];
    let five = figure_16(150, 155);
    assert!((median(&five) - 287.0).abs() < 30.0, "{}", median(&five));
    for (limit, published) in [(200.0, 0.29), (360.0, 0.64), (520.0, 0.84)] {
        let share = share_below(&five, limit);
        assert!((share - published).abs() < 0.10, "{limit}: {share} {published}");
    }
    for (max, limit, published) in [(175, 220.0, 0.84), (200, 220.0, 0.93), (300, 290.0, 0.975)] {
        let times = figure_16(150, max);
        let share = share_below(&times, limit);
        assert!((share - published).abs() < 0.05, "{max}: {share} {published}");
        // about half of the minimum timeout is the least
        assert!(times[0] > 75.0 && times[0] < 110.0, "{max}: {}", times[0]);
        assert!(times[times.len() * 999 / 1000] < 650.0, "{max}");
    }
    let short = figure_16(12, 24);
    let mean = short.iter().sum::<f64>() / short.len() as f64;
    assert!((30.0..50.0).contains(&mean), "{mean}");
}

/// The same: without randomness no election ends within ten seconds.
#[test]
fn equal_timeouts_split_the_votes_for_long() {
    let changes = "network.size=500 protocol.raft.maxtimeout=150000 control.crash.mintime=100000000 control.crash.until=6000000 \
                   simulation.endtime=15000000";
    // the first election would not end either
    let outcome = run("raft.txt", changes);
    assert!(value(&outcome, "control.elections", "leaderless") >= 95.0);
}

/// The paper, section 9.3: a command takes one round trip to a majority. Four of five commands
/// first go to a server that has to hand them on.
#[test]
fn a_commit_takes_one_round_trip() {
    let changes = "network.size=500; simulation.endtime=2000000; control.crash.from=3000000; protocol.raft.write=300; \
                   control.load=RaftCommands; control.load.protocol=raft; control.load.from=100000; control.load.step=7001; \
                   control.load.until=1900000; control.commits=RaftCommits; control.commits.protocol=raft; \
                   control.commits.from=1999999; control.commits.step=1";
    let outcome = run_text(ELECTIONS, changes);
    let commits = |column| value(&outcome, "control.commits", column);
    assert_eq!(commits("committed"), commits("submitted"));
    assert!((commits("latency") - 3_100.0).abs() < 20.0, "{}", commits("latency"));
    assert_eq!((commits("latency_median"), commits("latency_max")), (3_300.0, 3_300.0));
}

/// Nothing hides the write of a server that is alone, also not if it takes longer than an election.
#[test]
fn a_cluster_of_one_server_waits_for_its_write() {
    for (write, engine) in [(0.0, ""), (300.0, ""), (300.0, "simulation.threads=1"), (30_000.0, "")] {
        let changes = format!(
            "network.size=100; init.clusters.size=1; simulation.endtime=2000000; protocol.raft.write={write}; \
             control.crash.from=500000; control.crash.step=2000000; \
             control.load=RaftCommands; control.load.protocol=raft; control.load.from=100000; control.load.step=7001; \
             control.load.until=400000; control.commits=RaftCommits; control.commits.protocol=raft; \
             control.commits.from=1999999; control.commits.step=1; {engine}"
        );
        let outcome = run_text(ELECTIONS, &changes);
        let commits = |column| value(&outcome, "control.commits", column);
        assert_eq!(commits("committed"), commits("submitted"));
        assert_eq!((commits("latency"), commits("latency_median"), commits("latency_max")), (write, write, write));
        // the server is down for 200000 and then waits for a timeout from 10000 to 20000
        let downtime = value(&outcome, "control.elections", "downtime") - 200_000.0 - write;
        assert_eq!(value(&outcome, "control.elections", "failovers"), 100.0);
        assert!((13_500.0..16_500.0).contains(&downtime), "{write}: {downtime}");
    }
}

/// Heartbeats overtake the answers, and servers that lack entries have to get them all the same.
#[test]
fn round_trips_can_be_longer_than_heartbeats() {
    let quiet = "control.crashes.share=0 control.isolate.share=0 control.split.share=0";
    let changes = format!("{quiet} protocol.udp.mindelay=40 control.crash.step=20000 simulation.endtime=600000");
    let outcome = run("raft_faults.txt", &changes);
    let commits = |column| value(&outcome, "control.commits", column);
    assert!(commits("committed") > 0.8 * commits("submitted"), "{} {}", commits("committed"), commits("submitted"));
}

/// Without crashes and losses, the partitions replace almost all leaders. The rest are new leaders
/// that meet a server which became a candidate at the same time.
#[test]
fn partitions_count_as_faults() {
    let changes = "control.crash.share=0 control.crashes.share=0 control.split.share=0 control.isolate.maxtime=400 \
                   control.isolate.step=2000 protocol.net.drop=0 protocol.udp.maxdelay=10";
    let outcome = run("raft_faults.txt", changes);
    let elections = |column| value(&outcome, "control.elections", column);
    assert!(elections("failovers") > 2_000.0);
    assert!(elections("other") < 0.02 * elections("failovers"), "{} {}", elections("other"), elections("failovers"));
}

#[test]
fn removed_leaders_leave_their_cluster_without_one() {
    let changes = "network.size=5000 simulation.endtime=6000000 control.crash.from=7000000 control.leave=DynamicNetwork \
                   control.leave.add=-1000 control.leave.at=5999999";
    let outcome = run("raft.txt", changes);
    // a fifth of all servers leaves
    assert!((150.0..250.0).contains(&value(&outcome, "control.elections", "leaderless")));
}

/// Controls that know nothing of Raft: servers that crash and come back, and some that leave.
#[test]
fn other_controls_crash_servers_too() {
    let quiet = "control.crash.share=0 control.crashes.share=0 control.isolate.share=0 control.split.share=0 \
                 protocol.net.drop=0 protocol.udp.maxdelay=10";
    let changes = format!(
        "{quiet} network.size=500 simulation.endtime=200000 control.outages=RandomOutages control.outages.step=10 control.outages.uptime=20000 \
         control.outages.downtime=1000 control.leave=MassCrash control.leave.at=30000 control.leave.fraction=0.05"
    );
    for engine in ["", "simulation.threads=1"] {
        let outcome = run("raft_faults.txt", &format!("{changes} {engine}"));
        let elections = |column| value(&outcome, "control.elections", column);
        assert!(elections("failovers") > 100.0 && elections("downtime") < 1_000.0);
        assert!(elections("other") < 0.02 * elections("failovers"), "{} {}", elections("other"), elections("failovers"));
    }
    // a fifth of the leaders leaves
    let leave = "network.size=5000 simulation.endtime=8000000 control.crash.from=9000000 control.leave=MassCrash \
                 control.leave.fraction=0.2 control.leave.at=5999999";
    let outcome = run("raft.txt", leave);
    let elections = |column| value(&outcome, "control.elections", column);
    assert!((150.0..250.0).contains(&elections("failovers")) && elections("downtime") < 1_000_000.0);
}

#[test]
fn downtimes_are_not_negative_in_time_windows() {
    let changes = "simulation.threads=1 network.size=500 protocol.udp.mindelay=16 protocol.udp.maxdelay=30 protocol.net.drop=0.2 \
                   simulation.endtime=300000 control.each=RaftFailovers control.each.protocol=raft control.each.step=10000";
    let outcome = run("raft_faults.txt", changes);
    let downtimes = outcome.rows.iter().filter_map(|row| row.get("start").and(row.get("downtime"))?.as_f64());
    assert!(downtimes.clone().count() > 5_000 && downtimes.clone().all(|time| time >= 0.0));
}

#[test]
fn time_windows_give_the_same_statistics() {
    let [normal, windows] = ["", "simulation.threads=1"].map(|engine| run("raft_faults.txt", &format!("network.size=500 {engine}")));
    assert_ne!(normal.stdout, windows.stdout);
    for (control, column, tolerance) in [
        ("control.elections", "failovers", 0.02),
        ("control.elections", "downtime", 0.05),
        ("control.elections", "terms", 0.05),
        ("control.elections", "other", 0.08),
        ("control.commits", "committed", 0.02),
        ("control.commits", "latency", 0.05),
    ] {
        let (a, b) = (value(&normal, control, column), value(&windows, control, column));
        assert!((a / b - 1.0).abs() < tolerance, "{column}: {a} {b}");
    }
}

#[test]
fn the_seed_fixes_the_run() {
    for engine in ["", "simulation.threads=1"] {
        let changes = format!("simulation.endtime=100000 {engine}");
        let first = run("raft_faults.txt", &changes).stdout;
        assert_eq!(first, run("raft_faults.txt", &changes).stdout);
        assert_ne!(first, run("raft_faults.txt", &format!("{changes} random.seed=43")).stdout);
    }
    let changes = "network.size=100 simulation.endtime=30000000";
    assert_eq!(outcome(properties("raft.txt", changes, true)).stdout, run("raft.txt", changes).stdout);
}

/// Servers that are removed for good, and new nodes that belong to no cluster.
#[test]
fn removed_nodes_do_not_come_back() {
    let churn = "control.churn=DynamicNetwork control.churn.add=1 control.churn.substitute control.churn.step=1000";
    for size in [1, 2, 3, 7] {
        let changes = format!("network.size={size} init.clusters.size=5 {churn} simulation.endtime=60000");
        for engine in ["", "simulation.threads=1"] {
            let outcome = run("raft_faults.txt", &format!("{changes} {engine}"));
            assert_eq!(value(&outcome, "control.commits", "submitted") as i64 % 2, 0);
        }
    }
    assert!(run("raft_faults.txt", "network.size=0").rows.len() > 2);
}

#[test]
fn wrong_parameters_are_named() {
    for (file, parameter, value) in [
        ("raft_faults.txt", "protocol.raft.mintimeout", "0"),
        ("raft_faults.txt", "protocol.raft.maxtimeout", "149"),
        ("raft_faults.txt", "protocol.raft.heartbeat", "0"),
        ("raft_faults.txt", "protocol.raft.write", "-1"),
        ("raft_faults.txt", "protocol.raft.batch", "0"),
        ("raft_faults.txt", "init.clusters.size", "65"),
        ("raft_faults.txt", "control.crash.maxtime", "99"),
        ("raft_faults.txt", "control.crash.target", "all"),
        ("raft_faults.txt", "control.crash.share", "1.5"),
        ("raft_faults.txt", "control.crash.servers", "0"),
        ("raft_faults.txt", "control.isolate.mintime", "0"),
        ("raft_faults.txt", "control.crashes.uneven", "1"),
    ] {
        let outcome = results::run::<Library>(properties(file, &format!("{parameter}={value}"), false));
        let error = outcome.result.unwrap_err();
        assert!(error.message().contains(parameter), "{}", error.message());
    }
}

#[test]
fn observers_report_what_they_print() {
    let changes = "simulation.endtime=60000 control.each=RaftFailovers control.each.protocol=raft control.each.step=20000";
    let outcome = run("raft_faults.txt", changes);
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
    assert_eq!(columns("control.each"), ["cluster", "start", "downtime", "elections", "terms", "fault"]);
    assert_eq!(columns("control.elections")[..3], ["failovers", "downtime", "downtime_median"]);
    assert_eq!(columns("control.commits")[..3], ["submitted", "committed", "latency"]);
}
