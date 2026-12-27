//! Parameter sweeps and configuration checks, for the stock components or a binary's own.
//!
//! [`sweep::run`] and [`check::run`] start the calling program again with its own arguments,
//! so its `main` has to reach the same call whenever it is given the same arguments. A sweep
//! runs several points at once, each in a process of its own unless
//! [`Components::REUSE_PROCESS`](peersim_core::cli::Components::REUSE_PROCESS) is set. Components
//! that write a file should create it with [`Sim::create_file`](peersim_core::Sim::create_file).
//!
//! [`sweep::points`] runs a sweep in threads of the calling process and returns its results.

pub mod check;
mod pool;
pub mod sweep;

use peersim_config::{constant_number, ConfigError, Number};
use peersim_kernel::list_parser::{parse_list, JepNumber, ListError, ListItem};
use std::io;
use std::process::Command;

/// Tells a restarted program how many of its arguments come before those of the simulator.
const CHILD: &str = "PEERSIM_CHILD_ARGS";

const NO_VALUES: &str = "has no values (a range has to go up, as in 1:10|3)";

/// Starts the calling program again so that its `main` takes the same path. Arguments added
/// to the command are seen by the child as further simulator arguments.
fn restart(args: &[String]) -> io::Result<Command> {
    let mut program_args: Vec<_> = std::env::args().skip(1).collect();
    if !program_args.ends_with(args) {
        program_args.extend_from_slice(args);
    }
    let mut command = Command::new(std::env::current_exe()?);
    command
        .env(CHILD, (program_args.len() - args.len()).to_string())
        .args(program_args);
    Ok(command)
}

/// The simulator arguments, if [`restart`] started this process.
fn child_args() -> Option<Vec<String>> {
    let skipped: usize = std::env::var(CHILD).ok()?.parse().ok()?;
    std::env::remove_var(CHILD);
    Some(std::env::args().skip(1 + skipped).collect())
}

/// The exit status for `--help`, `-h`, `--version` or no arguments, after printing the usage or
/// the version of `program`. `None` in compatibility mode, where Java's own behaviour applies.
fn usage(program: &str, options: &str, args: &[String], compat_1_0_5: bool) -> Option<i32> {
    if compat_1_0_5 {
        return None;
    }
    let usage = format!("usage: {program} {options}<config> [key=value ...] [!key ...]");
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!("{usage}");
            Some(0)
        }
        Some("--version") => {
            println!("{program} {}", env!("CARGO_PKG_VERSION"));
            Some(0)
        }
        None => {
            eprintln!("{usage}");
            Some(2)
        }
        _ => None,
    }
}

enum RangeNumber {
    Null,
    Number(Number),
}

impl JepNumber for RangeNumber {
    fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    fn is_integer(&self) -> bool {
        matches!(self, Self::Number(Number::Int(_)))
    }

    fn long_value(&self) -> i64 {
        match self {
            Self::Number(number) => number.long_value(),
            Self::Null => unreachable!(),
        }
    }

    fn double_value(&self) -> f64 {
        match self {
            Self::Number(number) => number.double_value(),
            Self::Null => unreachable!(),
        }
    }
}

pub fn values(list: &str, compat_1_0_5: bool) -> Result<Vec<String>, ListError<ConfigError>> {
    Ok(parse_list(list, compat_1_0_5, |expression| {
        Ok(constant_number(expression, compat_1_0_5)?.map_or(RangeNumber::Null, RangeNumber::Number))
    })?
    .into_iter()
    .map(|item| match item {
        ListItem::Literal(value) => value,
        ListItem::Long(value) => value.to_string(),
        ListItem::Double(value) => peersim_javafmt::double_to_string(value),
    })
    .collect())
}

/// [`values`], with an error message that needs no knowledge of Java.
pub fn checked_values(list: &str, compat_1_0_5: bool) -> Result<Vec<String>, String> {
    values(list, compat_1_0_5).map_err(|error| match error {
        ListError::NullExpression => format!("cannot evaluate \"{list}\""),
        error => error.to_string(),
    })
}

pub fn range_parts(definition: &str) -> Option<(&str, &str)> {
    let (parameter, list) = definition.trim_end_matches(';').split_once(';')?;
    (!list.contains(';')).then_some((parameter, list))
}
