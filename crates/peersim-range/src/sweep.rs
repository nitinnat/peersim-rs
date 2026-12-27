use crate::pool;
use crate::{child_args, range_parts, usage, values, NO_VALUES};
use peersim_javarand::{JavaRandom, RandomSource};
use peersim_config::{
    log::{self, Capture, Quiet},
    Config, ConfigError, Loaded, Number, Properties,
};
use peersim_core::{
    cli::{self, Components},
    engine::{automatic_threads, AUTO},
    results::{self, Format, Outcome, Table},
    Row, SimError, SimResult, Value,
};
use peersim_kernel::list_parser::ListError;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::num::NonZero;
use std::ops::ControlFlow;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, available_parallelism};
use std::time::{SystemTime, UNIX_EPOCH};

const EXPERIMENTS: &str = "simulation.experiments";
const REDIRECT: &str = "simulation.stdout";
const RANGES: &str = "simulation.stdout.ranges";
const TAGGED: &str = "peersim.rangesim.TaggedOutputStream";
/// The axis of `simulation.experiments`.
const EXP: &str = "EXP";
const SEED: &str = "random.seed";
const THREADS: &str = "simulation.threads";

fn load(args: &[String], compat_1_0_5: bool) -> Result<Properties, i32> {
    log::progress(format_args!("Simulator: loading configuration"));
    let loading = Properties::from_args(args, compat_1_0_5);
    cli::log_loading(&loading);
    loading.map(|Loaded { properties, .. }| properties).map_err(|_| 1)
}

fn uncaught(error: ConfigError) -> SimError {
    SimError::Java {
        class: error.java_class(),
        message: error.short_message(),
    }
}

fn range_values(list: &str, compat_1_0_5: bool) -> SimResult<Vec<String>> {
    values(list, compat_1_0_5).map_err(|error| match error {
        ListError::Format(_) | ListError::TooLong => SimError::illegal_argument(error.to_string()),
        ListError::Eval(error) => uncaught(error),
        ListError::NullExpression => SimError::Java {
            class: "java.lang.NullPointerException",
            message: None,
        },
    })
}

type Axis = (String, Vec<String>);

fn axes(config: &Config) -> SimResult<Vec<Axis>> {
    let names = config.get_names("range").map_err(uncaught)?;
    let compat = config.properties().compat_1_0_5;
    let mut axes = Vec::new();
    if names.is_empty() || config.contains(EXPERIMENTS) {
        axes.push((
            EXP.into(),
            range_values(
                &format!("1:{}", config.get_int_or(EXPERIMENTS, 1).map_err(uncaught)?),
                compat,
            )?,
        ));
    }
    for name in &names {
        let definition = config.get_string(name).map_err(uncaught)?;
        let Some((parameter, list)) = range_parts(&definition) else {
            // Java uses the index including EXP when looking up the name for this error.
            let index = axes.len();
            return Err(match names.get(index) {
                Some(name) => uncaught(ConfigError::Illegal {
                    name: name.clone(),
                    message: " should be formatted as <parameter>;<value list>".into(),
                }),
                None => SimError::index_out_of_bounds(index as i64, names.len()),
            });
        };
        let values = range_values(list, compat)?;
        if values.is_empty() && !compat {
            return Err(SimError::Exit {
                code: 1,
                stderr: format!("Error: Parameter \"{name}\": {NO_VALUES}"),
            });
        }
        axes.push((parameter.into(), values));
    }
    Ok(axes)
}

/// The points of a sweep. The last axis varies fastest.
struct Plan {
    axes: Vec<Axis>,
    runs: usize,
}

impl Plan {
    /// `None` if there is nothing to run.
    fn new(config: &Config) -> SimResult<Option<Self>> {
        let axes = axes(config)?;
        if axes[0].1.is_empty() {
            return Ok(None);
        }
        if axes.iter().any(|(_, values)| values.is_empty()) {
            return Err(SimError::Exit {
                code: 1,
                stderr: format!(
                    "{}\nTerminating simulation.",
                    SimError::index_out_of_bounds(0, 0)
                ),
            });
        }
        let runs = axes
            .iter()
            .fold(1usize, |runs, (_, values)| runs.saturating_mul(values.len()));
        Ok(Some(Plan { axes, runs }))
    }

    fn point(&self, mut index: usize) -> Vec<(&str, &str)> {
        let mut point: Vec<_> = self
            .axes
            .iter()
            .rev()
            .map(|(name, values)| {
                let value = &values[index % values.len()];
                index /= values.len();
                (name.as_str(), value.as_str())
            })
            .collect();
        point.reverse();
        point
    }

    /// The value of `EXP`, unless the sweep has only ranges.
    fn experiment(&self, index: usize) -> Option<i32> {
        match self.point(index)[0] {
            (EXP, value) => value.parse().ok(),
            _ => None,
        }
    }

