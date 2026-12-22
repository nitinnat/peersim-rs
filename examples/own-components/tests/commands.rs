use std::process::Command;

fn start(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_own-components"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn both_protocols_reach_agreement() {
    for config in ["cycle.txt", "event.txt"] {
        let stdout = start(&["run", config]);
        let mut lines = stdout.lines().filter(|line| !line.is_empty());
        assert_eq!(lines.next(), Some("control.agree: 0 1"), "{config}");
        assert!(lines.last().unwrap().ends_with(" 1000"), "{config}: {stdout}");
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
