use peersim_core::cli::Stock;
use peersim_core::results::{self, Table};
use peersim_core::{Properties, Value};
use peersim_range::sweep;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf");

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("peersim-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rangesim(dir: &Path, compat: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rangesim"))
        .env("PEERSIM_COMPAT", compat)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

/// Writes what the API returns, as `rangesim` does.
fn api(path: &Path, args: &[&str], compat: bool) {
    let properties = Properties::from_args(args, compat).unwrap().properties;
    let mut table = None;
    sweep::points::<Stock>(properties, 4, |point| {
        let (names, params): (Vec<_>, Vec<_>) = point.params.into_iter().unzip();
        let table = table.get_or_insert_with(|| Table::create(path, &names).unwrap());
        point.outcome.rows.iter().for_each(|row| table.write(&params, row));
        ControlFlow::Continue(())
    })
    .unwrap();
    table.unwrap().finish().unwrap();
}

#[test]
fn every_way_to_run_a_sweep_gives_the_same_table() {
    let dir = dir("same");
    // the second range of N counts, and the points with an unknown class fail
    let args = [CONFIG, "range.a=N;3", "range.c=N;2,4", "order.range=a b c", "range.b=control.o;VectorObserver,Nothing"];
    for (compat, mode) in [("", false), ("1.0.5", true)] {
        let plain = rangesim(&dir, compat, &args);
        for extension in ["csv", "jsonl"] {
            let mut files = Vec::new();
            for jobs in ["1", "3"] {
                let name = format!("{jobs}.{extension}");
                let output =
                    rangesim(&dir, compat, &[&["--results", &name, "--jobs", jobs], &args[..]].concat());
                assert_eq!(output, plain);
                files.push(std::fs::read_to_string(dir.join(name)).unwrap());
            }
            let path = dir.join(format!("api.{extension}"));
            api(&path, &args, mode);
            files.push(std::fs::read_to_string(path).unwrap());
            assert_eq!(files[0], files[1]);
            assert_eq!(files[0], files[2]);
        }
    }
    let csv = std::fs::read_to_string(dir.join("1.csv")).unwrap();
    let mut lines = csv.lines();
    assert_eq!(
        lines.next(),
        Some("experiment,control.o,N,time,control,final,min,max,n,average,variance,min_count,max_count")
    );
    assert_eq!(lines.next(), Some("1,VectorObserver,2,0,control.o,0,1.0,2.0,2,1.5,0.5,1,1"));
    let rows = results::read(dir.join("1.jsonl")).unwrap();
    assert_eq!(rows.len(), 2 * 2 * 3);
    assert_eq!(rows[11][0], ("experiment".into(), Value::Int(2)));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The values that a table has for the ranges, from the command and from the API.
fn parameters(dir: &Path, compat: &str, args: &[&str]) -> String {
    let output = rangesim(dir, compat, &[&["--results", "p.csv"], args].concat());
    assert!(output.status.success(), "{output:?}");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("rror"), "{output:?}");
    api(&dir.join("a.csv"), args, !compat.is_empty());
    let [table, api] = ["p.csv", "a.csv"].map(|name| std::fs::read_to_string(dir.join(name)).unwrap());
    assert_eq!(table, api);
    let rows = table.lines().skip(1).filter(|row| row.contains(",0,control.o,"));
    let cells = rows.map(|row| row.split(",0,control.o,").next().unwrap().split_once(',').unwrap().1);
    cells.collect::<Vec<_>>().join(" ")
}

#[test]
fn tables_have_the_values_of_expressions() {
    let dir = dir("expressions");
    let base = [CONFIG, "simulation.experiments=1", "include.range=a b", "order.range=a b", "N=2", "MS=3"];
    for compat in ["", "1.0.5"] {
        let values = |a, b| parameters(&dir, compat, &[&base[..], &[a, b]].concat());
        assert_eq!(values("range.a=N;2*MS,7,MS/2.0", "range.b=X;1"), "6,1 7,1 1.5,1");
        // the other range counts too
        assert_eq!(values("range.a=MS;1,2", "range.b=N;2*MS"), "1,2 2,4");
        assert_eq!(values("range.a=control.o;VectorObserver", "range.b=X;a b"), "VectorObserver,a b");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bad_results_file_stops_the_sweep_before_it_starts() {
    let dir = dir("bad");
    for (file, status) in [("none/x.csv", 1), ("x.txt", 1), ("", 2), ("--results-format=csv", 1)] {
        let output = rangesim(&dir, "", &["--results", file, CONFIG]);
        assert_eq!(output.status.code(), Some(status), "{file}");
        assert!(output.stdout.is_empty());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn points_come_in_order_write_files_in_order_and_can_be_stopped() {
    let dir = dir("points");
    let base = dir.join("v").display().to_string();
    let outf = format!("control.d.outf={base}");
    let args = [
        CONFIG,
        "simulation.experiments=1",
        "include.range=a",
        "range.a=N;300,200,100,5,4,3,2",
        "control.d=ValueDumper",
        "control.d.protocol=avg",
        "control.d.at=1",
        &outf,
    ];
    let properties = Properties::from_args(&args, false).unwrap().properties;
    let mut sizes = Vec::new();
    sweep::points::<Stock>(properties, 7, |point| {
        assert_eq!(point.outcome.result, Ok(()));
        sizes.push(point.params[0].1.clone());
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(sizes, [300, 200, 100, 5, 4, 3, 2].map(Value::Int));
    let last = std::fs::read_to_string(format!("{base}00000000.vec")).unwrap();
    assert_eq!(last.lines().count(), 2);

    // points that started before the end still count
    let args = [CONFIG, "simulation.experiments=100000", "include.range=a", "range.a=N;4,2"];
    let properties = Properties::from_args(&args, false).unwrap().properties;
    let mut numbers = Vec::new();
    sweep::points::<Stock>(properties, 2, |point| {
        if numbers.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        numbers.push(point.outcome.rows[0].experiment);
        ControlFlow::Break(())
    })
    .unwrap();
    assert!((2..200_000).contains(&numbers.len()), "{}", numbers.len());
    assert!(numbers.iter().enumerate().all(|(i, n)| *n == i as i32 / 2 + 1));
    std::fs::remove_dir_all(dir).unwrap();
}
