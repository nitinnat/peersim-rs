use javarand::{JavaRandom, RandomSource};
use psconfig::{Config, Properties};
use pscore::{cli, SimError};
use psrange::{range_parts, values};
use std::error::Error;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const EXPERIMENTS: &str = "simulation.experiments";
const REDIRECT: &str = "simulation.stdout";
const RANGES: &str = "simulation.stdout.ranges";
const TAGGED: &str = "peersim.rangesim.TaggedOutputStream";
const SEED: &str = "random.seed";

fn load(args: &[String]) -> Result<Properties, u8> {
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

fn axes(config: &Config) -> Result<Vec<(String, Vec<String>)>, Box<dyn Error>> {
    let names = config.get_names("range")?;
    let mut axes = Vec::new();
    if names.is_empty() || config.contains(EXPERIMENTS) {
        axes.push((
            "EXP".into(),
            values(&format!("1:{}", config.get_int_or(EXPERIMENTS, 1)?))?,
        ));
    }
    for name in names {
        let definition = config.get_string(&name)?;
        let Some((parameter, list)) = range_parts(&definition) else {
            return Err(format!("{name} should be formatted as <parameter>;<value list>").into());
        };
        axes.push((parameter.into(), values(list)?));
    }
    Ok(axes)
}

fn sweep(args: &[String], config: &Config) -> Result<(), Box<dyn Error>> {
    let axes = axes(config)?;
    if axes[0].1.is_empty() {
        return Ok(());
    }
    if let Some((name, _)) = axes.iter().find(|(_, values)| values.is_empty()) {
        return Err(format!("empty range for {name}").into());
    }
    if !config.get_string_or("jvm.options", "").is_empty() {
        eprintln!("rangesim: jvm.options applies only to Java");
    }
    let random = config.get_string_or("random", "peersim.util.ExtendedRandom");
    if !matches!(
        random.as_str(),
        "ExtendedRandom" | "peersim.util.ExtendedRandom"
    ) {
        return Err(SimError::Unsupported(format!("range random generator {random}")).into());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut rng = JavaRandom::new(config.get_long_or(SEED, now)?);
    let executable = std::env::current_exe()?;
    let mut indices = vec![0; axes.len()];
    loop {
        let mut log = String::new();
        let mut overrides = Vec::with_capacity(axes.len());
        for ((name, values), &index) in axes.iter().zip(&indices) {
            let value = &values[index];
            log.push_str(&format!("{name} {value} "));
            overrides.push(format!("{name}={value}"));
        }
        eprintln!("Experiment: {log}");
        let mut child = Command::new(&executable)
            .arg("--range-child")
            .args(args)
            .args([
                format!("{EXPERIMENTS}=1"),
                format!("{REDIRECT}={TAGGED}"),
                format!("{RANGES}={log}"),
                format!("{SEED}={}", rng.next_long()),
            ])
            .args(overrides)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdout = io::stdout().lock();
        for line in BufReader::new(child.stdout.take().unwrap()).lines() {
            let line = line?;
            writeln!(stdout, "{}", line.strip_suffix('\x01').unwrap_or(&line))?;
        }
        child.wait()?;

        for (index, (_, values)) in indices.iter_mut().zip(&axes).rev() {
            *index += 1;
            if *index < values.len() {
                break;
            }
            *index = 0;
        }
        if indices.iter().all(|&index| index == 0) {
            return Ok(());
        }
    }
}

fn run(args: &[String]) -> Result<(), u8> {
    match args.first().map(String::as_str) {
        None | Some("--help") => {
            eprintln!("Usage:\n  peersim.RangeSimulator <configfile> [property]*");
            Err(101)
        }
        Some("--range-child") => std::process::exit(cli::run::<cli::Stock>(args[1..].to_vec())),
        _ => {
            let config = Config::new(load(args)?).map_err(|error| {
                eprintln!("{}", SimError::Config(error));
                1
            })?;
            sweep(args, &config).map_err(|error| {
                eprintln!("rangesim: {error}");
                1
            })
        }
    }
}

fn main() -> ExitCode {
    ExitCode::from(
        run(&std::env::args().skip(1).collect::<Vec<_>>())
            .err()
            .unwrap_or(0),
    )
}
