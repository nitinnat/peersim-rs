use peersim_core::cli::{Components, Stock};
use peersim_core::results::{self, Format, Outcome, Table};
use peersim_core::{Control, Properties, Registry, Row, Sim, SimError, SimResult, SimRng, Value};
use std::path::PathBuf;

const BASE: &str = "
random.seed 1
simulation.cycles 2
network.size 6
protocol.lnk IdleProtocol
protocol.val SingleValueHolder
init.rnd WireKOut
init.rnd.protocol lnk
init.rnd.k 2
init.lin LinearDistribution
init.lin.protocol val
init.lin.max 6
init.lin.min 1
";

fn run<C: Components>(config: &str) -> Outcome {
    let mut properties = Properties::new();
    properties.load_parsed(&format!("{BASE}{config}")).unwrap();
    results::run::<C>(properties)
}

fn file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("peersim-{}-{name}", std::process::id()))
}

fn row(control: &str, values: &[(&str, Value)]) -> Row {
    Row {
        experiment: 1,
        time: 3,
        control: control.into(),
        is_final: false,
        values: values.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
    }
}

const STATS: &str = "min max n average variance min_count max_count";

#[test]
fn stock_observers_report_what_they_print() {
    let graph = "protocol lnk";
    let value = "protocol val";
    let cases = [
        ("example.aggregation.AverageObserver", value, STATS, 1),
        ("SingleValueObserver", value, STATS, 1),
        ("VectorObserver", value, STATS, 1),
        ("ValueDumper", value, "node value", 6),
        ("ValueDumper", "protocol val;list", "values", 1),
        ("DegreeStats", graph, STATS, 1),
        ("DegreeStats", "protocol lnk;method freq", "degree count", 1),
        ("DegreeStats", "protocol lnk;method list", "node degree", 6),
        ("Clustering", "protocol lnk;undir", STATS, 1),
        ("ConnectivityObserver", graph, "cluster size", 1),
        ("ConnectivityObserver", "protocol lnk;stats", STATS, 1),
        ("BallExpansion", "protocol lnk;n 1", "node distance count", 0),
        ("BallExpansion", "protocol lnk;stats", STATS, 1),
        ("GraphStats", "protocol lnk;undir;nc -1;nl -1", "clustering path_length", 1),
        ("GraphStats", "protocol lnk;nl 1", "path_length", 1),
        ("RandRemoval", graph, "nodes max_cluster clusters", 50),
        ("VectAngle", "protocol1 val;protocol2 val", "cosine norm1 norm2 angle", 1),
        ("example.loadbalance.LBObserver", value, "average max min zeros variance", 1),
    ];
    for (class, settings, columns, count) in cases {
        let mut config = format!("control.o {class}\ncontrol.o.at 1\n");
        for setting in settings.split(';') {
            config += &format!("control.o.{setting}\n");
        }
        let outcome = run::<Stock>(&config);
        assert_eq!(outcome.result, Ok(()), "{class} {settings}");
        if count > 0 {
            assert_eq!(outcome.rows.len(), count, "{class} {settings}");
        }
        assert!(!outcome.rows.is_empty(), "{class} {settings}");
        for row in &outcome.rows {
            assert_eq!((row.experiment, row.time, row.control.as_str()), (1, 1, "control.o"));
            let names: Vec<_> = row.values.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(names.join(" "), columns, "{class} {settings}");
            // norms and such are printed too, but a node's index is not
assert!(!row.is_final);
            for (name, value) in row.values.iter().filter(|(name, _)| !["node", "nodes", "distance", "values"].contains(&name.as_str())) {
                assert!(outcome.stdout.contains(&value.to_string()), "{class}: {name} {value}\n{}", outcome.stdout);
            }
        }
    }
    let quota = run::<Stock>(
        "protocol.b example.loadbalance.BasicBalance
         protocol.b.linkable lnk
         control.o example.loadbalance.QuotaObserver
         control.o.protocol b",
    );
    assert_eq!(quota.result, Ok(()));
    assert_eq!(quota.rows.len(), 2);
    let shown = run::<Stock>(
        "control.o example.loadbalance.LBObserver\ncontrol.o.protocol val\ncontrol.o.show_values\ncontrol.o.at 0",
    );
    assert_eq!(shown.rows.len(), 7);
    assert_eq!(shown.rows[6].get("value"), Some(&Value::Float(6.0)));
}

struct Mine;

struct Report;

impl<R: SimRng> Control<R> for Report {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.report("control.mine", [("text", "a,b".into()), ("square", (sim.time() * sim.time()).into())]);
        if sim.time() == 1 && sim.config.contains("fail") {
            return Err(SimError::illegal_argument("enough"));
        }
        assert!(sim.time() < 1 || !sim.config.contains("panic"), "a bug");
        Ok(false)
    }
}

