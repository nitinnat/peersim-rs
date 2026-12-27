use std::process::{Command, Output};

const CONFIG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../oracle/corpus/configs/cd_basic.txt"
);

fn check(compat: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_checkconfig"))
        .args(args)
        .env("PEERSIM_COMPAT", compat)
        .output()
        .unwrap()
}

fn errors(output: &Output) -> Vec<&str> {
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with("Warning: "))
        .collect()
}

#[test]
fn checks_first_range_value_and_reports_multiple_control_errors() {
    let args = [
        "random.seed=1",
        "range.a=simulation.cycles;10,20",
        "range.b=network.size;2,3",
        "simulation.experiments=0",
        "control.a=MissingA",
        "control.b=MissingB",
    ];
    for (compat, code) in [("", 1), ("1.0.5", 0)] {
        let output = check(compat, &args);
        assert_eq!(output.status.code(), Some(code));
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("Warning: Property network.initialCapacity = 2 (DEFAULT)"));
        assert!(stdout.contains("Error: Parameter \"control.a\": Class MissingA not found"));
        assert!(stdout.contains("Error: Parameter \"control.b\": Class MissingB not found"));
    }
}

#[test]
fn names_an_unreadable_configuration_file() {
    let fixed = check("", &["missing.txt"]);
    assert_eq!(fixed.status.code(), Some(1));
    assert!(errors(&fixed)[0].starts_with("Error: cannot read configuration file: missing.txt: "));
    assert!(check("1.0.5", &["missing.txt"]).status.success());
}

