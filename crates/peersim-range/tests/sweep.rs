use std::io::{BufRead, BufReader};
use std::process::{Command, Output, Stdio};

fn sweep(overrides: &[&str]) -> Output {
    sweep_in_mode("", overrides)
}

fn sweep_in_mode(compat: &str, overrides: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rangesim"))
        .env("PEERSIM_COMPAT", compat)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf"))
        .args(overrides)
        .output()
        .unwrap()
}

#[test]
fn sweeps_in_java_order_with_java_seeds_and_timed_output() {
    let result = sweep(&[]);
    assert!(result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    let seeds: Vec<_> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("Random seed: "))
        .collect();
    assert_eq!(
        seeds,
        [
            "-5106534569952410475",
            "-167885730524958550",
            "4672433029010564658",
            "-7216359497931550918",
            "-3581075550420886390",
            "-2298228485105199876",
            "-5237980416576129062",
            "1326634973105178603",
        ]
    );
    let mut lines = stdout.lines();
    for exp in [1, 2] {
        for unused in ["0.5", "1.0"] {
            for (size, stats) in [
                (2, "1.0 2.0 2 1.5 0.5 1 1"),
                (4, "1.0 4.0 4 2.5 1.6666666666666665 1 1"),
            ] {
                for _ in 0..3 {
                    assert_eq!(lines.next(), Some(""));
                }
                for time in 0..3 {
                    assert_eq!(lines.next(), Some(format!("control.o: EXP {exp} UNUSED {unused} N {size} TIME {time}  {stats}").as_str()));
                }
            }
        }
    }
    assert_eq!(lines.next(), None);
}

#[test]
fn continues_after_a_failed_child_and_honors_command_line_overrides() {
    let overrides = [
        "simulation.experiments=1",
        "include.range=a",
        "range.a=simulation.endtime;-1,2",
        "N=2",
    ];
    let summary = "rangesim: 1 of 2 runs failed, the first at EXP 1 simulation.endtime -1";
    for (compat, code) in [("", 1), ("1.0.5", 0)] {
        let result = sweep_in_mode(compat, &overrides);
        assert_eq!(result.status.code(), Some(code));
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(stderr.contains("No negative values are allowed"));
        assert_eq!(stderr.matches("Experiment: ").count(), 2);
        assert_eq!(stderr.lines().last() == Some(summary), compat.is_empty());
        let stdout = String::from_utf8(result.stdout).unwrap();
        assert!(stdout.contains("control.o: EXP 1 simulation.endtime 2 TIME 1"));
    }
}

#[test]
fn an_empty_range_is_an_error_wherever_it_stands() {
    let full = "=network.size;1,2";
    for (name, others, java) in [
        ("range.a", vec![], 0),
        ("range.a", vec!["range.b"], 0),
        ("range.b", vec!["range.a"], 1),
        ("range.b", vec!["range.a", "range.c"], 1),
        ("range.c", vec!["range.a", "range.b"], 1),
    ] {
        for values in ["1000:100|-300", "5:1", ","] {
            let run = |compat| {
                let output = Command::new(env!("CARGO_BIN_EXE_rangesim"))
                    .env("PEERSIM_COMPAT", compat)
                    .args(["random.seed=1", "simulation.cycles=1", "protocol.p=IdleProtocol"])
                    .arg(format!("{name}=network.size;{values}"))
                    .args(others.iter().map(|other| format!("{other}{full}")))
                    .output()
                    .unwrap();
                assert!(output.stdout.is_empty());
                (output.status.code(), String::from_utf8(output.stderr).unwrap())
            };
            let (code, stderr) = run("");
            let error = format!(
                "Error: Parameter \"{name}\": has no values (a range has to go up, as in 1:10|3)"
            );
            assert_eq!((code, stderr.lines().last()), (Some(1), Some(error.as_str())));
            let (code, stderr) = run("1.0.5");
            assert_eq!(code, Some(java));
            assert!(!stderr.contains("Error: "));
        }
    }
}

#[test]
fn timed_cycle_observer_uses_cycle_clock() {
    let result = sweep(&[
        "simulation.cycles=3",
        "simulation.experiments=1",
        "include.range=",
        "N=2",
        "simulation.nodefaultcycle",
    ]);
    assert!(result.status.success());
    let stdout = String::from_utf8(result.stdout).unwrap();
    let times: Vec<_> = stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix("control.o: EXP 1 TIME ")
                .and_then(|line| line.split_whitespace().next())
        })
        .collect();
    assert_eq!(times, ["0", "1", "2"]);
}

