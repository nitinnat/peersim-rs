//! HyParView and Plumtree against the results of their papers, which used PeerSim with 10,000
//! nodes:
//!
//! - Leitão, Pereira and Rodrigues, "HyParView: a membership protocol for reliable gossip-based
//!   broadcast", DSN 2007 (technical report DI-FCUL TR-07-13).
//! - Leitão, Pereira and Rodrigues, "Epidemic Broadcast Trees", SRDS 2007 (DI-FCUL TR-07-14).

use peersim_core::cli::Components;
use peersim_core::*;
use peersim_protocols::hyparview::HyParView;
use peersim_protocols::Library;

const FAILURE: i64 = 10_100_000;
/// All messages take equally long, as in the rounds of the papers.
const ROUNDS: &str = "protocol.net.mindelay=50 protocol.net.maxdelay=50";

fn properties(file: &str, changes: &str, compat: bool) -> Properties {
    let mut args = vec![format!("{}/configs/{file}", env!("CARGO_MANIFEST_DIR"))];
    args.extend(changes.split_whitespace().map(String::from));
    Properties::from_args(&args, compat).unwrap().properties
}

struct Output {
    rows: Vec<Row>,
    stdout: String,
}

fn run(file: &str, changes: &str) -> Output {
    let outcome = results::run::<Library>(properties(file, changes, false));
    outcome.result.unwrap();
    Output { rows: outcome.rows, stdout: outcome.stdout }
}

fn error(changes: &str) -> String {
    let outcome = results::run::<Library>(properties("hyparview_churn.txt", changes, false));
    outcome.result.unwrap_err().to_string()
}

fn number(row: &Row, column: &str) -> f64 {
    match row.get(column) {
        Some(Value::Int(value)) => *value as f64,
        Some(Value::Float(value)) => *value,
        other => panic!("{column} is {other:?}"),
    }
}

impl Output {
    fn of<'a>(&'a self, control: &'a str) -> impl DoubleEndedIterator<Item = &'a Row> {
        self.rows.iter().filter(move |row| row.control == control)
    }

    fn views(&self, column: &str) -> f64 {
        number(self.of("control.views").next_back().unwrap(), column)
    }

    /// Of the last report that has broadcasts.
    fn broadcasts(&self, column: &str) -> f64 {
        let mut reports = self.of("control.broadcasts").rev();
        number(reports.find(|row| number(row, "broadcasts") > 0.0).unwrap(), column)
    }
}

/// `count` broadcasts, a second apart, after the share `failed` of the nodes has failed.
fn after_failure(failed: f64, count: i64, changes: &str) -> Output {
    let end = FAILURE + 1000 * count;
    run(
        "hyparview.txt",
        &format!(
            "control.failure.add=-{failed} simulation.endtime={} control.load.from={FAILURE}+500 \
             control.load.until={end} control.broadcasts.from={} control.views.from={end} {changes}",
            end + 20_000,
            end + 15_000,
        ),
    )
}

/// Table 1 and figure 5 of the HyParView paper: a clustering coefficient of 0.00092, an average
/// shortest path of 6.38542, and nearly all nodes with an in-degree of 5. The clustering here is
/// about 0.0004, that of a random graph with 5 links per node.
#[test]
fn the_active_views_are_the_published_graph() {
    let changes = "simulation.endtime=10100000 control.load.until=0 control.views.from=10050000 \
                   control.graph=GraphStats control.graph.protocol=overlay control.graph.undir \
                   control.graph.nc=-1 control.graph.nl=50 control.graph.at=10050000 \
                   control.parts=ConnectivityObserver control.parts.protocol=overlay control.parts.at=10050000";
    for join in ["", "init.join.single="] {
        let output = run("hyparview.txt", &format!("{changes} {join}"));
        assert!(output.views("full") > 0.99, "{}", output.stdout);
        assert_eq!(output.views("mutual"), 1.0);
        assert!(output.stdout.contains("control.parts: {-1=10000}"), "{}", output.stdout);
        let graph = output.of("control.graph").next().unwrap();
        let (clustering, path) = (number(graph, "clustering"), number(graph, "path_length"));
        assert!((0.0001..0.00092).contains(&clustering), "{clustering}");
        assert!((path - 6.38542).abs() < 0.08, "{path}");
    }
}