impl Components for Mine {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.control("user.Report", |_, _| Ok(Box::new(Report)));
    }
}

#[test]
fn failures_keep_the_rows_and_come_back_as_errors() {
    let outcome = run::<Mine>("control.mine user.Report\nsimulation.experiments 2");
    let times: Vec<_> = outcome.rows.iter().map(|row| (row.experiment, row.time)).collect();
    assert_eq!(times, [(1, 0), (1, 1), (2, 0), (2, 1)]);

    let outcome = run::<Mine>("control.mine user.Report\nfail");
    assert_eq!(outcome.result, Err(SimError::illegal_argument("enough")));
    assert_eq!(outcome.rows.len(), 2);

    let outcome = run::<Mine>("control.mine user.Report\npanic");
    assert_eq!(outcome.result, Err(SimError::runtime("a bug")));

    let mut empty = Properties::new();
    empty.set("network.size", "1");
    assert!(results::run::<Stock>(empty).result.is_err());
}

#[test]
fn unread_overrides_are_returned() {
    let config = file("warn.conf");
    std::fs::write(&config, BASE).unwrap();
    let args = [config.to_str().unwrap(), "init.rnd.kk=3"];
    let outcome = results::run::<Stock>(Properties::from_args(&args, false).unwrap().properties);
    std::fs::remove_file(config).unwrap();
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.warnings.len(), 1);
    assert!(outcome.warnings[0].contains("init.rnd.kk"));
}

#[test]
fn the_log_is_returned() {
    let outcome = run::<Stock>("control.o SingleValueObserver\ncontrol.o.protocol val\ncontrol.o.step 1 +");
    assert!(outcome.result.is_err());
    assert!(outcome.stderr.contains("CDSimulator: running initializers\n"), "{}", outcome.stderr);
    assert!(outcome.stderr.contains("Was expecting one of"), "{}", outcome.stderr);
}

#[test]
fn set_override_takes_the_value_as_it_is() {
    let mut properties = Properties::new();
    properties.load_parsed(BASE).unwrap();
    properties.set_override("network.size", "7");
    properties.set_override("some.path", r"C:\new é");
    assert_eq!(properties.unread_overrides(), ["some.path"]);
    assert_eq!(properties.get("some.path"), Some(r"C:\new é"));
    let outcome = results::run::<Stock>(properties);
    assert_eq!((outcome.result, outcome.warnings), (Ok(()), vec![]));
}

fn cells(cells: &[(&str, Value)]) -> Vec<(String, Value)> {
    cells.iter().map(|(name, value)| (name.to_string(), value.clone())).collect()
}

#[test]
fn files_hold_controls_with_different_columns() {
    let rows = [
        row("control.a", &[("n", 1.into()), ("note", "two\nlines, \"quoted\"".into())]),
        row("control.a", &[("n", 2.into()), ("note", "plain".into())]),
        row("control.b", &[("time", 0.1.into()), ("x", f64::INFINITY.into())]),
        row("control.a", &[("n", 3.into())]),
    ];
    for extension in ["csv", "jsonl"] {
        let path = file(&format!("table.{extension}"));
        let mut table = Table::create(&path, &["n".into(), "time".into()]).unwrap();
        for row in &rows {
            table.write(&[7.into(), "p".into()], row);
        }
        table.finish().unwrap();
        if extension == "csv" {
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "experiment,n,time_,time,control,final,n_,note,time__,x\n\
                 1,7,p,3,control.a,0,1,\"two\nlines, \"\"quoted\"\"\",,\n\
                 1,7,p,3,control.a,0,2,plain,,\n\
                 1,7,p,3,control.b,0,,,0.1,Infinity\n\
                 1,7,p,3,control.a,0,3,,,\n"
            );
        }
        let read = results::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let leading = |control: &str| {
            cells(&[
                ("experiment", 1.into()),
                ("n", 7.into()),
                ("time_", "p".into()),
                ("time", 3.into()),
                ("control", control.into()),
                ("final", 0.into()),
            ])
        };
        assert_eq!(read.len(), 4);
        let first = cells(&[("n_", 1.into()), ("note", "two\nlines, \"quoted\"".into())]);
        assert_eq!(read[0], [leading("control.a"), first].concat());
        let third = cells(&[("time__", 0.1.into()), ("x", f64::INFINITY.into())]);
        assert_eq!(read[2], [leading("control.b"), third].concat());
    }
    assert!(Table::create(file("table.parquet"), &[]).is_err());
}

