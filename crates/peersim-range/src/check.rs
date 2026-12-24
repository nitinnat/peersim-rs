use crate::{child_args, range_parts, restart, usage, values, NO_VALUES};
use peersim_config::{Config, ConfigError, Properties};
use peersim_core::cli::{compat_from_env, Components};
use peersim_core::engine::{cd, Engine};
use peersim_core::SimError;
use peersim_kernel::{list_parser::ListError, SchedulerError};
use std::process::Stdio;

/// Whether the configuration has no errors, or the error that stopped the check.
fn check<C: Components>(args: &[String], compat: bool) -> Result<bool, String> {
    let properties = Properties::from_args(args, compat)
        .map_err(|exit| exit.to_string())?
        .properties;
    let mut config = Config::checking(properties).map_err(|error| error.to_string())?;
    if config.properties().get("debug.config") == Some("context") {
        return Err(SimError::index_out_of_bounds(-1, 5).message());
    }
    for name in config.get_names("range").map_err(|error| error.to_string())? {
        if let Err(message) = use_first_value(&mut config, &name) {
            let error = ConfigError::Illegal { name, message };
            if compat {
                return Err(error.to_string());
            }
            config.report_error(error);
        }
    }
    match Engine::of(|name| config.contains(name)) {
        Some(engine) => cd::check_config::<C>(config, engine).map_err(|error| {
            report_java_error(&error);
            error.message()
        }),
        None => Ok(compat || !config.has_reported_error()),
    }
}

fn use_first_value(config: &mut Config, range: &str) -> Result<(), String> {
    let definition = config.get_string(range).map_err(|error| error.to_string())?;
    let (parameter, list) =
        range_parts(&definition).ok_or("should be formatted as <parameter>;<value list>")?;
    let values = values(list, config.properties().compat_1_0_5).map_err(|error| match error {
        ListError::NullExpression => format!("cannot evaluate \"{list}\""),
        error => error.to_string(),
    })?;
    config.set_property(parameter, values.first().ok_or(NO_VALUES)?);
    Ok(())
}

fn report_java_error(error: &SimError) {
    match error {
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
    let compat = match compat_from_env() {
        Ok(compat) => compat,
        Err(message) => {
            eprintln!("checkconfig: {message}");
            return 2;
        }
    };
    if let Some(args) = child_args() {
        return match check::<C>(&args, compat) {
            Ok(valid) => (!valid).into(),
            Err(message) => {
                if !compat {
                    println!("Error: {message}");
                }
                1
            }
        };
    }
    if let Some(code) = usage("checkconfig", "", &args, compat) {
        return code;
    }
    // Engine and component diagnostics also use stderr, which CheckConfig discards.
    match restart(&args).and_then(|mut command| command.stderr(Stdio::null()).status()) {
        Ok(status) if status.success() => 0,
        Ok(status) => {
            if !compat && status.code() != Some(1) {
                eprintln!("checkconfig: the check ended with {status}");
            }
            1
        }
        Err(error) => {
            eprintln!("checkconfig: {error}");
            1
        }
    }
}