    /// The parameters in effect: of two ranges for the same one, the last counts.
    fn in_effect(&self, index: usize) -> Vec<(&str, &str)> {
        let point = self.point(index);
        let used = point.iter().enumerate().filter(|(i, (name, _))| {
            (*i > 0 || *name != EXP) && point[i + 1..].iter().all(|(later, _)| later != name)
        });
        used.map(|(_, &parameter)| parameter).collect()
    }

    fn names(&self) -> Vec<String> {
        self.in_effect(0).into_iter().map(|(name, _)| name.to_string()).collect()
    }

    /// Their values. An expression such as `200*MS` counts as its result, because results tables
    /// are for programs that cannot evaluate it.
    fn params(&self, properties: &Properties, index: usize) -> Vec<Value> {
        let used = self.in_effect(index);
        let mut values: Vec<_> = used.iter().map(|(_, value)| Value::parse(value)).collect();
        if values.iter().all(|value| value.as_f64().is_some()) {
            return values;
        }
        // the text of a class name is no expression, which the parser would log
        let _log = Capture::new();
        let mut properties = properties.clone();
        for (name, value) in &used {
            let _ = properties.load_property_string(&format!("{name}={value}"));
        }
        let Ok(config) = Config::new(properties) else {
            return values;
        };
        for ((name, _), value) in used.iter().zip(&mut values) {
            if let (Value::Text(_), Ok(number)) = (&value, config.get_number(name)) {
                *value = match number {
                    Number::Int(number) => Value::parse(&number.to_string()),
                    Number::Double(number) => number.into(),
                };
            }
        }
        values
    }

}

/// Draws the seeds of the points, in their order.
fn seeds(config: &Config) -> SimResult<JavaRandom> {
    if config.contains("random") {
        return Err(SimError::initializer());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_millis() as i64);
    Ok(JavaRandom::new(config.get_long_or(SEED, now)?))
}

/// A finished point of [`points`].
#[derive(Clone, Debug)]
pub struct Point {
    /// The ranges of the configuration with their values here, those of expressions evaluated.
    pub params: Vec<(String, Value)>,
    /// The rows have the number of the experiment within the sweep. Of the log lines that
    /// `rangesim` adds to stdout there are none here.
    pub outcome: Outcome,
}

/// Runs the sweep that `properties` describe on up to `jobs` threads of this process, with the
/// seeds and so the results of `rangesim`. `on_point` gets every point, also failed ones, in the
/// order of the sweep. After a `Break` no more points start, but it still gets those that have
/// started. The error is one of the sweep itself, before any point ran.
///
/// It prints nothing and reads no environment variable. The components must keep nothing in a
/// `static`, whatever [`Components::REUSE_PROCESS`] says, and an `exit` or a failed allocation in
/// one point ends the whole process.
///
/// ```
/// use peersim_core::{cli::Stock, Properties};
/// use std::ops::ControlFlow;
///
/// let args = [concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sweep.conf"), "range.a=N;5,10"];
/// let properties = Properties::from_args(&args, false)?.properties;
/// let mut rows = Vec::new();
/// peersim_range::sweep::points::<Stock>(properties, 2, |point| {
///     rows.extend(point.outcome.rows.into_iter().map(|row| (point.params.clone(), row)));
///     ControlFlow::Continue(())
/// })?;
/// assert_eq!(rows.len(), 24);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn points<C: Components>(
    properties: Properties,
    jobs: usize,
    mut on_point: impl FnMut(Point) -> ControlFlow<()>,
) -> SimResult<()> {
    let log = Capture::new();
    let config = Config::new(properties.clone())?;
    let Some(plan) = Plan::new(&config)? else {
        return Ok(());
    };
    let seeds = seeds(&config)?;
    drop(log);
    let swept = plan.names();
    let unread: Vec<_> = unread_names(&config, &swept).into_iter().map(cli::unread_warning).collect();
    let runs = plan.runs;
    let next = Mutex::new((0, seeds));
    let finished = Arc::new((Mutex::new(Finished::default()), Condvar::new()));
    thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel();
        for _ in 0..jobs.clamp(1, runs) {
            let (next, plan, swept, unread) = (&next, &plan, &swept, &unread);
            let base = properties.clone();
            let (sender, finished) = (sender.clone(), Arc::clone(&finished));
            scope.spawn(move || {
                let registry = OnceCell::new();
                loop {
                    let mut properties = base.clone();
                    let (index, seed) = {
                        let (started, seeds) = &mut *next.lock().unwrap();
                        if *started >= runs {
                            return;
                        }
                        *started += 1;
                        (*started - 1, seeds.next_long())
                    };
                    let own = [(EXPERIMENTS, "1"), (SEED, &seed.to_string())];
                    for (name, value) in own.into_iter().chain(plan.point(index)) {
                        // a malformed escape is no error in Java either
                        let _ = properties.load_property_string(&format!("{name}={value}"));
                    }
                    swept.iter().for_each(|name| properties.mark_swept(name));
                    let turn = Arc::clone(&finished);
                    let before_files = Box::new(move || {
                        let (state, changed) = &*turn;
                        let state = state.lock().unwrap();
                        drop(changed.wait_while(state, |state| state.first < index).unwrap());
                    });
                    let mut outcome =
                        results::run_point::<C>(properties, Some(before_files), &registry);
                    if let Some(experiment) = plan.experiment(index) {
                        outcome.rows.iter_mut().for_each(|row| row.experiment = experiment);
                    }
                    outcome.warnings.retain(|warning| unread.contains(warning));
                    finished.0.lock().unwrap().add(index);
                    finished.1.notify_all();
                    let values = plan.params(&base, index);
                    let params = plan.names().into_iter().zip(values).collect();
                    if sender.send((index, Point { params, outcome })).is_err() {
                        return;
                    }
                }
            });
        }
        drop(sender);
        let mut waiting = BTreeMap::new();
        let mut current = 0;
        for (index, point) in receiver {
            waiting.insert(index, point);
            while let Some(point) = waiting.remove(&current) {
                current += 1;
                if on_point(point).is_break() {
                    next.lock().unwrap().0 = runs;
                }
            }
        }
    });
    Ok(())
}

