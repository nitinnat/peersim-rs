//! A binary that adds a protocol to the simulator, the sweep and the configuration check.
//! Started without one of their names, it tests itself.

use pscore::cli::{self, Components};
use pscore::{CdProtocol, Control, NodeId, Pid, Protocol, Registry, Sim, SimResult, SimRng};
use std::process::{exit, Command, Output};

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

struct Early;

impl<R: SimRng> Control<R> for Early {
    fn execute(&mut self, _: &mut Sim<R>) -> SimResult<bool> {
        Ok(false)
    }

    fn schedule(&mut self) -> Option<Box<dyn Iterator<Item = i64>>> {
        Some(Box::new(std::iter::once(-1)))
    }
}

struct Mine;

impl Components for Mine {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.protocol("user.Hello", |_, _| Ok(Box::new(Hello)));
        registry.control("user.Early", |_, _| Ok(Box::new(Early)));
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let args = args.collect();
    match command.as_deref() {
        Some("run") => exit(cli::run::<Mine>(args)),
        Some("sweep") => exit(psrange::sweep::run::<Mine>(args)),
        Some("check") => exit(psrange::check::run::<Mine>(args)),
        Some("sweep-fixed") => exit(psrange::sweep::run::<Mine>(CONFIG.map(String::from).into())),
        _ => {
            sweeps();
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
