//! A binary that adds a protocol to the simulator, the sweep and the configuration check.
//! Started without one of their names, it tests itself.

use pscore::cli::{self, Components};
use pscore::{CdProtocol, NodeId, Pid, Protocol, Registry, Sim, SimResult, SimRng};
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

struct Mine;

impl Components for Mine {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.protocol("user.Hello", |_, _| Ok(Box::new(Hello)));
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