/// The properties to warn about if no run reads them.
fn unread_names<'a>(config: &'a Config, swept: &'a [String]) -> BTreeSet<&'a str> {
    let overrides = config.properties().unread_overrides();
    overrides.into_iter().chain(swept.iter().map(String::as_str)).collect()
}

#[derive(Default)]
struct Finished {
    /// All points before this one have ended.
    first: usize,
    later: BTreeSet<usize>,
}

impl Finished {
    fn add(&mut self, index: usize) {
        self.later.insert(index);
        while self.later.remove(&self.first) {
            self.first += 1;
        }
    }
}

fn sweep(
    args: &[String],
    Options { jobs, results, format, .. }: Options,
    config: &Config,
) -> Result<(), Box<dyn Error>> {
    let Some(plan) = Plan::new(config)? else {
        return Ok(());
    };
    if !config.get_string_or("jvm.options", "").is_empty() {
        eprintln!("rangesim: jvm.options applies only to Java");
    }
    let mut seeds = seeds(config).map_err(|error| match error {
        SimError::Config(error) => Box::<dyn Error>::from(error),
        error => error.into(),
    })?;
    let swept = plan.names();
    let mut table = results.map(|path| Table::create_as(path, format, &swept)).transpose()?;
    let mut write_rows = table.as_mut().map(|table| {
        |index: usize, rows: Vec<Row>| {
            let params = plan.params(config.properties(), index);
            for mut row in rows {
                row.experiment = plan.experiment(index).unwrap_or(row.experiment);
                table.write(&params, &row);
            }
            table.flush();
        }
    });
    let on_rows = write_rows.as_mut().map(|write| write as &mut dyn FnMut(usize, Vec<Row>));
    let runs = plan.runs;
    let compat = config.properties().compat_1_0_5;
    let jobs = jobs.map_or_else(|| default_jobs(config, &plan.axes), NonZero::get);
    let summary = pool::run(args, &swept, jobs, runs, compat, on_rows, |index| {
        let point = plan.point(index);
        let log: String = point
            .iter()
            .map(|(name, value)| format!("{name} {value} "))
            .collect();
        let mut args = vec![
            format!("{EXPERIMENTS}=1"),
            format!("{REDIRECT}={TAGGED}"),
            format!("{RANGES}={log}"),
            format!("{SEED}={}", seeds.next_long()),
        ];
        args.extend(point.iter().map(|(name, value)| format!("{name}={value}")));
        pool::Point {
            header: format!("Experiment: {log}"),
            args,
        }
    })?;
    if let Some(table) = &mut table {
        table.finish()?;
    }
    match summary.first_failed {
        Some(first) if !compat => {
            let first: Vec<_> = plan
                .point(first)
                .iter()
                .map(|(name, value)| format!("{name} {value}"))
                .collect();
            Err(format!(
                "{} of {runs} runs failed, the first at {}",
                summary.failed,
                first.join(" ")
            )
            .into())
        }
        Some(_) => Ok(()),
        None => {
            let unread = summary.unread.unwrap_or_default();
            for name in unread_names(config, &swept) {
                let warning = cli::unread_warning(name);
                if unread.contains(&warning) {
                    eprintln!("rangesim: {warning}");
                }
            }
            Ok(())
        }
    }
}