#[test]
fn every_reported_error_fails_the_check() {
    let valid = check("", &[CONFIG]);
    assert!(valid.status.success());
    assert!(errors(&valid).is_empty());

    let cases = [
        (
            &["network.size=1 +", "control.avgo=Missing"][..],
            &[
                r#"Error: Parameter "network.size": syntax error in "1 +""#,
                r#"Error: Parameter "control.avgo": Class Missing not found"#,
            ][..],
            0,
        ),
        (
            &["protocol.lnk=Missing", "protocol.avg=Missing", "control.avgo=Missing"],
            &[
                r#"Error: Parameter "protocol.avg": Class Missing not found"#,
                r#"Error: Parameter "control.avgo": Class Missing not found"#,
                r#"Error: Parameter "protocol.lnk": Class Missing not found"#,
            ],
            1,
        ),
        (
            &["init.lin=Missing", "control.avgo.step=0", "control.b=Missing"],
            &[
                r#"Error: Parameter "init.lin": Class Missing not found"#,
                r#"Error: Parameter "control.avgo": "step" must be >= 1"#,
                r#"Error: Parameter "control.b": Class Missing not found"#,
            ],
            1,
        ),
        (
            &["network.size=-5"],
            &["Error: java.lang.NegativeArraySizeException: -5"],
            1,
        ),
        (
            &["include.protocol=x"],
            &[r#"Error: Parameter "include.protocol": protocol.x is not defined."#],
            1,
        ),
        (
            &["range.a=N", "range.b=N;1:abc", "range.c=N;", "range.d=N;5:1", "control.avgo=Missing"],
            &[
                r#"Error: Parameter "range.a": should be formatted as <parameter>;<value list>"#,
                r#"Error: Parameter "range.b": cannot evaluate "1:abc""#,
                r#"Error: Parameter "range.c": should be formatted as <parameter>;<value list>"#,
                r#"Error: Parameter "range.d": has no values (a range has to go up, as in 1:10|3)"#,
                r#"Error: Parameter "control.avgo": Class Missing not found"#,
            ],
            1,
        ),
    ];
    for (overrides, expected, compat) in cases {
        let args = [&[CONFIG], overrides].concat();
        let output = check("", &args);
        assert_eq!(output.status.code(), Some(1), "{overrides:?}");
        assert_eq!(errors(&output), expected);
        assert_eq!(check("1.0.5", &args).status.code(), Some(compat));
    }
}

#[test]
fn finds_errors_that_show_up_when_an_initializer_runs() {
    let output = Command::new(env!("CARGO_BIN_EXE_checkconfig"))
        .env("PEERSIM_COMPAT", "")
        .args(["simulation.cycles=1", "network.size=3", "protocol.l=IdleProtocol"])
        .args(["init.a=LinearDistribution", "init.a.protocol=l", "init.a.max=1"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(errors(&output).len(), 1, "{output:?}");
}

#[test]
fn runs_no_control_and_touches_no_file() {
    let directory = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("checkconfig");
    let old = ["final00000000.graph", "init00000000.graph", "init.stream"];
    let files = || {
        let mut files: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| (path.clone(), std::fs::read_to_string(path).unwrap()))
            .collect();
        files.sort();
        files
    };
    for duration in ["simulation.cycles=3", "simulation.endtime=3"] {
        for existing in [true, false] {
            let _ = std::fs::remove_dir_all(&directory);
            std::fs::create_dir_all(&directory).unwrap();
            if existing {
                for name in old {
                    std::fs::write(directory.join(name), "result").unwrap();
                }
            }
            let before = files();
            let run = |compat, extra: &[&str]| {
                Command::new(env!("CARGO_BIN_EXE_checkconfig"))
                    .current_dir(&directory)
                    .env("PEERSIM_COMPAT", compat)
                    .args([duration, "random.seed=1", "network.size=3", "protocol.l=IdleProtocol"])
                    .args(["init.a=WireKOut", "init.a.protocol=l", "init.a.k=1"])
                    .args(["init.b=GraphPrinter", "init.b.protocol=l", "init.b.outf=init"])
                    .args(["control.a=GraphPrinter", "control.a.protocol=l", "control.a.outf=final"])
                    .args(["control.a.at=-1", "control.a.FINAL"])
                    .args(["control.b=DegreeStats", "control.b.protocol=l"])
                    .args(["control.b.step=1", "control.b.FINAL"])
                    .args(extra)
                    .output()
                    .unwrap()
            };
            let output = run("", &[]);
            assert!(output.status.success(), "{output:?}");
            assert!(errors(&output).is_empty(), "{output:?}");
            // the constructor of this class opens a file
            let stream = ["init.stream=java.io.PrintStream"];
            let output = run("", &stream);
            assert_eq!(output.status.code(), Some(1));
            assert_eq!(errors(&output).len(), 1, "{output:?}");
            assert!(errors(&output)[0].contains("java.io.PrintStream cannot be cast"));
            assert_eq!(files(), before);

            run("1.0.5", &[]);
            run("1.0.5", &stream);
            let after = files();
            assert_eq!(after.len(), old.len());
            assert!(after.iter().all(|(_, text)| text != "result"));
        }
    }
}

#[test]
fn the_duration_is_checked_and_can_be_referred_to() {
    for (duration, code) in [("2", 0), ("1 +", 1)] {
        for engine in ["cycles", "endtime"] {
            let output = check(
                "",
                &[
                    &format!("simulation.{engine}={duration}"),
                    &format!("network.size=2 + 0*simulation.{engine}"),
                    &format!("network.initialCapacity=simulation.{engine}"),
                    "protocol.p=IdleProtocol",
                ],
            );
            assert_eq!(output.status.code(), Some(code), "{output:?}");
        }
    }
}

#[test]
fn a_wiring_method_needs_no_class() {
    let config = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../oracle/corpus/configs/wire_bymethod.txt"
    );
    let fixed = check("", &[config]);
    assert!(fixed.status.success(), "{fixed:?}");
    assert!(errors(&fixed).is_empty());
    assert_eq!(check("1.0.5", &[config]).status.code(), Some(1));
}

#[test]
fn both_commands_print_their_usage() {
    for (name, path) in [
        ("checkconfig", env!("CARGO_BIN_EXE_checkconfig")),
        ("rangesim", env!("CARGO_BIN_EXE_rangesim")),
    ] {
        let run = |compat, args: &[&str]| {
            Command::new(path)
                .args(args)
                .env("PEERSIM_COMPAT", compat)
                .output()
                .unwrap()
        };
        let jobs = if name == "rangesim" { " [--quiet] [--jobs N] [--results FILE.csv|FILE.jsonl] [--results-format csv|jsonl]" } else { "" };
        let usage = format!("usage: {name}{jobs} <config> [key=value ...] [!key ...]\n");
        for flag in ["--help", "-h"] {
            let output = run("", &[flag]);
            assert_eq!(output.status.code(), Some(0));
            assert_eq!(output.stdout, usage.as_bytes());
            assert!(output.stderr.is_empty());
        }
        let output = run("", &[]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, usage.as_bytes());

        let output = run("2", &[CONFIG]);
        assert_eq!(output.status.code(), Some(2));
        let message = format!("{name}: PEERSIM_COMPAT must be 1.0.5 or unset\n");
        assert_eq!(output.stderr, message.as_bytes());

        let java = if name == "rangesim" { 101 } else { 0 };
        for args in [&["--help"][..], &[]] {
            assert_eq!(run("1.0.5", args).status.code(), Some(java));
        }
    }
}

#[test]
fn names_a_wrong_protocol_of_a_library_control() {
    let config = concat!(env!("CARGO_MANIFEST_DIR"), "/../peersim-protocols/configs/kademlia_churn.txt");
    let wrong = ["control.load.protocol=net", "control.churn.init.0.protocol=udp"];
    let output = check("", &[&[config, "network.size=10"], &wrong[..]].concat());
    assert_eq!(output.status.code(), Some(1));
    let expected = [
        r#"Error: Parameter "control.churn.init.0.protocol": udp is of class UniformRandomTransport, not Kademlia"#,
        r#"Error: Parameter "control.load.protocol": net is of class UnreliableTransport, not Kademlia"#,
    ];
    assert_eq!(errors(&output), expected);
    let output = check("", &[config, "network.size=10", "init.join=ChordInit"]);
    let expected = r#"Error: Parameter "init.join.protocol": dht is of class Kademlia, not Chord"#;
    assert_eq!(errors(&output), [expected]);
}

#[test]
fn accepts_the_examples_of_the_protocol_library() {
    let configs = concat!(env!("CARGO_MANIFEST_DIR"), "/../peersim-protocols/configs");
    let mut checked = 0;
    for file in std::fs::read_dir(configs).unwrap() {
        let output = check("", &[file.unwrap().path().to_str().unwrap(), "network.size=100"]);
        assert!(output.status.success() && errors(&output).is_empty(), "{output:?}");
        checked += 1;
    }
    assert!(checked >= 2);
}

#[test]
fn a_removal_of_nothing_is_named() {
    let config = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf");
    let output = check("", &[config, "!none", "!control.o"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Warning: no property to remove: none\n"), "{output:?}");
}
