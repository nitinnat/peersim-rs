use javarand::{JavaRandom, RandomSource};
use psconfig::{Config, ConfigError, Properties};
use pscore::{cli, SimError, SimResult};
use pskernel::list_parser::ListError;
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
    let compat = cli::compat_from_env().map_err(|error| {
        eprintln!("rangesim: {error}");
        2
    })?;
    match Properties::from_args(args, compat) {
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

fn axes(config: &Config) -> SimResult<Vec<(String, Vec<String>)>> {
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

fn sweep(args: &[String], config: &Config) -> Result<(), Box<dyn Error>> {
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
        let (reader, writer) = io::pipe()?;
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
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .spawn()?;
        route_output(BufReader::new(reader))?;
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
                if error.is::<SimError>() {
                    eprintln!("{error}");
                } else {
                    eprintln!("rangesim: {error}");
                }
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
