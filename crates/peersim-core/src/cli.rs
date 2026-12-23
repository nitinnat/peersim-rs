//! The `peersim` command line:
//! `peersim [--trace-out FILE] [--trace-mode digest|full] [--trace-step N] <config> [key=value ...]`.
//!
//! Everything after the options is what `peersim.Simulator` takes. With `--trace-out` the
//! run behaves like the oracle's `trace.Main`: the same three properties are added to the
//! configuration and the trace of docs/TRACE_FORMAT.md is written.
//!
//! With `PEERSIM_COMPAT=1.0.5` in the environment, defects of PeerSim 1.0.5 that are fixed by
//! default come back.

use crate::engine::{self, Engine};
use crate::registry::Registry;
use crate::sim::{Sim, SimRng, TraceObserver, UntracedRng};
use peersim_javarand::JavaRandom;
use peersim_config::{Config, Properties};
use peersim_trace::{Mode, NullTracer, TraceWriter, Tracer};
use std::cell::OnceCell;
use std::fs::File;
use std::io::{self, BufWriter};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// The components a binary adds to the stock ones.
pub trait Components {
    /// Whether one process may run many points of a sweep, which saves starting one for each.
    /// That needs components that keep nothing between runs outside of [`Sim`], such as in a
    /// `static`, and a `main` that prints nothing itself. `register` then runs once per process.
    const REUSE_PROCESS: bool = false;

    fn register<R: SimRng>(registry: &mut Registry<R>);
}

/// Nothing beyond the components of this crate.
pub struct Stock;

impl Components for Stock {
    const REUSE_PROCESS: bool = true;

    fn register<R: SimRng>(_: &mut Registry<R>) {}
}

const USAGE: &str = "usage: peersim [--trace-out FILE] [--trace-mode digest|full] [--trace-step N] \
                     <config> [key=value ...]";

/// Starts the warnings that `rangesim` collects from its runs.
pub const UNREAD_WARNING: &str = "warning: nothing read the property";

pub fn unread_warning(name: &str) -> String {
    format!("{UNREAD_WARNING} {name}, so it had no effect")
}

struct Options {
    trace_out: Option<String>,
    mode: Mode,
    step: i64,
    simulator_args: Vec<String>,
}

fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut options = Options {
        trace_out: None,
        mode: Mode::Digest,
        step: 0,
        simulator_args: Vec::new(),
    };
    let mut args = args.into_iter().peekable();
    while let Some(option) = args.next_if(|a| a.starts_with("--")) {
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (option, None),
        };
        let value = inline
            .or_else(|| args.next())
            .ok_or_else(|| format!("{name} needs a value"))?;
        match name.as_str() {
            "--trace-out" => options.trace_out = Some(value),
            "--trace-mode" => {
                options.mode = match value.as_str() {
                    "digest" => Mode::Digest,
                    "full" => Mode::Full,
                    _ => return Err("--trace-mode must be digest or full".into()),
                }
            }
            "--trace-step" => {
                options.step = value
                    .parse()
                    .map_err(|_| format!("--trace-step: {value} is not a number"))?
            }
            _ => return Err(format!("unknown option {name}")),
        }
    }
    options.simulator_args = args.collect();
    Ok(options)
}

/// Runs the simulator on command-line arguments (without the program name) and returns the
/// exit status.
pub fn run<C: Components>(args: Vec<String>) -> i32 {
    run_point::<C>(args, None, &OnceCell::new())
}

