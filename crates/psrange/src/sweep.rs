use crate::pool::{self, Point};
use crate::{child_args, range_parts, usage, values};
use javarand::{JavaRandom, RandomSource};
use psconfig::{Config, ConfigError, Properties};
use pscore::{
    cli::{self, Components},
    SimError, SimResult,
};
use pskernel::list_parser::ListError;
use std::error::Error;
use std::num::NonZero;
use std::thread::available_parallelism;
use std::time::{SystemTime, UNIX_EPOCH};

const EXPERIMENTS: &str = "simulation.experiments";
const REDIRECT: &str = "simulation.stdout";
const RANGES: &str = "simulation.stdout.ranges";
const TAGGED: &str = "peersim.rangesim.TaggedOutputStream";
const SEED: &str = "random.seed";
const THREADS: &str = "simulation.threads";

fn load(args: &[String], compat_1_0_5: bool) -> Result<Properties, i32> {
    eprintln!("Simulator: loading configuration");
    match Properties::from_args(args, compat_1_0_5) {
        Ok(loaded) => {
            loaded.stderr.iter().for_each(|line| eprintln!("{line}"));
            Ok(loaded.properties)
        }
        Err(exit) => {
            exit.stderr.iter().for_each(|line| eprintln!("{line}"));
            Err(1)
        }
    }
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
            "EXP".into(),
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
        axes.push((parameter.into(), range_values(list, compat)?));
    }
    Ok(axes)
}

/// The values of sweep point `index`. The last axis varies fastest.
fn point(axes: &[Axis], mut index: usize) -> Vec<(&str, &str)> {
    let mut point: Vec<_> = axes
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

fn sweep(args: &[String], jobs: Option<NonZero<usize>>, config: &Config) -> Result<(), Box<dyn Error>> {
    let axes = axes(config)?;
    if axes[0].1.is_empty() {
        return Ok(());
    }
    if axes.iter().any(|(_, values)| values.is_empty()) {
        return Err(SimError::Exit {
            code: 1,
            stderr: format!(
                "{}\nTerminating simulation.",
                SimError::index_out_of_bounds(0, 0)
            ),
        }
        .into());
    }
    if !config.get_string_or("jvm.options", "").is_empty() {
        eprintln!("rangesim: jvm.options applies only to Java");
    }
    if config.contains("random") {
        return Err(SimError::initializer().into());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut rng = JavaRandom::new(config.get_long_or(SEED, now)?);
    let runs = axes
        .iter()
        .fold(1usize, |runs, (_, values)| runs.saturating_mul(values.len()));
    let compat = config.properties().compat_1_0_5;
    let jobs = jobs.map_or_else(|| default_jobs(config, &axes), NonZero::get);
    let summary = pool::run(args, jobs, runs, compat, |index| {
        let point = point(&axes, index);
        let log: String = point
            .iter()
            .map(|(name, value)| format!("{name} {value} "))
            .collect();
        let mut args = vec![
            format!("{EXPERIMENTS}=1"),
            format!("{REDIRECT}={TAGGED}"),
            format!("{RANGES}={log}"),
            format!("{SEED}={}", rng.next_long()),
        ];
        args.extend(point.iter().map(|(name, value)| format!("{name}={value}")));
        Point {
            header: format!("Experiment: {log}"),
            args,
        }
    })?;
    match summary.first_failed {
        Some(first) if !compat => {
            let first: Vec<_> = point(&axes, first)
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
            for name in config.properties().unread_overrides() {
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
    let swept = axes.iter().filter(|(name, _)| name == THREADS).flat_map(|(_, values)| values);
    let most = swept.map(String::as_str).chain(config.properties().get(THREADS));
    let threads = most.filter_map(|value| value.trim().parse::<usize>().ok()).max();
    let cores = available_parallelism().map_or(1, NonZero::get);
    (cores / threads.unwrap_or(1).max(1)).max(1)
}

/// Takes `--jobs N` off the front of the arguments.
fn jobs(args: &mut Vec<String>) -> Result<Option<NonZero<usize>>, String> {
    let mut jobs = None;
    while let Some(value) = args.first().and_then(|arg| arg.strip_prefix("--jobs")) {
        let (value, used) = match value.strip_prefix('=') {
            Some(value) => (value, 1),
            None if value.is_empty() => (args.get(1).map_or("", String::as_str), 2),
            None => break,
        };
        let number = value.parse::<NonZero<usize>>();
        jobs = Some(number.map_err(|_| "--jobs needs a positive number")?);
        args.drain(..used);
    }
    Ok(jobs)
}

fn try_run(mut args: Vec<String>) -> Result<(), i32> {
    let compat_1_0_5 = cli::compat_from_env().map_err(|message| {
        eprintln!("rangesim: {message}");
        2
    })?;
    let jobs = jobs(&mut args).map_err(|message| {
        eprintln!("rangesim: {message}");
        2
    })?;
    if compat_1_0_5 && matches!(args.first().map(String::as_str), None | Some("--help")) {
        eprintln!("Usage:\n  peersim.RangeSimulator <configfile> [property]*");
        return Err(101);
    }
    if let Some(code) = usage("rangesim [--jobs N]", &args, compat_1_0_5) {
        return Err(code);
    }
    let config = Config::new(load(&args, compat_1_0_5)?).map_err(|error| {
        eprintln!("{}", SimError::Config(error));
        1
    })?;
    sweep(&args, jobs, &config).map_err(|error| {
        if error.is::<SimError>() {
            eprintln!("{error}");
        } else {
            eprintln!("rangesim: {error}");
        }
        1
    })
}

/// `peersim.rangesim.RangeSimulator` on command-line arguments (without the program name).
/// `--jobs N` before them sets how many points run at once. Returns the exit status.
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
        assert_eq!(jobs("simulation.threads 1\nrange.0 simulation.threads;1,3\n"), (cores / 3).max(1));
    }
}
