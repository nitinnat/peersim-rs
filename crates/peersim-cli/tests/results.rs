use std::path::Path;
use std::process::{Command, Output};

const CONFIG: &str = "
random.seed 1
simulation.cycles 3
network.size 10
protocol.v SingleValueHolder
init.v LinearDistribution
init.v.protocol v
init.v.max 10
init.v.min 1
control.o SingleValueObserver
control.o.protocol v
control.late ValueDumper
control.late.protocol v
control.late.at 2
";

fn start(program: &str, dir: &Path, compat: &str, args: &[&str]) -> Output {
    Command::new(program)
        .current_dir(dir)
        .env("PEERSIM_COMPAT", compat)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn results_and_plots() {
    let dir = std::env::temp_dir().join(format!("peersim-{}-plots", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config"), CONFIG).unwrap();
    let peersim = |compat, args: &[&str]| start(env!("CARGO_BIN_EXE_peersim"), &dir, compat, args);
    let plot = |args: &[&str]| start(env!("CARGO_BIN_EXE_peersim-plot"), &dir, "", args);
    let content = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();

    for compat in ["", "1.0.5"] {
        let plain = peersim(compat, &["config"]);
        assert!(plain.status.success());
        assert_eq!(peersim(compat, &["--results", "r.csv", "config"]), plain);
        assert_eq!(peersim(compat, &["--results=r.jsonl", "--trace-out", "t", "config"]).stdout, plain.stdout);
        let rows = content("r.csv");
        assert_eq!(rows.lines().count(), 1 + 3 + 10);
        assert!(rows.contains("\n1,2,control.late,,,,,,,,9,10.0\n"), "{rows}");
        assert_eq!(content("r.jsonl").lines().count(), 3 + 10);
    }
    assert_eq!(peersim("", &["--results", "r.txt", "config"]).status.code(), Some(2));

    let drawn = plot(&["r.csv"]);
    assert_eq!(String::from_utf8_lossy(&drawn.stdout), "r.svg\n");
    let svg = content("r.svg");
    assert!(svg.contains("min, average, max of control.o"), "{svg}");
    assert_eq!(svg.matches("<polyline").count(), 3);

    let args = ["--x", "node", "--y=value", "--where", "control=control.late", "--log", "--out", "n.svg", "r.jsonl"];
    assert!(plot(&args).status.success());
    let svg = content("n.svg");
    assert_eq!(svg.matches("<polyline").count(), 1);
    assert_eq!(svg.matches("<circle").count(), 10);

    for (args, status) in [
        (&["--y", "missing", "r.csv"][..], 1),
        (&["none.csv"], 1),
        (&[], 2),
        (&["--z", "1", "r.csv"], 2),
    ] {
        assert_eq!(plot(args).status.code(), Some(status), "{args:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn plots_average_seeds_and_split_by_parameter() {
    let dir = std::env::temp_dir().join(format!("peersim-{}-sweep", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut table = String::from("experiment,k,random.seed,time,control,m\n");
    for k in [2, 4] {
        for seed in 1..=3 {
            for time in [0, 1] {
                table += &format!("1,{k},{seed},{time},control.o,{}\n", k * 10 + seed + 100 * time);
            }
        }
    }
    std::fs::write(dir.join("s.csv"), table).unwrap();
    let plot = |args: &[&str]| {
        let output = start(env!("CARGO_BIN_EXE_peersim-plot"), &dir, "", args);
        assert!(output.status.success(), "{output:?}");
        std::fs::read_to_string(dir.join("s.svg")).unwrap()
    };
    let over_time = plot(&["s.csv"]);
    assert!(over_time.contains("mean of up to 3 runs"));
    assert!(over_time.contains(">k=2<") && over_time.contains(">k=4<"));
    let over_k = plot(&["--x", "k", "s.csv"]);
    assert!(over_k.contains("at the end of the run, mean of up to 3 runs"));
    assert_eq!(over_k.matches("<polyline").count(), 1);
    // 122 and 142 lie between the grid lines 120 and 145, at pixels 384 and 64
    assert!(over_k.contains("points=\"76.0,358.4 736.0,102.4\""), "{over_k}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The circles of a chart, each as its position.
fn circles(svg: &str) -> Vec<(f64, f64)> {
    let number = |text: &str, name: &str| -> f64 {
        text.split_once(&format!("{name}=\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
    };
    svg.lines().filter(|line| line.starts_with("<circle")).map(|c| (number(c, "cx"), number(c, "cy"))).collect()
}

#[test]
fn rows_at_different_times_are_averaged() {
    let dir = std::env::temp_dir().join(format!("peersim-{}-final", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let plot = |rows: &str| {
        std::fs::write(dir.join("f.csv"), format!("experiment,random.seed,time,control,m\n{rows}")).unwrap();
        let output = start(env!("CARGO_BIN_EXE_peersim-plot"), &dir, "", &["f.csv"]);
        assert!(output.status.success(), "{output:?}");
        circles(&std::fs::read_to_string(dir.join("f.svg")).unwrap())
    };
    let rows = |rows: &[(i32, i32, &str)]| -> String {
        rows.iter().map(|(seed, time, m)| format!("1,{seed},{time},o,{m}\n")).collect()
    };
    // the last rows are those of FINAL
    let ends = [(1, 10, "1"), (1, 20, "NaN"), (1, 97, "2"), (2, 10, "1"), (2, 20, "3"), (2, 100, "4")];
    let same = [(1, 10, "1"), (1, 20, "3"), (1, 100, "3")];
    assert_eq!(plot(&rows(&ends)), plot(&rows(&same)));
    // nothing but FINAL
    assert_eq!(plot(&rows(&[(1, 97, "2"), (2, 100, "4"), (3, 99, "6")])), plot(&rows(&[(1, 100, "4")])));
    // the first run ends early, and only then the points are of one run
    let early = [(1, 1, "1"), (1, 2, "2"), (2, 1, "3"), (2, 2, "4"), (2, 3, "5"), (2, 4, "6")];
    let means = [(1, 1, "2"), (1, 2, "3"), (1, 3, "5"), (1, 4, "6")];
    assert_eq!(plot(&rows(&early)), plot(&rows(&means)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn text_on_the_horizontal_axis_is_named() {
    let dir = std::env::temp_dir().join(format!("peersim-{}-text", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.csv"), "experiment,k,time,control,m\n1,200*MS,1,o,2\n").unwrap();
    let output = start(env!("CARGO_BIN_EXE_peersim-plot"), &dir, "", &["--x", "k", "t.csv"]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("k has no numbers") && error.contains("200*MS"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}