/// [`run`] for one point of a sweep. `before_files` is called before the simulator creates its
/// first file, and returns once the points before this one have ended. Points that run in the
/// same process share `registry`, which the first one fills.
pub fn run_point<C: Components>(
    args: Vec<String>,
    before_files: Option<Box<dyn FnOnce()>>,
    registry: &OnceCell<Rc<Registry<UntracedRng>>>,
) -> i32 {
    let compat_1_0_5 = match compat_from_env() {
        Ok(compat) => compat,
        Err(message) => {
            eprintln!("peersim: {message}");
            return 2;
        }
    };
    if !compat_1_0_5 && matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{USAGE}");
        return 0;
    }
    let options = match parse(args) {
        Ok(options) if !compat_1_0_5 && options.simulator_args.is_empty() => {
            eprintln!("{USAGE}");
            return 2;
        }
        Ok(options) => options,
        Err(message) => {
            eprintln!("peersim: {message}");
            eprintln!("{USAGE}");
            return 2;
        }
    };
    let compat_1_0_5 = match compat_from_env() {
        Ok(compat) => compat,
        Err(message) => {
            eprintln!("peersim: {message}");
            return 2;
        }
    };
    eprintln!("Simulator: loading configuration");
    let mut properties = match Properties::from_args(&options.simulator_args, compat_1_0_5) {
        Ok(loaded) => {
            loaded.stderr.iter().for_each(|line| eprintln!("{line}"));
            loaded.properties
        }
        Err(exit) => {
            exit.stderr.iter().for_each(|line| eprintln!("{line}"));
            return 1;
        }
    };
    let Some(path) = options.trace_out else {
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        let registry = || Rc::clone(registry.get_or_init(|| Rc::new(registered::<C, _>())));
        return simulate(properties, registry, rng, 0, before_files);
    };

    let engine = Engine::of(|name| properties.contains_key(name));
    if engine == Some(Engine::EventDriven) && options.step <= 0 {
        eprintln!("peersim: --trace-step <positive time> is required for event-driven configs");
        return 2;
    }
    if !properties.contains_key("random.seed") {
        eprintln!("peersim: warning: random.seed is not set, so this trace is not reproducible");
    }
    properties.set("random", "trace.TracingRandom");
    properties.set("simulation.eventqueue", "trace.TracingHeap");
    if engine == Some(Engine::CycleDriven) {
        properties.set("control.zzzz_trace", "trace.StateDump");
        if let Some(include) = properties.get("include.control") {
            let include = format!("{include} zzzz_trace");
            properties.set("include.control", include.trim_matches(|c| c <= ' '));
        }
    }
    let file = match File::create(&path) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("peersim: cannot write {path}: {e}");
            return 2;
        }
    };
    let tracer = TraceWriter::new(BufWriter::new(file), options.mode);
    let rng = JavaRandom::with_observer(0, TraceObserver(tracer));
    simulate(properties, registered::<C, _>, rng, options.step, before_files)
}

/// The value of [`Properties::compat_1_0_5`] that `PEERSIM_COMPAT` asks for.
pub fn compat_from_env() -> Result<bool, String> {
    match std::env::var("PEERSIM_COMPAT").as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("") => Ok(false),
        Ok("1.0.5") => Ok(true),
        _ => Err("PEERSIM_COMPAT must be 1.0.5 or unset".into()),
    }
}

fn registered<C: Components, R: SimRng>() -> Registry<R> {
    let mut registry = Registry::new();
    C::register(&mut registry);
    registry
}

fn simulate<R: SimRng, T: Into<Rc<Registry<R>>>>(
    properties: Properties,
    registry: impl FnOnce() -> T,
    mut rng: R,
    trace_step: i64,
    before_files: Option<Box<dyn FnOnce()>>,
) -> i32 {
    let config = match Config::new(properties) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("{}", crate::SimError::Config(e));
            let _ = rng.tracer().close();
            return 1;
        }
    };
    let registry = registry();
    let stdout: Box<dyn io::Write> = if rng.tracer().enabled() {
        Box::new(BufWriter::new(io::stdout()))
    } else {
        Box::new(io::stdout())
    };
    let mut sim = Sim::new(config, registry, rng, stdout, trace_step);
    sim.before_files = before_files;
    let run = |sim: &mut Sim<R>| match engine::run(sim)? {
        Some(_) => sim.final_checkpoint(),
        None => Ok(()),
    };
    let mut code = match catch_unwind(AssertUnwindSafe(|| run(&mut sim))) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            eprintln!("{e}");
            e.exit_code()
        }
        // the panic message is already on stderr; Java ends with an uncaught exception here
        Err(panic) => match crate::SimError::of_panic(panic) {
            // thrown where no `SimResult` could be returned
            Ok(e) => {
                eprintln!("{e}");
                e.exit_code()
            }
            Err(_) => 1,
        },
    };
    if let Err(e) = sim.finish() {
        eprintln!("peersim: {e}");
        code = code.max(1);
    }
    let properties = sim.config.properties();
    // the reads of a failed run are incomplete
    if code == 0
        && !sim.compat_1_0_5
        && Engine::of(|name| properties.contains_key(name)).is_some()
    {
        for name in properties.unread_overrides() {
            eprintln!("peersim: {}", unread_warning(name));
        }
    }
    code
}
