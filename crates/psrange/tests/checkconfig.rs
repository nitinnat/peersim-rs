use std::process::Command;

#[test]
fn checks_first_range_value_and_reports_multiple_control_errors() {
    let output = Command::new(env!("CARGO_BIN_EXE_checkconfig"))
        .args([
            "random.seed=1",
            "range.a=simulation.cycles;10,20",
            "range.b=network.size;2,3",
            "simulation.experiments=0",
            "control.a=MissingA",
            "control.b=MissingB",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Warning: Property network.initialCapacity = 2 (DEFAULT)"));
    assert!(stdout.contains("Error: Parameter \"control.a\": Class MissingA not found"));
    assert!(stdout.contains("Error: Parameter \"control.b\": Class MissingB not found"));
}

#[test]
fn names_an_unreadable_configuration_file() {
    let check = |compat| {
        Command::new(env!("CARGO_BIN_EXE_checkconfig"))
            .arg("missing.txt")
            .env("PEERSIM_COMPAT", compat)
            .output()
            .unwrap()
    };
    let fixed = check("");
    assert_eq!(fixed.status.code(), Some(1));
    assert!(fixed.stdout.starts_with(b"cannot read configuration file: missing.txt: "));
    assert!(check("1.0.5").status.success());
}