/// Figures 2 and 3: failures of up to 80% hardly show, 90% still leaves nearly all nodes
/// reachable, and 95% about nine tenths.
#[test]
fn broadcasts_survive_massive_failures() {
    for (failed, least, most) in [
        (0.1, 0.9999, 1.0),
        (0.5, 0.995, 1.0),
        (0.8, 0.98, 1.0),
        (0.9, 0.95, 1.0),
        (0.95, 0.78, 0.98),
    ] {
        let output = after_failure(failed, 200, "");
        let reliability = output.broadcasts("reliability");
        assert!((least..=most).contains(&reliability), "{failed}: {reliability}");
        assert_eq!((output.views("live"), output.views("mutual")), (1.0, 1.0));
    }
}

/// A node that has lost all neighbors gets nothing to forward, so it does not notice.
#[test]
fn idle_connections_have_to_be_checked() {
    let reliability = |changes| after_failure(0.9, 100, changes).broadcasts("reliability");
    assert!(reliability("control.keepalive.until=0") < 0.5);
    assert!(reliability("") > 0.9);
}

/// Figure 4 has one or two cycles up to 80%. Here the checks of the connections repair the views,
/// and are done before the first cycle is over.
#[test]
fn views_heal_within_a_cycle() {
    for failed in [0.3, 0.6, 0.8] {
        let output = run(
            "hyparview.txt",
            &format!(
                "control.failure.add=-{failed} protocol.overlay.until=99999999 simulation.endtime={FAILURE}+220000 \
                 control.load.count=10 control.load.from={FAILURE}+100000 control.load.step=100000 \
                 control.broadcasts.from={FAILURE}+110000"
            ),
        );
        let first = output.of("control.broadcasts").next().unwrap();
        assert_eq!((number(first, "broadcasts"), number(first, "complete")), (10.0, 1.0), "{failed}");
    }
}

/// Without these checks, only cycles bring back the nodes that have lost all neighbors.
#[test]
fn cycles_find_nodes_that_were_cut_off() {
    let reliability = |until: &str| {
        let changes = format!(
            "control.failure.add=-0.6 control.keepalive.until=0 protocol.overlay.until={until} \
             simulation.endtime={FAILURE}+1100000 control.load.from={FAILURE}+1000000 \
             control.broadcasts.from={FAILURE}+1090000"
        );
        run("hyparview.txt", &changes).broadcasts("reliability")
    };
    let (with, without) = (reliability("99999999"), reliability("FAILURE"));
    assert!(with > 0.999 && without < 0.9, "{with} {without}");
}

/// Figures 2, 4 and 5 and table 1 of the Plumtree paper, with broadcasts one after the other.
fn trees(failed: f64, changes: &str) -> Output {
    run(
        "hyparview.txt",
        &format!(
            "{ROUNDS} control.failure.add=-{failed} protocol.overlay.broadcast=plumtree \
             protocol.overlay.missing=4000 simulation.endtime={FAILURE}+800000 control.load.step=10000 \
             control.broadcasts.settle=9900 control.broadcasts.from={FAILURE}-10000 \
             control.broadcasts.step=300000 {changes}"
        ),
    )
}

#[test]
fn one_sender_gets_the_shortest_tree() {
    let flood = trees(0.0, "protocol.overlay.broadcast=flood");
    let tree = trees(0.0, "control.load.single=");
    for output in [&flood, &tree] {
        assert_eq!(output.broadcasts("complete"), 1.0);
    }
    // a constant 3, and 0 after the first broadcasts
    assert!((flood.broadcasts("redundancy") - 3.0).abs() < 0.02);
    assert!(tree.broadcasts("redundancy") < 0.001);
    // 29,987 control messages
    assert!((tree.broadcasts("control_messages") / 29_987.0 - 1.0).abs() < 0.01);
    assert_eq!(flood.broadcasts("control_messages"), 0.0);
    // about 9 hops for both
    let (flood, tree) = (flood.broadcasts("last_hop"), tree.broadcasts("last_hop"));
    assert!((7.5..=9.5).contains(&flood) && (tree - flood).abs() < 1.0, "{flood} {tree}");
}

