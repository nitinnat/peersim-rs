//! A binary that adds a protocol to the simulator, the sweep and the configuration check.
//! Started without one of their names, it tests itself.

use peersim_core::cli::{self, Components};
use peersim_core::{CdProtocol, Control, NodeId, Pid, Properties, Protocol, Registry, Sim, SimResult, SimRng};
use std::io::{stdin, BufRead, BufReader, Read, Write};
use std::ops::ControlFlow;
use std::path::Path;
use std::process::{abort, exit, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

struct Hello;

impl<R: SimRng> Protocol<R> for Hello {
    fn java_class(&self) -> &'static str {
        "user.Hello"
    }

    fn clone_node(&mut self, _: NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Hello {
    fn next_cycle(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        sim.println(format_args!("hello from {}", node.slot()));
        Ok(())
    }
}

static REGISTERED: AtomicU32 = AtomicU32::new(0);

struct Early;

impl<R: SimRng> Control<R> for Early {
    fn execute(&mut self, _: &mut Sim<R>) -> SimResult<bool> {
        Ok(false)
    }

    fn schedule(&mut self, _: &mut Sim<R>) -> Option<Box<dyn Iterator<Item = i64>>> {
        Some(Box::new(std::iter::once(-1)))
    }
}

/// Does what `does` says, in the point of a sweep with the number `n`.
struct Probe {
    does: String,
    n: i32,
}

impl<R: SimRng> Control<R> for Probe {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        match self.does.as_str() {
            "count" => sim.println(format_args!("run {run} of this process")),
            "print" => {
                eprintln!("\0failed\ndirect {}", self.n);
                sim.println(format_args!("simulated {}", self.n));
                print!("unfinished {}", self.n);
            }
            "print much" => {
                for line in 0..20_000 {
                    sim.println(format_args!("line {line} of {}", self.n));
                }
            }
            "registrations" => sim.println(REGISTERED.load(Ordering::Relaxed)),
            "pause" => {
                sim.println("before the pause");
                await_file("resume");
            }
            "exit" => exit(self.n - 1),
            "abort" if self.n == 2 => abort(),
            "write" => {
                print!("before");
                // later points get here first
                std::thread::sleep(Duration::from_millis(100 / self.n as u64));
                let mut file = sim.create_file("last.txt").unwrap();
                write!(file, "{}", self.n).unwrap();
                println!(" and after");
            }
            "meet" => {
                std::fs::write(format!("met{}", self.n), "").unwrap();
                await_file(&format!("met{}", 3 - self.n));
            }
            "read" => {
                let (sender, input) = mpsc::channel();
                std::thread::spawn(move || {
                    let mut text = String::new();
                    sender.send(stdin().read_to_string(&mut text).map(|_| text)).unwrap();
                });
                let input = input.recv_timeout(Duration::from_secs(5));
                assert_eq!(input.expect("stdin stays open").unwrap(), "");
            }
            _ => {}
        }
        Ok(false)
    }
}

/// Prints the entry of the data for the point.
struct Data(Arc<[i32]>);

impl<R: SimRng> Control<R> for Data {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.println(format_args!("data {}", self.0[sim.config.get_int("n")? as usize]));
        Ok(false)
    }
}

fn await_file(path: &str) {
    let start = Instant::now();
    while !Path::new(path).exists() {
        assert!(start.elapsed() < Duration::from_secs(20), "no file {path}");
    }
}

struct Mine;

impl Components for Mine {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        REGISTERED.fetch_add(1, Ordering::Relaxed);
        registry.protocol("user.Hello", |_, _| Ok(Box::new(Hello)));
        registry.control("user.Early", |_, _| Ok(Box::new(Early)));
        registry.control("user.Probe", |prefix, sim| {
            let does = sim.config.get_string(&format!("{prefix}.does"))?;
            Ok(Box::new(Probe { does, n: sim.config.get_int("n")? }))
        });
        let data: Arc<[i32]> = (0..5).map(|i| i * i).collect();
        registry.control("user.Data", move |_, _| Ok(Box::new(Data(Arc::clone(&data)))));
    }
}

