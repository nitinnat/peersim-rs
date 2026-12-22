use crate::{range_parts, values};
use javarand::{JavaRandom, RandomSource};
use psconfig::{Config, ConfigError, Properties};
use pscore::{
    cli::{self, Components},
    SimError, SimResult,
};
use pskernel::list_parser::ListError;
use std::error::Error;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const EXPERIMENTS: &str = "simulation.experiments";
const REDIRECT: &str = "simulation.stdout";
const RANGES: &str = "simulation.stdout.ranges";
const TAGGED: &str = "peersim.rangesim.TaggedOutputStream";
const SEED: &str = "random.seed";
/// Separates the arguments of the calling program from those of the simulator it runs.
const CHILD: &str = "--range-child";

fn load(args: &[String]) -> Result<Properties, i32> {
    eprintln!("Simulator: loading configuration");
    match Properties::from_args(args) {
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

fn range_values(list: &str) -> SimResult<Vec<String>> {
    values(list).map_err(|error| match error {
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
    let mut axes = Vec::new();
    if names.is_empty() || config.contains(EXPERIMENTS) {
        axes.push((
            "EXP".into(),
            range_values(&format!(
                "1:{}",
                config.get_int_or(EXPERIMENTS, 1).map_err(uncaught)?
            ))?,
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
        axes.push((parameter.into(), range_values(list)?));
    }
    Ok(axes)
}

fn route_output(mut child: impl BufRead) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let mut line = String::new();
    while child.read_line(&mut line)? != 0 {
        let contents = line.strip_suffix('\n').unwrap_or(&line);
        let contents = contents.strip_suffix('\r').unwrap_or(contents);
        for contents in contents.split('\r') {
            match contents.strip_suffix('\x01') {
                Some(text) => writeln!(stdout, "{text}")?,
                None if contents.is_empty() => writeln!(stdout)?,
                None => writeln!(stderr, "{contents}")?,
            }
        }
        line.clear();
    }
    Ok(())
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

/// Runs the simulator in a new process and returns whether it succeeded.
fn run_point(args: &[String], point: &[(&str, &str)], log: &str, seed: i64) -> io::Result<bool> {
    let (reader, writer) = io::pipe()?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(std::env::args_os().skip(1))
        .arg(CHILD)
        .args(args)
        .args([
            format!("{EXPERIMENTS}=1"),
            format!("{REDIRECT}={TAGGED}"),
            format!("{RANGES}={log}"),
            format!("{SEED}={seed}"),
        ])
        .args(point.iter().map(|(name, value)| format!("{name}={value}")))
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()?;
    route_output(BufReader::new(reader))?;
    Ok(child.wait()?.success())
}

fn sweep(args: &[String], config: &Config, compat_1_0_5: bool) -> Result<(), Box<dyn Error>> {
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
    let runs = axes.iter().map(|(_, values)| values.len()).product();
    let mut failed = Vec::new();
    for index in 0..runs {
        let point = point(&axes, index);
        let log: String = point
            .iter()
            .map(|(name, value)| format!("{name} {value} "))
            .collect();
        eprintln!("Experiment: {log}");
        if !run_point(args, &point, &log, rng.next_long())? {
            failed.push(index);
        }
    }
    match failed.first() {
        Some(&first) if !compat_1_0_5 => {
            let first: Vec<_> = point(&axes, first)
                .iter()
                .map(|(name, value)| format!("{name} {value}"))
                .collect();
            Err(format!(
                "{} of {runs} runs failed, the first at {}",
                failed.len(),
                first.join(" ")
            )
            .into())
        }
        _ => Ok(()),
    }
}

fn try_run(args: &[String]) -> Result<(), i32> {
    if matches!(args.first().map(String::as_str), None | Some("--help")) {
        eprintln!("Usage:\n  peersim.RangeSimulator <configfile> [property]*");
        return Err(101);
    }
    let compat_1_0_5 = cli::compat_from_env().map_err(|message| {
        eprintln!("rangesim: {message}");
        2
    })?;
    let config = Config::new(load(args)?).map_err(|error| {
        eprintln!("{}", SimError::Config(error));
        1
    })?;
    sweep(args, &config, compat_1_0_5).map_err(|error| {
        if error.is::<SimError>() {
            eprintln!("{error}");
        } else {
            eprintln!("rangesim: {error}");
        }
        1
    })
}

/// `peersim.rangesim.RangeSimulator` on command-line arguments (without the program name).
/// Returns the exit status.
pub fn run<C: Components>(args: Vec<String>) -> i32 {
    let mut child = std::env::args().skip_while(|arg| arg != CHILD);
    if child.next().is_some() {
        return cli::run::<C>(child.collect());
    }
    try_run(&args).err().unwrap_or(0)
}