/// After failures the tree is repaired with longer ways. With many senders the optimization
/// makes them shorter again, at the price of more control messages.
#[test]
fn optimization_shortens_a_repaired_tree() {
    let plain = trees(0.4, "");
    let optimized = trees(0.4, "protocol.overlay.optimize=7");
    for output in [&plain, &optimized] {
        assert_eq!(output.broadcasts("complete"), 1.0);
        assert!(output.broadcasts("redundancy") < 0.01);
    }
    let hops = |output: &Output| output.broadcasts("last_hop");
    assert!(hops(&optimized) < 0.9 * hops(&plain), "{} {}", hops(&plain), hops(&optimized));
    assert!((14.0..24.0).contains(&hops(&optimized)), "{}", hops(&optimized));
    assert!(optimized.broadcasts("control_messages") > plain.broadcasts("control_messages"));
}

/// `AverageED` runs on the active view, and finds the mean in spite of failures.
#[test]
fn other_protocols_gossip_over_the_active_view() {
    let changes = "network.size=1000 protocol.value=AverageED protocol.value.linkable=overlay \
                   protocol.value.transport=net protocol.value.step=1000 protocol.value.from=10000000 \
                   init.peak=PeakDistribution init.peak.protocol=value init.peak.value=1000 \
                   init.gossip=CDScheduler init.gossip.protocol=value \
                   control.load.count=0 control.failure.add=0 simulation.endtime=10100000 \
                   control.values=SingleValueObserver control.values.protocol=value control.values.at=10090000";
    let output = run("hyparview.txt", changes);
    let values = output.of("control.values").next().unwrap();
    let spread = number(values, "max") - number(values, "min");
    assert!(number(values, "max") > 0.0 && spread < 0.01, "{values:?}");

    let outcome = results::run::<Library>(properties("hyparview.txt", &format!("{changes} simulation.threads=1"), false));
    let refused = outcome.result.unwrap_err().to_string();
    assert!(refused.contains("cannot be the linkable in time windows"), "{refused}");
    let wired = error("init.wire=WireKOut init.wire.protocol=overlay init.wire.k=3");
    assert!(wired.contains("chooses its own neighbors"), "{wired}");
}

#[test]
fn churn_and_loss() {
    for broadcast in ["flood", "plumtree"] {
        for engine in ["", "simulation.threads=1"] {
            let output = run("hyparview_churn.txt", &format!("protocol.overlay.broadcast={broadcast} {engine}"));
            assert!(output.broadcasts("reliability") > 0.998, "{}", output.stdout);
            assert!(output.views("full") > 0.95 && output.views("mutual") > 0.99, "{}", output.stdout);
            assert_eq!(output.views("live"), 1.0);
        }
    }
}

/// Two new nodes can be each other's only contact if the network has lost the request of one.
#[test]
fn new_nodes_do_not_stay_among_themselves() {
    for seed in [2, 3] {
        let changes = format!(
            "network.size=200 random.seed={seed} control.churn.add=0.05 simulation.endtime=60000000 \
             control.load.count=0 control.parts=ConnectivityObserver control.parts.protocol=overlay \
             control.parts.from=630000 control.parts.step=60000"
        );
        let output = run("hyparview_churn.txt", &changes);
        let parts: Vec<_> = output.stdout.lines().filter(|line| line.starts_with("control.parts")).collect();
        let split = parts.iter().filter(|line| line.matches('=').count() > 1).count();
        assert!(parts.len() == 990 && split < 10, "{split}");
    }
}

fn simulate(changes: &str, compat: bool, reuse_slots: bool) -> Sim<UntracedRng> {
    let mut registry = Registry::new();
    Library::register(&mut registry);
    registry.reuse_slots = reuse_slots;
    let config = Config::new(properties("hyparview_churn.txt", changes, compat)).unwrap();
    let mut sim = Sim::untraced(config, registry, Box::new(std::io::sink()));
    engine::run(&mut sim).unwrap();
    sim
}