#[test]
fn unreadable_configuration_file_stops_the_sweep() {
    let sweep = |compat| {
        Command::new(env!("CARGO_BIN_EXE_rangesim"))
            .arg("missing.txt")
            .env("PEERSIM_COMPAT", compat)
            .output()
            .unwrap()
    };
    let fixed = sweep("");
    assert_eq!(fixed.status.code(), Some(1));
    let stderr = String::from_utf8(fixed.stderr).unwrap();
    assert!(stderr.contains("cannot read configuration file: missing.txt: "));
    assert!(sweep("1.0.5").status.success());
}

#[test]
fn reports_overrides_that_no_run_reads() {
    let overrides = [
        "simulation.experiments=1",
        "include.range=c d",
        "range.c=LABEL;1,2",
        "range.d=include.control;o,o e",
        "control.e=SingleValueObserver",
        "control.e.protocol=avg",
        "control.e.step=1",
        "N=2",
        "network.sise=5",
    ];
    let warnings = |compat, extra: &[&str]| {
        let result = sweep_in_mode(compat, &[&overrides, extra].concat());
        let stderr = String::from_utf8(result.stderr).unwrap();
        let warnings: Vec<_> = stderr.lines().filter(|l| l.contains("warning")).collect();
        (result.status.code(), warnings.join("\n"))
    };
    let unread = |names: &[&str]| {
        let warning = |name| format!("rangesim: warning: nothing read the property {name}, so it had no effect");
        (Some(0), names.iter().map(warning).collect::<Vec<_>>().join("\n"))
    };
    assert_eq!(warnings("", &[]), unread(&["LABEL", "network.sise"]));
    // also if the property has another value elsewhere, and once for two ranges
    let set = ["LABEL=0", "init.v.unused=0", "range.d=LABEL;3,4"];
    assert_eq!(warnings("", &set), unread(&["LABEL", "init.v.unused", "network.sise"]));
    assert_eq!(warnings("1.0.5", &[]), (Some(0), String::new()));
    let failing = ["include.range=c e", "range.e=simulation.endtime;-1,2"];
    assert_eq!(warnings("", &failing), (Some(1), String::new()));
}

#[test]
fn reports_swept_properties_of_the_file_that_no_run_reads() {
    let config = std::env::temp_dir().join(format!("peersim-{}-swept.conf", std::process::id()));
    let text = include_str!("sweep.conf");
    std::fs::write(&config, format!("{text}\nUNUSED 3\nOTHER 3\n")).unwrap();
    let [fixed, compat] = ["", "1.0.5"].map(|compat| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rangesim"));
        let output = command.env("PEERSIM_COMPAT", compat).arg(&config).output().unwrap();
        assert!(output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        stderr.lines().filter(|l| l.contains("warning")).map(String::from).collect::<Vec<_>>()
    });
    assert_eq!(fixed, ["rangesim: warning: nothing read the property UNUSED, so it had no effect"]);
    assert!(compat.is_empty());
    std::fs::remove_file(config).unwrap();
}