struct Reused;

impl Components for Reused {
    const REUSE_PROCESS: bool = true;

    fn register<R: SimRng>(registry: &mut Registry<R>) {
        Mine::register(registry);
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let args = args.collect();
    match command.as_deref() {
        Some("run") => exit(cli::run::<Mine>(args)),
        Some("sweep") => exit(peersim_range::sweep::run::<Mine>(args)),
        Some("sweep-reused") => exit(peersim_range::sweep::run::<Reused>(args)),
        Some("check") => exit(peersim_range::check::run::<Mine>(args)),
        Some("sweep-fixed") => exit(peersim_range::sweep::run::<Mine>(CONFIG.map(String::from).into())),
        _ => {
            sweeps();
            points_run_at_once();
            only_reused_processes_keep_statics();
            points_of_a_process_share_the_registry();
            direct_output_keeps_its_place();
            much_output_is_complete();
            output_shows_up_during_the_run();
            a_point_can_end_its_process();
            if cfg!(unix) {
                stdin_is_empty();
            }
            the_last_point_writes_a_shared_file_last();
            constructors_with_data_work_in_every_sweep();
            checks();
            check_continues_after_a_bad_schedule();
        }
    }
}

const CONFIG: [&str; 5] = [
    "random.seed=1",
    "simulation.cycles=1",
    "network.size=N",
    "protocol.p=user.Hello",
    "range.a=N;1,2",
];

fn start(command: &str, args: &[&str]) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .arg(command)
        .args(args)
        .output()
        .unwrap()
}

fn sweeps() {
    for output in [start("sweep", &CONFIG), start("sweep-fixed", &[])] {
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(stdout.matches("hello from").count(), 3, "{stdout}");
    }
}

fn probe_command(command: &str, jobs: &str, does: &str, points: &str) -> Command {
    let mut process = Command::new(std::env::current_exe().unwrap());
    process
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .args([command, "--jobs", jobs, "random.seed=1", "simulation.cycles=1"])
        .args(["network.size=1", "control.p=user.Probe", "control.p.at=0"])
        .args([format!("control.p.does={does}"), format!("range.n=n;{points}")])
        .env("PEERSIM_COMPAT", "");
    process
}

fn probe(command: &str, jobs: &str, does: &str, points: &str) -> (Option<i32>, String, String) {
    let output = probe_command(command, jobs, does, points).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    (output.status.code(), stdout, stderr)
}

fn points_run_at_once() {
    for command in ["sweep", "sweep-reused"] {
        for n in [1, 2] {
            let _ = std::fs::remove_file(format!("{}/met{n}", env!("CARGO_TARGET_TMPDIR")));
        }
        let (status, _, stderr) = probe(command, "2", "meet", "1,2");
        assert_eq!(status, Some(0), "{stderr}");
    }
}

fn only_reused_processes_keep_statics() {
    for (command, last) in [("sweep", 0), ("sweep-reused", 2)] {
        let (status, stdout, _) = probe(command, "1", "count", "1:3");
        assert_eq!(status, Some(0));
        assert!(stdout.ends_with(&format!("run {last} of this process\n")), "{stdout}");
    }
}

fn points_of_a_process_share_the_registry() {
    let (_, stdout, _) = probe("sweep-reused", "1", "registrations", "1:3");
    assert_eq!(stdout.split_whitespace().collect::<Vec<_>>(), ["1"; 3]);
}

fn direct_output_keeps_its_place() {
    let expected = probe("sweep", "1", "print", "1:40");
    assert_eq!(expected.0, Some(0));
    assert!(expected.2.contains("\0failed\ndirect 7\n"), "{}", expected.2);
    assert!(expected.2.contains("unfinished 7"), "{}", expected.2);
    for (command, jobs) in [("sweep", "8"), ("sweep-reused", "1"), ("sweep-reused", "8")] {
        assert_eq!(probe(command, jobs, "print", "1:40"), expected, "{command} {jobs}");
    }
}

