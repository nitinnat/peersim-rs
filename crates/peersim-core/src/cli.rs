//! The `peersim` command line:
//! `peersim [--quiet] [--results FILE] [--results-format csv|jsonl] [--trace-out FILE]
//! [--trace-mode digest|full] [--trace-step N] <config> [key=value ...] [!key ...]`.
//!
//! Everything after the options is what `peersim.Simulator` takes. With `--trace-out` the
//! run behaves like the oracle's `trace.Main`: the same three properties are added to the
//! configuration and the trace of docs/TRACE_FORMAT.md is written.
//!
//! With `PEERSIM_COMPAT=1.0.5` in the environment, defects of PeerSim 1.0.5 that are fixed by
//! default come back.

use crate::engine::{self, Engine};
use crate::error::{SimError, SimResult};
use crate::registry::Registry;
use crate::results::{Format, Row, Table};
use crate::sim::{Sim, SimRng, TraceObserver, UntracedRng};
use peersim_javarand::JavaRandom;
use peersim_config::{log, Config, LoadExit, Loaded, Properties};
use peersim_trace::{Mode, NullTracer, TraceWriter, Tracer};
use std::any::Any;
use std::cell::{OnceCell, RefCell};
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

const USAGE: &str = "usage: peersim [--quiet] [--results FILE.csv|FILE.jsonl] [--results-format csv|jsonl] [--trace-out FILE] \
                     [--trace-mode digest|full] [--trace-step N] <config> [key=value ...] [!key ...]";

/// Starts the warnings that `rangesim` collects from its runs.
pub const UNREAD_WARNING: &str = "warning: nothing read the property";

/// Starts the warnings about an argument `!key` without such a property.
pub const MISSING_WARNING: &str = "warning: nothing sets the property";

/// The warning for a name from [`Properties::unread_overrides`].
pub fn unread_warning(name: &str) -> String {
    match name.strip_prefix('!') {
        Some(missing) => format!("{MISSING_WARNING} {missing}, so {name} had no effect"),
        None => format!("{UNREAD_WARNING} {name}, so it had no effect"),
    }
}

/// Logs what loading a configuration wrote to stderr.
pub fn log_loading(loading: &Result<Loaded, LoadExit>) {
    let (stderr, problems) = match loading {
        Ok(Loaded { stderr, problems, .. }) | Err(LoadExit { stderr, problems }) => (stderr, problems),
    };
    if log::is_quiet() {
        problems.iter().for_each(|line| eprintln!("{line}"));
    } else {
        stderr.iter().for_each(|line| eprintln!("{line}"));
    }
}

struct Options {
    quiet: bool,
    results: Option<String>,
    format: Option<Format>,
    trace_out: Option<String>,
    mode: Mode,
    step: i64,
    simulator_args: Vec<String>,
}

fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut options = Options {
        quiet: false,
        results: None,
        format: None,
        trace_out: None,
        mode: Mode::Digest,
        step: 0,
        simulator_args: Vec::new(),
    };
    let mut args = args.into_iter().peekable();
    while let Some(option) = args.next_if(|a| a.starts_with("--")) {
        if option == "--quiet" {
            options.quiet = true;
            continue;
        }
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (option, None),
        };
        let value = inline
            .or_else(|| args.next())
            .ok_or_else(|| format!("{name} needs a value"))?;
        match name.as_str() {
            "--results" => options.results = Some(value),
            "--results-format" => options.format = Some(Format::named(&value)?),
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
    if options.format.is_some() && options.results.is_none() {
        return Err("--results-format needs --results".into());
    }
    options.simulator_args = args.collect();
    Ok(options)
}

/// Runs the simulator on command-line arguments (without the program name) and returns the
/// exit status.
pub fn run<C: Components>(args: Vec<String>) -> i32 {
    run_point::<C>(args, &[], None, None, &OnceCell::new())
}

