use std::process::{Command, Output};

const CONFIG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../oracle/corpus/configs/cd_basic.txt"
);

fn peersim(args: &[&str], compat: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_peersim"))
        .args(args)
        .env("PEERSIM_COMPAT", compat)
        .output()
        .unwrap()
}

fn both(args: &[&str]) -> [(Option<i32>, String); 2] {
    ["", "1.0.5"].map(|compat| {
        let output = peersim(args, compat);
        let stderr = String::from_utf8(output.stderr).unwrap();
        (output.status.code(), stderr)
    })
}

#[test]
fn help_and_missing_arguments_print_the_usage() {
    for flag in ["--help", "-h"] {
        let output = peersim(&[flag], "");
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stdout.starts_with(b"usage: peersim "));
        assert!(output.stderr.is_empty());
    }
    let [fixed, compat] = both(&[]);
    assert_eq!(fixed.0, Some(2));
    assert!(fixed.1.starts_with("usage: peersim "), "{}", fixed.1);
    assert_eq!(compat.0, Some(0));
    assert_eq!(both(&["--help"])[1].0, Some(2));
    assert_eq!(both(&["-h"])[1].0, Some(0));
}

#[test]
fn version() {
    for (program, name) in [
        (env!("CARGO_BIN_EXE_peersim"), "peersim"),
        (env!("CARGO_BIN_EXE_peersim-plot"), "peersim-plot"),
    ] {
        let output = Command::new(program).arg("--version").env("PEERSIM_COMPAT", "").output().unwrap();
        let expected = format!("{name} {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!((output.status.code(), output.stdout), (Some(0), expected.into_bytes()));
    }
    let compat = &both(&["--version"])[1];
    assert_eq!(compat.0, Some(2));
    assert!(compat.1.starts_with("peersim: --version needs a value\n"), "{}", compat.1);
    // after the configuration it is a property
    assert_eq!(both(&[CONFIG, "--version"]).map(|run| run.0), [Some(0), Some(0)]);
}

#[test]
fn unreadable_configuration_files_are_named() {
    for (args, named) in [
        (&["missing.txt"][..], "missing.txt"),
        (&["missing.txt", "simulation.cycles=1"], "missing.txt"),
        (&["my", "configs/a.txt"], "my"),
        (&["my configs/a.txt"], "my configs/a.txt"),
        (&["runs/n=5/a.txt"], "runs/n=5/a.txt"),
        (&[CONFIG, "configs/extra.txt"], "configs/extra.txt"),
    ] {
        let [fixed, compat] = both(args);
        assert_eq!(fixed.0, Some(1), "{args:?}");
        let expected = format!("cannot read configuration file: {named}: ");
        assert!(fixed.1.contains(&expected), "{}", fixed.1);
        assert!(!compat.1.contains("cannot read"), "{}", compat.1);
    }
}

#[test]
fn a_run_needs_no_configuration_file() {
    let args = [
        "simulation.nodefaultcycle",
        "simulation.cycles 1",
        "network.size=2",
        "protocol.p=IdleProtocol",
        "init.w.data=corpus/data",
    ];
    assert_eq!(both(&args).map(|run| run.0), [Some(0), Some(0)]);
    for first in ["simulation.nodefaultcycle", "random.seed 1"] {
        let args = [first, "simulation.cycles=0", "network.size=1"];
        assert_eq!(both(&args).map(|run| run.0), [Some(0), Some(0)]);
    }
}

#[test]
fn unread_overrides_are_reported() {
    let overrides = [
        CONFIG,
        "network.sise=50",
        "missing.txt",
        "simulation.stdout.ranges=unused",
        "network.size=N",
        "N=20",
        "control.avgo.until=3",
    ];
    let [fixed, compat] = both(&overrides);
    assert_eq!(fixed.0, Some(0));
    let warnings: Vec<_> = fixed.1.lines().filter(|l| l.contains("warning")).collect();
    assert_eq!(
        warnings,
        ["missing.txt", "network.sise", "simulation.stdout.ranges"].map(|name| format!(
            "peersim: warning: nothing read the property {name}, so it had no effect"
        ))
    );
    assert!(!compat.1.contains("warning"));
    assert_eq!(peersim(&overrides, "").stdout, peersim(&overrides, "1.0.5").stdout);
}

#[test]
fn bad_values_name_the_property() {
    let cases = [
        (
            &["network.size=abc"][..],
            r#"Parameter "network.size": "abc" is neither a number nor the name of a property"#,
            r#"Parameter "abc" not found  when evaluating property network.size"#,
        ),
        (
            &["network.size=10ms"],
            r#"Parameter "network.size": syntax error in "10ms""#,
            r#"Parameter "ms" not found  when evaluating property network.size"#,
        ),
        (
            &["network.size=2*N"],
            r#"Parameter "network.size": cannot evaluate "2*N": no property is named "N""#,
            r#"Parameter "N" not found  when evaluating property network.size"#,
        ),
        (
            &["network.size=\"text\""],
            r#"Parameter "network.size": "text" is not a number"#,
            "java.lang.ClassCastException: class java.lang.String",
        ),
        (
            &["network.size=1 +"],
            r#"Parameter "network.size": syntax error in "1 +""#,
            "java.lang.NullPointerException: Cannot invoke",
        ),
        (
            &["network.size=N*2", "N=1/0"],
            r#"Parameter "network.size": cannot evaluate "1/0", the value of N"#,
            "java.lang.NullPointerException: Cannot invoke",
        ),
    ];
    for (overrides, expected, java) in cases {
        let [fixed, compat] = both(&[&[CONFIG], overrides].concat());
        assert_eq!((fixed.0, compat.0), (Some(1), Some(1)));
        assert!(fixed.1.contains(expected), "{}", fixed.1);
        assert!(!fixed.1.contains("NullPointerException"), "{}", fixed.1);
        assert!(compat.1.contains(java), "{}", compat.1);
    }
}

#[test]
fn an_undefined_reference_still_selects_the_default() {
    let args = [CONFIG, "control.avgo.step=BAD*UNDEFINED", "BAD=1 +"];
    let (fixed, compat) = (peersim(&args, ""), peersim(&args, "1.0.5"));
    assert_eq!(fixed.status.code(), Some(0));
    assert_eq!(fixed.stdout, compat.stdout);
}

#[test]
fn time_windows_are_refused_with_the_reason() {
    let config = |name: &str| format!("{}/../../oracle/corpus/configs/{name}", env!("CARGO_MANIFEST_DIR"));
    let (delay, zero) = (config("ed_churn.txt"), config("ed_basic.txt"));
    let run = |compat, args: &[&str]| {
        let output = peersim(&[args, &["simulation.threads=1"]].concat(), compat);
        (output.status.code(), String::from_utf8(output.stderr).unwrap())
    };
    assert_eq!(run("", &[&delay]).0, Some(0));
    let trace = ["--trace-out", "/dev/null", "--trace-step", "1000", &delay];
    for ((code, stderr), reason) in [
        (run("1.0.5", &[&delay]), "PEERSIM_COMPAT=1.0.5"),
        (run("", &trace), "cannot be traced"),
        (run("", &[&zero]), "delay of 0"),
        (run("", &[CONFIG]), "Only event-driven runs"),
    ] {
        assert_eq!(code, Some(1), "{stderr}");
        assert!(stderr.contains("simulation.threads") && stderr.contains(reason), "{stderr}");
    }
}

#[test]
fn runs_the_protocol_library_in_both_modes() {
    let config = concat!(env!("CARGO_MANIFEST_DIR"), "/../peersim-protocols/configs/kademlia.txt");
    let [fixed, compat] = ["", "1.0.5"].map(|compat| peersim(&[config, "network.size=200"], compat));
    assert!(fixed.status.success(), "{fixed:?}");
    assert!(fixed.stdout.trim_ascii_start().starts_with(b"control.lookups: 10000 "), "{fixed:?}");
    assert_eq!(fixed.stdout, compat.stdout);
}

#[test]
fn an_exclamation_mark_removes_a_property() {
    let stdout = |args: &[&str], compat| {
        let output = peersim(&[&[CONFIG], args].concat(), compat);
        assert!(output.status.success(), "{output:?}");
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
    };
    let plain = stdout(&[], "").0;
    let without = stdout(&["!control.avgo", "!control.none"], "");
    assert_eq!(without.0, "\n\n\n");
    assert!(without.1.contains("ConfigProperties: Property 'control.avgo' removed.\n"), "{}", without.1);
    let warning = "ConfigProperties: no property to remove: control.none\n";
    assert!(without.1.contains(warning), "{}", without.1);
    let failed = peersim(&["--quiet", CONFIG, "control.avgo=Nothing", "!control.none"], "");
    assert!(failed.stderr.starts_with(warning.as_bytes()), "{failed:?}");
    // the order counts
    assert_eq!(stdout(&["x=1", "!x", "control.avgo", "!control.avgo", "control.avgo=AverageObserver"], "").0, plain);
    // comments of java.util.Properties
    assert_eq!(stdout(&["!control.avgo\nx=1"], "").0, plain);
    let java = stdout(&["!control.avgo", "!control.none", "!a=1"], "1.0.5");
    assert_eq!(java.0, plain);
    assert!(java.1.contains("Property '!control.avgo' set.\n") && !java.1.contains("remove"), "{}", java.1);
    for wrong in ["!", "!network.size=3", "!network.size 3"] {
        let output = peersim(&[CONFIG, wrong], "");
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("name of the property to remove"), "{output:?}");
    }
}