/// As many points at once as there are cores for all their threads.
fn default_jobs(config: &Config, axes: &[Axis]) -> usize {
    let threads = |properties: &Properties| match properties.get(THREADS)?.trim() {
        AUTO => Some(automatic_threads()),
        // it can be an expression
        _ => usize::try_from(Config::new(properties.clone()).ok()?.get_int(THREADS).ok()?).ok(),
    };
    let properties = config.properties();
    let mut most = threads(properties).unwrap_or(1);
    if properties.contains_key(THREADS) || axes.iter().any(|(name, _)| name == THREADS) {
        // a range can also be over a constant in the expression
        for (name, values) in axes {
            for value in values {
                let mut properties = properties.clone();
                let _ = properties.load_property_string(&format!("{name}={value}"));
                most = most.max(threads(&properties).unwrap_or(1));
            }
        }
    }
    let cores = available_parallelism().map_or(1, NonZero::get);
    (cores / most.max(1)).max(1)
}

#[derive(Default)]
struct Options {
    quiet: bool,
    jobs: Option<NonZero<usize>>,
    results: Option<String>,
    format: Option<Format>,
}

/// Takes `--quiet`, `--jobs N`, `--results FILE` and `--results-format FORMAT` off the front of the arguments.
fn options(args: &mut Vec<String>) -> Result<Options, String> {
    let mut options = Options::default();
    while let Some(arg) = args.first() {
        if arg == "--quiet" {
            options.quiet = true;
            args.remove(0);
            continue;
        }
        let (name, value, used) = match arg.split_once('=') {
            Some((name, value)) => (name, value, 1),
            None => (arg.as_str(), args.get(1).map_or("", String::as_str), 2),
        };
        match name {
            "--jobs" => {
                let number = value.parse::<NonZero<usize>>();
                options.jobs = Some(number.map_err(|_| "--jobs needs a positive number")?);
            }
            "--results" if value.is_empty() => return Err("--results needs a file".into()),
            "--results" => options.results = Some(value.to_string()),
            "--results-format" => options.format = Some(Format::named(value)?),
            _ => break,
        }
        args.drain(..used);
    }
    if options.format.is_some() && options.results.is_none() {
        return Err("--results-format needs --results".into());
    }
    Ok(options)
}

fn try_run(mut args: Vec<String>) -> Result<(), i32> {
    let compat_1_0_5 = cli::compat_from_env().map_err(|message| {
        eprintln!("rangesim: {message}");
        2
    })?;
    let options = options(&mut args).map_err(|message| {
        eprintln!("rangesim: {message}");
        2
    })?;
    if compat_1_0_5 && matches!(args.first().map(String::as_str), None | Some("--help")) {
        eprintln!("Usage:\n  peersim.RangeSimulator <configfile> [property]*");
        return Err(101);
    }
    let known = "[--quiet] [--jobs N] [--results FILE.csv|FILE.jsonl] [--results-format csv|jsonl] ";
    if let Some(code) = usage("rangesim", known, &args, compat_1_0_5) {
        return Err(code);
    }
    let _quiet = options.quiet.then(Quiet::new);
    let config = Config::new(load(&args, compat_1_0_5)?).map_err(|error| {
        eprintln!("{}", SimError::Config(error));
        1
    })?;
    sweep(&args, options, &config).map_err(|error| {
        if error.is::<SimError>() {
            eprintln!("{error}");
        } else {
            eprintln!("rangesim: {error}");
        }
        1
    })
}

/// `peersim.rangesim.RangeSimulator` on command-line arguments (without the program name).
/// `--jobs N` before them sets how many points run at once, `--results FILE` writes what controls
/// report, and `--quiet` leaves only warnings and errors on stderr. Returns the exit status.
pub fn run<C: Components>(args: Vec<String>) -> i32 {
    if let Some(args) = child_args() {
        return pool::work::<C>(args);
    }
    try_run(args).err().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_leave_cores_for_the_threads_of_a_point() {
        let cores = available_parallelism().map_or(1, NonZero::get);
        let jobs = |text: &str| {
            let mut properties = Properties::new();
            properties.load_parsed(text).unwrap();
            let config = Config::new(properties).unwrap();
            default_jobs(&config, &axes(&config).unwrap())
        };
        assert_eq!(jobs(""), cores);
        assert_eq!(jobs("simulation.threads 1\n"), cores);
        assert_eq!(jobs("simulation.threads 2\n"), (cores / 2).max(1));
        assert_eq!(jobs("simulation.threads 100000\n"), 1);
        assert_eq!(jobs("T 2\nsimulation.threads T*2\n"), (cores / 4).max(1));
        assert_eq!(jobs("T 1\nsimulation.threads T\nrange.0 T;1,3\n"), (cores / 3).max(1));
        assert_eq!(jobs("simulation.threads auto\n"), cores / automatic_threads());
        assert_eq!(jobs("simulation.threads 1\nrange.0 simulation.threads;1,3\n"), (cores / 3).max(1));
    }
}