/// [`run`] for one point of a sweep over the properties `swept`. `before_files` is called before
/// the simulator creates its first file, and returns once the points before this one have ended.
/// `on_report` gets what controls report, unless the arguments name a file for it. Points that run
/// in the same process share `registry`, which the first one fills.
pub fn run_point<C: Components>(
    args: Vec<String>,
    swept: &[String],
    before_files: Option<Box<dyn FnOnce()>>,
    on_report: Option<ReportSink>,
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
    if !compat_1_0_5 && args.first().is_some_and(|arg| arg == "--version") {
        println!("peersim {}", env!("CARGO_PKG_VERSION"));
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
    let _quiet = options.quiet.then(log::Quiet::new);
    progress!("Simulator: loading configuration");
    let loading = Properties::from_args(&options.simulator_args, compat_1_0_5);
    log_loading(&loading);
    let Ok(Loaded { mut properties, .. }) = loading else {
        return 1;
    };
    swept.iter().for_each(|name| properties.mark_swept(name));
    let Some(path) = options.trace_out else {
        let (on_report, table) = match results_sink(options.results, options.format, on_report) {
            Ok(sink) => sink,
            Err(code) => return code,
        };
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        let registry = || Rc::clone(registry.get_or_init(|| Rc::new(registered::<C, _>())));
        let code = simulate(properties, registry, rng, 0, before_files, on_report);
        return finish_results(table, code);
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
    let (on_report, table) = match results_sink(options.results, options.format, on_report) {
        Ok(sink) => sink,
        Err(code) => return code,
    };
    let tracer = TraceWriter::new(BufWriter::new(file), options.mode);
    let rng = JavaRandom::with_observer(0, TraceObserver(tracer));
    let code = simulate(properties, registered::<C, _>, rng, options.step, before_files, on_report);
    finish_results(table, code)
}

type ReportSink = Box<dyn FnMut(Row)>;
type SharedTable = Rc<RefCell<Table>>;

/// The sink that writes to the file `path`, if there is one, or else `on_report`.
fn results_sink(
    path: Option<String>,
    format: Option<Format>,
    on_report: Option<ReportSink>,
) -> Result<(Option<ReportSink>, Option<SharedTable>), i32> {
    let Some(path) = path else {
        return Ok((on_report, None));
    };
    let table = Table::create_as(path, format, &[]).map_err(|e| {
        eprintln!("peersim: {e}");
        2
    })?;
    let table = Rc::new(RefCell::new(table));
    let writer = Rc::clone(&table);
    let sink = Box::new(move |row: Row| {
        let mut table = writer.borrow_mut();
        table.write(&[], &row);
        table.flush();
    });
    Ok((Some(sink), Some(table)))
}

fn finish_results(table: Option<SharedTable>, code: i32) -> i32 {
    match table.map(|table| table.borrow_mut().finish()) {
        Some(Err(e)) => {
            eprintln!("peersim: {e}");
            code.max(1)
        }
        _ => code,
    }
}

/// The value of [`Properties::compat_1_0_5`] that `PEERSIM_COMPAT` asks for.
pub fn compat_from_env() -> Result<bool, String> {
    match std::env::var("PEERSIM_COMPAT").as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("") => Ok(false),
        Ok("1.0.5") => Ok(true),
        _ => Err("PEERSIM_COMPAT must be 1.0.5 or unset".into()),
    }
}

pub(crate) fn registered<C: Components, R: SimRng>() -> Registry<R> {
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
    on_report: Option<ReportSink>,
) -> i32 {
    let config = match Config::new(properties) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("{}", SimError::Config(e));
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
    sim.report_sink = on_report;
    let mut code = match execute(&mut sim) {
        Ok(Ok(_)) => 0,
        Ok(Err(e)) => {
            eprintln!("{e}");
            e.exit_code()
        }
        // the panic message is already on stderr; Java ends with an uncaught exception here
        Err(_) => 1,
    };
    if let Err(e) = sim.finish() {
        eprintln!("peersim: {e}");
        code = code.max(1);
    }
    // the reads of a failed run are incomplete
    if code == 0 {
        for warning in unread_warnings(&sim) {
            eprintln!("peersim: {warning}");
        }
    }
    code
}

/// Runs the simulator and returns the engine, or what a component panicked with.
pub(crate) fn execute<R: SimRng>(
    sim: &mut Sim<R>,
) -> Result<SimResult<Option<Engine>>, Box<dyn Any + Send>> {
    let run = AssertUnwindSafe(|| {
        let engine = engine::run(sim)?;
        if engine.is_some() {
            sim.final_checkpoint()?;
        }
        Ok(engine)
    });
    // an error may be thrown where no `SimResult` could be returned
    catch_unwind(run).or_else(|panic| SimError::of_panic(panic).map(Err))
}

pub(crate) fn unread_warnings<R: SimRng>(sim: &Sim<R>) -> Vec<String> {
    let properties = sim.config.properties();
    if sim.compat_1_0_5 || Engine::of(|name| properties.contains_key(name)).is_none() {
        return Vec::new();
    }
    properties.unread_overrides().into_iter().map(unread_warning).collect()
}