#[test]
fn prints_its_version() {
    let run = |program: &str, compat| {
        Command::new(program).arg("--version").env("PEERSIM_COMPAT", compat).output().unwrap()
    };
    for (program, name) in [
        (env!("CARGO_BIN_EXE_rangesim"), "rangesim"),
        (env!("CARGO_BIN_EXE_checkconfig"), "checkconfig"),
    ] {
        let output = run(program, "");
        let expected = format!("{name} {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!((output.status.code(), output.stdout), (Some(0), expected.into_bytes()));
        // a property for Java
        let output = run(program, "1.0.5");
        assert!(!output.stdout.starts_with(name.as_bytes()));
    }
}

#[test]
fn the_number_of_jobs_does_not_change_the_output() {
    let overrides = [
        "simulation.experiments=20",
        "include.range=c",
        "range.c=N;500,-1,3,40",
        "network.sise=5",
    ];
    for compat in ["", "1.0.5"] {
        let run = |jobs| {
            let result = Command::new(env!("CARGO_BIN_EXE_rangesim"))
                .env("PEERSIM_COMPAT", compat)
                .args([jobs, concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf")])
                .args(overrides)
                .output()
                .unwrap();
            (result.status.code(), result.stdout, result.stderr)
        };
        let expected = run("--jobs=1");
        assert_eq!(expected.0, Some(compat.is_empty().into()));
        assert!(run("--jobs=7") == expected);
    }
}

#[test]
fn jobs_must_be_a_positive_number() {
    for jobs in ["--jobs=0", "--jobs=x", "--jobs"] {
        let result = Command::new(env!("CARGO_BIN_EXE_rangesim")).arg(jobs).output().unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert_eq!(result.stderr, b"rangesim: --jobs needs a positive number\n");
    }
}

#[test]
fn a_closed_stdout_stops_the_sweep() {
    let mut sweep = Command::new(env!("CARGO_BIN_EXE_rangesim"))
        .args(["--jobs=3", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf")])
        .args(["simulation.experiments=1000000000", "N=2"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(sweep.stdout.take().unwrap());
    stdout.read_line(&mut String::new()).unwrap();
    drop(stdout);
    assert_eq!(sweep.wait().unwrap().code(), Some(1));
}

#[test]
fn sweeps_the_protocol_library() {
    let output = Command::new(env!("CARGO_BIN_EXE_rangesim"))
        .env("PEERSIM_COMPAT", "")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../peersim-protocols/configs/kademlia.txt"))
        .args(["network.size=100", "range.k=protocol.dht.k;2,4"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("protocol.dht.k 2 ") && stdout.contains("protocol.dht.k 4 "), "{stdout}");
}

#[test]
fn the_note_on_jvm_options_comes_before_an_error_of_the_seed() {
    for compat in ["", "1.0.5"] {
        for (setting, error) in [
            ("random=1", "Exception in thread"),
            ("random.seed=1+", "rangesim: "),
        ] {
            let result = sweep_in_mode(compat, &["jvm.options=-Xmx1g", setting]);
            assert_eq!(result.status.code(), Some(1));
            let stderr = String::from_utf8(result.stderr).unwrap();
            let note = stderr.find("rangesim: jvm.options applies only to Java");
            let error = stderr.rfind(error);
            assert!(note.is_some() && note < error, "{setting}: {stderr}");
        }
    }
}

#[test]
fn quiet_sweeps_name_the_points_with_errors() {
    let quiet = |compat, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_rangesim"))
            .env("PEERSIM_COMPAT", compat)
            .args(["--quiet", "--jobs=3", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf")])
            .args(args)
            .output()
            .unwrap();
        (output.stdout, String::from_utf8(output.stderr).unwrap())
    };
    for compat in ["", "1.0.5"] {
        // nothing reads the property that range.b sweeps
        let args = ["!range.b", "!order.range"];
        assert_eq!(quiet(compat, &args), (sweep_in_mode(compat, &args).stdout, String::new()));
    }
    let one = ["N=2", "simulation.experiments=1", "include.range=a", "order.range=a"];
    let failing = [&one[..], &["range.a=control.o;VectorObserver,Nothing,VectorObserver"]].concat();
    let (stdout, stderr) = quiet("", &failing);
    assert_eq!(stdout, sweep(&failing).stdout);
    let lines: Vec<_> = stderr.lines().collect();
    assert_eq!(lines[0], "Experiment: EXP 1 control.o Nothing ");
    assert!(lines[1].contains("Nothing"), "{stderr}");
    assert!(lines.last().unwrap().starts_with("rangesim: 1 of 3 runs failed"), "{stderr}");
    assert_eq!(stderr.matches("Experiment:").count(), 1);

    let (_, stderr) = quiet("", &["network.sise=3", "!none", "!range.b", "!order.range"]);
    assert_eq!(
        stderr,
        "rangesim: warning: nothing sets the property none, so !none had no effect\n\
         rangesim: warning: nothing read the property network.sise, so it had no effect\n"
    );
}

#[test]
fn removed_ranges_are_not_swept() {
    let all = String::from_utf8(sweep(&[]).stdout).unwrap();
    assert!(all.contains(" UNUSED 0.5 "));
    let output = sweep(&["!range.b", "!order.range"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("UNUSED") && stdout.contains(" N 4 "), "{stdout}");
    // a comment in Java
    let compat = sweep_in_mode("1.0.5", &["!range.b", "!order.range"]);
    assert_eq!(compat.stdout, sweep_in_mode("1.0.5", &[]).stdout);
}