#[test]
fn quiet_keeps_warnings_and_errors() {
    let delayed = concat!(env!("CARGO_MANIFEST_DIR"), "/../../oracle/corpus/configs/ed_basic.txt");
    for compat in ["", "1.0.5"] {
        for config in [CONFIG, delayed] {
            let output = peersim(&["--quiet", config], compat);
            assert!(output.status.success());
            assert_eq!(output.stdout, peersim(&[config], compat).stdout);
            assert_eq!(String::from_utf8_lossy(&output.stderr), "");
        }
    }
    let stderr = |args: &[&str]| {
        let output = peersim(&[&["--quiet", CONFIG], args].concat(), "");
        String::from_utf8(output.stderr).unwrap()
    };
    assert_eq!(
        stderr(&["network.sise=3"]),
        "peersim: warning: nothing read the property network.sise, so it had no effect\n"
    );
    assert!(stderr(&["control.avgo.protocol=none"]).contains("protocol.none"));
    assert_eq!(stderr(&["a=\\u12"]), "ConfigProperties: java.lang.IllegalArgumentException: Malformed \\uxxxx encoding.\n");
    assert!(stderr(&["a/b"]).starts_with("cannot read configuration file: a/b: "));
    assert!(peersim(&["--quiet=1", CONFIG], "").status.code() == Some(2));
}
