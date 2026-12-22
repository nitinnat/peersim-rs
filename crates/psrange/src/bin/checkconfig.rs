use psconfig::{Config, ConfigError, Properties};
use pscore::engine::{cd, Engine};
use pscore::{cli, SimError};
use pskernel::SchedulerError;
use psrange::{range_parts, values};
use std::process::{Command, ExitCode, Stdio};

fn run(args: &[String]) -> Result<(), ()> {
    let compat = cli::compat_from_env().map_err(|error| eprintln!("checkconfig: {error}"))?;
    let properties = Properties::from_args(args, compat)
        .map_err(|exit| {
            if !compat {
                println!("{exit}");
            }
        })?
        .properties;
    let mut config = Config::checking(properties).map_err(|_| ())?;
    if config.properties().get("debug.config") == Some("context") {
        return Err(());
    }
    for name in config.get_names("range").map_err(|_| ())? {
        let definition = config.get_string(&name).map_err(|_| ())?;
        let (parameter, list) = range_parts(&definition).ok_or(())?;
        let values = values(list).map_err(|_| ())?;
        config.set_property(parameter, values.first().ok_or(())?);
    }
    if let Some(engine) = Engine::of(|name| config.contains(name)) {
        cd::check_config(config, engine).map_err(report_error)?;
    }
    Ok(())
}

fn report_error(error: SimError) {
    match &error {
        SimError::Config(error @ ConfigError::Illegal { name, message }) => {
            println!("{error}");
            // The Java exception appends the source location where it was constructed.
            if message == &SchedulerError::StepTooSmall.to_string() {
                println!("At peersim.core.Scheduler.<init>:136");
            } else if message == &SchedulerError::AtWithRange.to_string() {
                println!("At peersim.core.Scheduler.<init>:122");
            } else if name.starts_with("include.") || name.starts_with("order.") {
                println!("At peersim.config.ConfigContainer.order:815");
            } else if name.ends_with(".pbits") {
                println!("At peersim.edsim.Heap.<init>:125");
            }
        }
        SimError::Config(error @ ConfigError::Missing { .. }) => println!("{error}"),
        _ => {}
    }
}

fn main() -> ExitCode {
    const CHILD: &str = "PEERSIM_CHECKCONFIG_CHILD";
    let args: Vec<_> = std::env::args().skip(1).collect();
    if std::env::var_os(CHILD).is_some() {
        return if run(&args).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    // Engine and component diagnostics also use stderr, which CheckConfig discards.
    match std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .env(CHILD, "1")
            .args(args)
            .stderr(Stdio::null())
            .status()
    }) {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