#[test]
fn rows_survive_the_way_through_json() {
    let row = row(
        "control.a",
        &[
            ("int", i64::MIN.into()),
            ("float", 6.818982766017909e-4.into()),
            ("whole", 5.0.into()),
            ("zero", (-0.0).into()),
            ("inf", f64::NEG_INFINITY.into()),
            ("text", "\u{0}\t\\ \"é\" 12".into()),
            ("digits", "12".into()),
            ("list", vec![1.5, 2.0, f64::INFINITY].into()),
            ("nested", vec![vec![1, 2], vec![]].into()),
            ("texts", vec!["a,]\"", "3"].into()),
        ],
    );
    assert_eq!(Row::from_json(&row.to_json()), Some(row));
}

#[test]
fn renamed_columns_stay_distinct() {
    let path = file("names.csv");
    let mut table = Table::create(&path, &[]).unwrap();
    table.write(&[], &row("control.a", &[("time", 1.into()), ("time_", 2.into())]));
    table.finish().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(text, "experiment,time,control,final,time_,time__\n1,3,control.a,0,1,2\n");
}

#[test]
fn the_run_after_the_simulation_is_marked() {
    let observer = "control.o SingleValueObserver\ncontrol.o.protocol val\ncontrol.o.FINAL\nsimulation.experiments 2";
    let marks = |config: &str| {
        let outcome = run::<Stock>(&format!("{observer}\n{config}"));
        assert_eq!(outcome.result, Ok(()));
        outcome.rows.iter().map(|row| (row.experiment, row.time, row.is_final)).collect::<Vec<_>>()
    };
    let cycles = [(1, 0, false), (1, 1, false), (1, 1, true), (2, 0, false), (2, 1, false), (2, 1, true)];
    assert_eq!(marks(""), cycles);
    for threads in ["", "simulation.threads 1", "simulation.threads 3"] {
        let mut properties = Properties::new();
        let config = format!(
            "random.seed 1
             simulation.endtime 25
             simulation.experiments 2
             network.size 40
             protocol.lnk IdleProtocol
             protocol.net UniformRandomTransport
             protocol.net.mindelay 1
             protocol.net.maxdelay 3
             protocol.val example.edaggregation.AverageED
             protocol.val.linkable lnk
             protocol.val.transport net
             protocol.val.step 5
             init.rnd WireKOut
             init.rnd.protocol lnk
             init.rnd.k 3
             init.lin LinearDistribution
             init.lin.protocol val
             init.lin.max 40
             init.lin.min 1
             init.sch CDScheduler
             init.sch.protocol val
             control.o ValueDumper
             control.o.protocol val
             control.o.list
             control.o.step 10
             control.o.FINAL
             {threads}"
        );
        properties.load_parsed(&config).unwrap();
        let outcome = results::run::<Stock>(properties);
        assert_eq!(outcome.result, Ok(()));
        let marks: Vec<_> = outcome.rows.iter().map(|row| (row.experiment, row.is_final)).collect();
        let experiment = |k| [(k, false), (k, false), (k, false), (k, true)];
        assert_eq!(marks, [experiment(1), experiment(2)].concat(), "{threads}");
        let first = outcome.rows[0].get("values").unwrap().to_string();
        assert!(first.starts_with("[1.0,2.0,3.0,"), "{first}");
    }
}

#[test]
fn lists_are_json_in_one_cell() {
    let rows = [
        row("control.a", &[("curve", vec![1.0, f64::NAN].into()), ("text", "[1,2".into())]),
        row("control.a", &[("curve", Vec::<f64>::new().into())]),
    ];
    let path = file("lists.tmp");
    for (format, first) in [
        (Format::Csv, "1,3,control.a,0,\"[1.0,\"\"NaN\"\"]\",\"[1,2\""),
        (
            Format::JsonLines,
            r#"{"experiment":1,"time":3,"control":"control.a","final":0,"curve":[1.0,"NaN"],"text":"[1,2"}"#,
        ),
    ] {
        let mut table = Table::create_as(&path, Some(format), &[]).unwrap();
        rows.iter().for_each(|row| table.write(&[], row));
        table.finish().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.lines().any(|line| line == first), "{text}");
        let read = results::read(&path).unwrap();
        assert_eq!(read[0][4].1.to_string(), r#"[1.0,"NaN"]"#);
        assert!(matches!(&read[0][4].1, Value::List(values) if values[0] == Value::Float(1.0)));
        assert_eq!(read[0][5].1, "[1,2".into());
        assert_eq!(read[1][4].1, Value::List(vec![]));
    }
    std::fs::remove_file(&path).unwrap();
}