/// The IDs in the views of all nodes.
fn views(sim: &Sim<UntracedRng>) -> Vec<Vec<i64>> {
    let pid = sim.config.lookup_pid("overlay").unwrap() as Pid;
    let column = sim.protocols.column::<Local<HyParView>>(pid).unwrap();
    let ids = |nodes: &[NodeId]| nodes.iter().map(|&node| sim.network.id(node)).collect::<Vec<_>>();
    let nodes = sim.network.nodes().iter().map(|&node| column.node(node));
    nodes.map(|node| [ids(node.active()), ids(node.passive())].concat()).collect()
}

#[test]
fn the_seed_fixes_the_run() {
    for engine in ["", "simulation.threads=1"] {
        let changes = format!("network.size=200 control.churn.add=0.05 {engine}");
        let first = views(&simulate(&changes, false, true));
        assert_eq!(first, views(&simulate(&changes, false, true)));
        assert_eq!(first, views(&simulate(&changes, false, false)));
        assert_ne!(first, views(&simulate(&format!("{changes} random.seed=43"), false, true)));
    }
    let compat = views(&simulate("network.size=200 control.churn.add=0", true, true));
    assert_eq!(compat, views(&simulate("network.size=200 control.churn.add=0", false, true)));
}

#[test]
fn dead_nodes_do_not_stay_in_memory() {
    let sim = simulate("network.size=200 control.churn.add=0.05 simulation.endtime=60000000", false, true);
    // almost 10,000 nodes have joined
    assert!(sim.network.slots() < 2_500, "{}", sim.network.slots());
}

#[test]
fn small_networks_and_heavy_loss() {
    for broadcast in ["flood", "plumtree"] {
        for size in [1, 2, 3, 5, 10] {
            for seed in 1..=5 {
                let output = run(
                    "hyparview_churn.txt",
                    &format!(
                        "network.size={size} random.seed={seed} protocol.overlay.broadcast={broadcast} \
                         protocol.net.drop=0.2 control.churn.add=0"
                    ),
                );
                let reliability = output.broadcasts("reliability");
                assert!(reliability > 0.6, "{broadcast}, {size} nodes, seed {seed}: {reliability}");
                assert!(size == 1 || output.views("isolated") == 0.0, "{size} nodes, seed {seed}");
            }
        }
    }
    let output = run("hyparview_churn.txt", "network.size=300 protocol.net.drop=0.6");
    assert!(output.views("active") > 3.0, "{}", output.stdout);
}

/// 1,500 broadcasts at once, and a steady load with about as many under way.
#[test]
fn a_history_that_is_too_small_ends_the_run() {
    let quiet = "network.size=200 control.churn.add=0 protocol.net.drop=0 simulation.endtime=900000 \
                 control.load.from=700000 control.broadcasts.from=850000";
    for broadcast in ["flood", "plumtree"] {
        for load in ["count=1500 control.load.step=1000000", "count=15 control.load.step=1 control.load.until=700500"] {
            for engine in ["", "simulation.threads=1"] {
                let changes = format!("{quiet} protocol.overlay.broadcast={broadcast} control.load.{load} {engine}");
                let error = error(&changes);
                assert!(error.contains("\"protocol.overlay.history\": 1024 is too small"), "{error}");
                let output = run("hyparview_churn.txt", &format!("{changes} protocol.overlay.history=10000"));
                assert_eq!(output.broadcasts("reliability"), 1.0, "{broadcast} {load}");
            }
        }
    }
}

struct WithDown;

impl Components for WithDown {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        Library::register(registry);
        registry.control("test.Down", |_, _| Ok(Box::new(Down { runs: 0 })));
    }
}

/// A third of the nodes is down when a broadcast starts, and back before it ends.
#[test]
fn nodes_that_were_down_at_the_start_do_not_count() {
    let changes = "network.size=300 control.churn.add=0 protocol.net.drop=0 protocol.overlay.broadcast=flood \
                   control.down=test.Down control.down.from=1204900 control.down.step=200 \
                   control.down.until=1205200 control.broadcasts.from=1236000 control.broadcasts.until=1237000";
    let outcome = results::run::<WithDown>(properties("hyparview_churn.txt", changes, false));
    outcome.result.unwrap();
    let row = outcome.rows.iter().find(|row| row.control == "control.broadcasts").unwrap();
    let (reliability, complete) = (number(row, "reliability"), number(row, "complete"));
    assert!(reliability <= 1.0 && reliability > 0.99 && complete > 0.9, "{row:?}");
}

