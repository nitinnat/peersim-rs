//! The `peersim` command line:
//! `peersim [--trace-out FILE] [--trace-mode digest|full] [--trace-step N] <config> [key=value ...]`.
//!
//! Everything after the options is what `peersim.Simulator` takes. With `--trace-out` the
//! run behaves like the oracle's `trace.Main`: the same three properties are added to the
//! configuration and the trace of docs/TRACE_FORMAT.md is written.

use crate::engine::{self, Engine};
use crate::registry::Registry;
use crate::sim::{Sim, SimRng, TraceObserver};
use javarand::JavaRandom;
use psconfig::{Config, Properties};
use pstrace::{Mode, NullTracer, TraceWriter, Tracer};
use std::fs::File;
use std::io::{self, BufWriter};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The components a binary adds to the stock ones.
pub trait Components {
    fn register<R: SimRng>(registry: &mut Registry<R>);
}

/// Nothing beyond the components of this crate.
pub struct Stock;

impl Components for Stock {
    fn register<R: SimRng>(_: &mut Registry<R>) {}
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
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("peersim: {message}");
            eprintln!(
                "usage: peersim [--trace-out FILE] [--trace-mode digest|full] [--trace-step N] \
                 <config> [key=value ...]"
            );
            return 2;
        }
    };
    eprintln!("Simulator: loading configuration");
    let mut properties = match Properties::from_args(&options.simulator_args) {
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
        return simulate::<C, _>(properties, rng, 0);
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
    simulate::<C, _>(properties, rng, options.step)
}

fn simulate<C: Components, R: SimRng>(properties: Properties, mut rng: R, trace_step: i64) -> i32 {
    let config = match Config::new(properties) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("{}", crate::SimError::Config(e));
            let _ = rng.tracer().close();
            return 1;
        }
    };
    let mut registry = Registry::new();
    C::register(&mut registry);
    let stdout = Box::new(BufWriter::new(io::stdout()));
    let mut sim = Sim::new(config, registry, rng, stdout, trace_step);
    let mut code = match catch_unwind(AssertUnwindSafe(|| engine::run(&mut sim))) {
        Ok(Ok(engine)) => {
            if engine.is_some() {
                sim.checkpoint();
            }
            0
        }
        Ok(Err(e)) => {
            eprintln!("{e}");
            e.exit_code()
        }
        // the panic message is already on stderr; Java ends with an uncaught exception here
        Err(panic) => {
            // javarand's argument checks, which are `IllegalArgumentException`s in Java
            if let Some(&message @ ("bound must be positive" | "n must be positive")) =
                panic.downcast_ref::<&str>()
            {
                eprintln!("Exception in thread \"main\" java.lang.IllegalArgumentException: {message}");
            }
            1
        }
    };
    if let Err(e) = sim.finish() {
        eprintln!("peersim: {e}");
        code = code.max(1);
    }
    code
}