fn much_output_is_complete() {
    let expected = probe("sweep", "1", "print much", "1:6");
    assert_eq!(expected.1.matches("line 19999 of ").count(), 6);
    for jobs in ["1", "3"] {
        assert!(probe("sweep-reused", jobs, "print much", "1:6") == expected, "{jobs}");
    }
}

fn output_shows_up_during_the_run() {
    let resume = format!("{}/resume", env!("CARGO_TARGET_TMPDIR"));
    let _ = std::fs::remove_file(&resume);
    let mut sweep = probe_command("sweep-reused", "1", "pause", "1,2")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(sweep.stdout.take().unwrap()).lines().map(Result::unwrap);
    assert!(lines.any(|line| line == "before the pause"));
    std::fs::write(&resume, "").unwrap();
    assert!(lines.any(|line| line == "before the pause"));
    assert!(sweep.wait().unwrap().success());
}

fn a_point_can_end_its_process() {
    for command in ["sweep", "sweep-reused"] {
        for jobs in ["1", "3"] {
            for (does, failed, first) in [("exit", 3, 2), ("abort", 1, 2)] {
                let (status, _, stderr) = probe(command, jobs, does, "1:4");
                assert_eq!(status, Some(1));
                let summary = format!("rangesim: {failed} of 4 runs failed, the first at n {first}");
                assert_eq!(stderr.lines().last(), Some(summary.as_str()), "{stderr}");
                assert_eq!(stderr.matches("Experiment: ").count(), 4);
            }
        }
    }
}

fn stdin_is_empty() {
    for command in ["sweep", "sweep-reused"] {
        let (status, _, stderr) = probe(command, "2", "read", "1:6");
        assert_eq!(status, Some(0), "{stderr}");
    }
}

fn the_last_point_writes_a_shared_file_last() {
    for command in ["sweep", "sweep-reused"] {
        let (status, _, stderr) = probe(command, "8", "write", "1:8");
        assert_eq!(status, Some(0), "{stderr}");
        assert_eq!(stderr.matches("before and after\n").count(), 8, "{stderr}");
        let path = format!("{}/last.txt", env!("CARGO_TARGET_TMPDIR"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "8");
    }
}

fn constructors_with_data_work_in_every_sweep() {
    let args = ["random.seed=1", "simulation.cycles=1", "network.size=1", "control.d=user.Data", "range.n=n;1:4"];
    let expected = ["data 1", "data 4", "data 9", "data 16"];
    let data = |stdout: &str| -> Vec<String> {
        stdout.lines().filter(|line| line.starts_with("data")).map(String::from).collect()
    };
    for command in ["sweep", "sweep-reused"] {
        let output = start(command, &[&["--jobs", "3"], &args[..]].concat());
        assert!(output.status.success(), "{output:?}");
        assert_eq!(data(&String::from_utf8(output.stdout).unwrap()), expected);
    }
    let mut stdout = String::new();
    let properties = Properties::from_args(&args, false).unwrap().properties;
    peersim_range::sweep::points::<Mine>(properties, 3, |point| {
        stdout += &point.outcome.stdout;
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(data(&stdout), expected);
}

fn checks() {
    let output = start("check", &CONFIG);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("Error"), "{stdout}");
}

fn check_continues_after_a_bad_schedule() {
    for duration in ["simulation.cycles=1", "simulation.endtime=1"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["check", duration, "random.seed=1", "network.size=1"])
            .args(["control.a=user.Early", "control.b=Missing"])
            .env("PEERSIM_COMPAT", "")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("control.a: schedule has negative time -1"), "{stdout}");
        assert!(stdout.contains("Class Missing not found"), "{stdout}");
    }
}