/// Nodes that come back up have lost their timers, and their neighbors have replaced them.
#[test]
fn nodes_that_come_back_find_neighbors() {
    let cycle = "init.cycles.nextcycle=NextCycleEvent init.cycles.nextcycle.persistschedule=";
    let mut registry = Registry::new();
    WithDown::register(&mut registry);
    let changes = format!(
        "{cycle} network.size=300 control.churn.add=0 control.down=test.Down control.down.from=1200000 \
         control.down.step=600000 control.down.until=2400000"
    );
    let config = Config::new(properties("hyparview_churn.txt", &changes, false)).unwrap();
    let mut sim = Sim::untraced(config, registry, Box::new(std::io::sink()));
    engine::run(&mut sim).unwrap();
    let pid = sim.config.lookup_pid("overlay").unwrap() as Pid;
    let column = sim.protocols.column::<Local<HyParView>>(pid).unwrap();
    let full = sim.network.nodes().iter().filter(|&&node| column.node(node).active().len() == 5).count();
    assert!(full > 270, "{full}");
}

/// The same with a control that tells them. They do not need cycles for it.
#[test]
fn nodes_that_are_told_find_neighbors_at_once() {
    let changes = "network.size=300 control.churn.add=0 control.crash=MassCrash control.crash.at=1200000 \
                   control.crash.fraction=0.3 control.crash.downtime=600000 control.views.from=1810000";
    for engine in ["", "simulation.threads=1"] {
        let output = run("hyparview_churn.txt", &format!("{changes} {engine}"));
        let first = output.of("control.views").next().unwrap();
        assert_eq!((number(first, "nodes"), number(first, "isolated")), (300.0, 0.0));
        assert!(number(first, "full") > 0.9 && number(first, "live") == 1.0, "{first:?}");
    }
}

/// All nodes join through the first one, which is down for most of that time.
#[test]
fn nodes_wait_for_a_contact_that_is_down() {
    let changes = "network.size=50 init.join.single control.churn.add=0 control.crash=MassCrash \
                   control.crash.at=3000 control.crash.fraction=1 control.crash.downtime=200000";
    for engine in ["", "simulation.threads=1"] {
        let output = run("hyparview_churn.txt", &format!("{changes} {engine}"));
        assert_eq!((output.views("nodes"), output.views("isolated")), (50.0, 0.0));
        assert_eq!(output.broadcasts("reliability"), 1.0);
    }
}

/// Takes a third of the nodes down in the first run, and brings them back in the second.
struct Down {
    runs: usize,
}

impl<R: SimRng> Control<R> for Down {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for i in 0..sim.network.size() / 3 {
            sim.network.set_up(sim.network.get(i), self.runs % 2 == 1)?;
        }
        self.runs += 1;
        Ok(false)
    }
}

#[test]
fn wrong_parameters_are_named() {
    for (parameter, value) in [
        ("protocol.overlay.active", "0"),
        ("protocol.overlay.passive", "0"),
        ("protocol.overlay.arwl", "-1"),
        ("protocol.overlay.timeout", "0"),
        ("protocol.overlay.shuffle_ttl", "0"),
        ("protocol.overlay.history", "0"),
        ("protocol.overlay.broadcast", "tree"),
        ("protocol.overlay.missing", "0"),
        ("protocol.overlay.optimize", "0"),
        ("init.join.within", "0"),
        ("control.churn.init.0.contacts", "0"),
        ("control.load.count", "-1"),
        ("control.broadcasts.settle", "0"),
    ] {
        let error = error(&format!("{parameter}={value}"));
        assert!(error.contains(parameter), "{error}");
    }
}

#[test]
fn observers_report_what_they_print() {
    let output = run("hyparview_churn.txt", "network.size=100");
    let printed: Vec<_> = output.stdout.lines().filter(|line| line.starts_with("control.")).collect();
    let line = |row: &Row| {
        let values: String = row.values.iter().map(|(_, value)| format!(" {value}")).collect();
        format!("{}: {}{values}", row.control, row.time)
    };
    assert_eq!(output.rows.iter().map(line).collect::<Vec<_>>(), printed);
}
