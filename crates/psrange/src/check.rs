use crate::{child_args, range_parts, restart, values};
use psconfig::{Config, ConfigError, Properties};
use pscore::cli::{compat_from_env, Components};
use pscore::engine::{cd, Engine};
use pscore::SimError;
use pskernel::SchedulerError;
use std::process::Stdio;

fn check<C: Components>(args: &[String]) -> Result<(), ()> {
    let compat = compat_from_env().map_err(|_| ())?;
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
        let values = values(list, compat).map_err(|_| ())?;
        config.set_property(parameter, values.first().ok_or(())?);
    }
    if let Some(engine) = Engine::of(|name| config.contains(name)) {
        cd::check_config::<C>(config, engine).map_err(report_error)?;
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

/// `peersim.config.CheckConfig` on command-line arguments (without the program name). Returns
/// the exit status.
pub fn run<C: Components>(args: Vec<String>) -> i32 {
    if let Some(args) = child_args() {
        return check::<C>(&args).is_err().into();
    }
    // Engine and component diagnostics also use stderr, which CheckConfig discards.
    match restart(&args).and_then(|mut command| command.stderr(Stdio::null()).status()) {
        Ok(status) if status.success() => 0,
        _ => 1,
    }
}
