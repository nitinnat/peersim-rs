use std::process::{Command, Output};

fn output(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_own-components"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .env("PEERSIM_COMPAT", "")
        .output()
        .unwrap()
}

fn start(args: &[&str]) -> String {
    let output = output(args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn both_protocols_reach_agreement() {
    let runs: [&[&str]; 3] = [
        &["run", "cycle.txt"],
        &["run", "event.txt"],
        &["run", "event.txt", "simulation.threads=1"],
    ];
    for config in runs {
        let stdout = start(config);
        let mut lines = stdout.lines().filter(|line| !line.is_empty());
        assert_eq!(lines.next(), Some("control.agree: 0 1"), "{config:?}");
        assert!(lines.last().unwrap().ends_with(" 1000"), "{config:?}: {stdout}");
    }
}

#[test]
fn sweep_runs_every_value() {
    let stdout = start(&["sweep", "cycle.txt", "range.k=init.rnd.k;2,4,8"]);
    for k in [2, 4, 8] {
        assert!(stdout.contains(&format!("init.rnd.k {k} ")), "{stdout}");
    }
}

#[test]
fn check_accepts_both_configurations() {
    for config in ["cycle.txt", "event.txt"] {
        let stdout = start(&["check", config]);
        assert!(!stdout.contains("Error"), "{config}: {stdout}");
    }
}

#[test]
fn period_must_be_positive() {
    let output = output(&["run", "event.txt", "protocol.max.period=0"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("protocol.max.period"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}
