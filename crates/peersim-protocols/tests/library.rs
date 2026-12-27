//! What holds for all protocols of the library.

use peersim_core::results::{self, Outcome};
use peersim_core::*;
use peersim_protocols::Library;
use std::path::{Path, PathBuf};

fn files(dir: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).unwrap();
    let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

fn run(file: &str, changes: &str) -> Outcome {
    let mut args = vec![format!("{}/configs/{file}", env!("CARGO_MANIFEST_DIR"))];
    args.extend(changes.split_whitespace().map(String::from));
    results::run::<Library>(Properties::from_args(&args, false).unwrap().properties)
}

#[test]
fn examples_run_in_time_windows_and_have_columns_with_names_of_their_own() {
    let mut protocols = Vec::new();
    for path in files("configs") {
        let file = path.file_name().unwrap().to_str().unwrap();
        for engine in ["", "simulation.threads=1"] {
            let outcome = run(file, &format!("network.size=100 {engine}"));
            outcome.result.unwrap_or_else(|error| panic!("{file} {engine}: {}", error.message()));
            for (column, _) in outcome.rows.iter().flat_map(|row| &row.values) {
                assert!(!["experiment", "time", "control", "final"].contains(&column.as_str()), "{file}: {column}");
            }
        }
        protocols.push(file.split(['.', '_']).next().unwrap().to_string());
    }
    protocols.dedup();
    let modules = files("src").into_iter().filter(|path| path.is_dir());
    assert_eq!(protocols, modules.map(|path| path.file_name().unwrap().to_str().unwrap().into()).collect::<Vec<String>>());
}

/// Every component of the library, with a protocol of another class.
#[test]
fn a_wrong_protocol_is_named() {
    // what some of them need besides
    let others = ["within=1", "size=1", "settle=1", "mintime=1", "step=1"].map(|other| format!("control.x.{other}")).join(" ");
    let (mut controls, mut initializers) = (0, 0);
    for module in files("src").into_iter().filter(|path| path.is_dir()) {
        let source = std::fs::read_to_string(module.join("mod.rs")).unwrap();
        let file = format!("{}.txt", module.file_name().unwrap().to_str().unwrap());
        let registered = |kind: &str| -> Vec<String> {
            let call = format!("registry.{kind}(\"");
            source.split(&call).skip(1).map(|call| call.split('"').next().unwrap().to_string()).collect()
        };
        for class in registered("control") {
            controls += 1;
            let changes = format!("control.x={class} control.x.protocol=net {others}");
            let error = run(&file, &format!("network.size=10 {changes}")).result.unwrap_err().message();
            let start = r#"Parameter "control.x.protocol": net is of class UniformRandomTransport, not "#;
            assert!(error.starts_with(start), "{class}: {error}");
        }
        for class in registered("node_initializer") {
            initializers += 1;
            let changes = format!("control.x=DynamicNetwork control.x.add=0 control.x.init.0={class} control.x.init.0.protocol=net");
            let error = run(&file, &format!("network.size=10 {changes}")).result.unwrap_err().message();
            // Chord also looks at a parameter of the protocol
            assert!(error.contains(r#""control.x.init.0.protocol": net is of class"#), "{class}: {error}");
        }
    }
    assert!(controls >= 29 && initializers >= 4, "{controls} {initializers}");
}

#[test]
fn a_parameter_without_effect_counts_as_not_read() {
    for (file, setting, parameter) in [
        ("chord.txt", "", "protocol.dht.fix"),
        ("hyparview.txt", "", "protocol.overlay.missing"),
        ("hyparview.txt", "init.join.single", "init.join.contacts"),
        ("gossipsub.txt", "", "protocol.pubsub.fanout_ttl"),
        ("gossipsub.txt", "protocol.pubsub=FloodSub", "protocol.pubsub.px"),
        ("gossipsub.txt", "protocol.pubsub=FloodSub", "protocol.pubsub.backoff"),
        ("gossipsub.txt", "protocol.pubsub=FloodSub", "protocol.pubsub.gossip_factor"),
    ] {
        let outcome = run(file, &format!("network.size=10 {setting} {parameter}=1"));
        outcome.result.unwrap();
        let warned = outcome.warnings.iter().any(|warning| warning.contains(parameter));
        assert!(warned, "{file} {setting} {parameter}: {:?}", outcome.warnings);
    }
}

#[test]
fn all_protocols_survive_bursts_of_loss_and_duplicates() {
    for file in ["chord_churn.txt", "gossipsub_churn.txt", "hyparview_churn.txt", "kademlia_churn.txt", "raft_faults.txt"] {
        for engine in ["", "simulation.threads=1"] {
            let faults = "protocol.net=FaultyTransport protocol.net.duplicate=0.1 protocol.net.burst.start=0.01 \
                protocol.net.burst.stop=0.3 control.net=TrafficObserver control.net.protocol=net control.net.at=0 control.net.FINAL";
            let outcome = run(file, &format!("network.size=100 {faults} {engine}"));
            outcome.result.unwrap_or_else(|error| panic!("{file} {engine}: {}", error.message()));
            let traffic = outcome.rows.iter().rfind(|row| row.control == "control.net").unwrap();
            let count = |column: &str| traffic.get(column).unwrap().as_f64().unwrap();
            assert!(count("lost") > 0.0 && count("duplicated") > count("sent") / 20.0, "{file} {engine}");
        }
    }
}
