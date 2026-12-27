//! PeerSim 1.0.5's configuration system: property loading, typed getters with
//! JEP expression evaluation, protocol ids, `FastConfig` and class-name lookup.
//! Behaviour follows the Java original including its quirks; `tests/vectors.rs`
//! checks it against outputs of the real classes.

macro_rules! eprintln {
    ($($line:tt)*) => {
        crate::log::line(format_args!($($line)*))
    };
}

mod class;
mod config;
mod fast;
mod jep;
pub mod log;
mod props;

pub use class::{short_class_name, ClassRegistry};
pub use config::{constant_number, expression_symbols, Config, ConfigError, DEFAULT_MAXDEPTH};
pub use fast::FastConfig;
pub use jep::Number;
pub use num_bigint::BigInt;
pub use props::{LoadError, LoadExit, Loaded, Properties, NOTHING_REMOVED};
