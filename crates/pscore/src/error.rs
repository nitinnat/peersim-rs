//! What the Java original reports by throwing.

use psconfig::ConfigError;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum SimError {
    /// `MissingParameterException` and `IllegalParameterException`, which
    /// `Simulator.main` catches, plus whatever else a config getter throws.
    Config(ConfigError),
    /// Any other exception; none of them is caught by the original.
    Java {
        class: &'static str,
        message: Option<String>,
    },
    /// The configuration needs something this port does not have yet.
    Unsupported(String),
    /// `System.exit(code)` after writing `stderr`.
    Exit { code: i32, stderr: String },
}

pub type SimResult<T> = Result<T, SimError>;

impl From<ConfigError> for SimError {
    fn from(e: ConfigError) -> Self {
        SimError::Config(e)
    }
}

impl SimError {
    pub fn java(class: &'static str, message: impl Into<String>) -> Self {
        SimError::Java {
            class,
            message: Some(message.into()),
        }
    }

    pub fn illegal_argument(message: impl Into<String>) -> Self {
        Self::java("java.lang.IllegalArgumentException", message)
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self::java("java.lang.RuntimeException", message)
    }

    pub fn class_cast(from: &str, to: &str) -> Self {
        Self::java(
            "java.lang.ClassCastException",
            format!("class {from} cannot be cast to class {to}"),
        )
    }

    pub fn index_out_of_bounds(index: i64, length: usize) -> Self {
        Self::java(
            "java.lang.ArrayIndexOutOfBoundsException",
            format!("Index {index} out of bounds for length {length}"),
        )
    }

    pub fn illegal_parameter(name: impl Into<String>, message: impl Into<String>) -> Self {
        SimError::Config(ConfigError::Illegal {
            name: name.into(),
            message: message.into(),
        })
    }

    /// The exit status of the Java process, where there is one to copy.
    pub fn exit_code(&self) -> i32 {
        match self {
            SimError::Unsupported(_) => 70,
            SimError::Exit { code, .. } => *code,
            _ => 1,
        }
    }
}

/// The line the JVM prints to stderr, without the `At ...` suffix and the stack trace.
impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SimError::Config(e @ (ConfigError::Missing { .. } | ConfigError::Illegal { .. })) => {
                write!(f, "{}: {e}", e.java_class())
            }
            SimError::Config(e) => match e.short_message() {
                Some(m) => write!(f, "Exception in thread \"main\" {}: {m}", e.java_class()),
                None => write!(f, "Exception in thread \"main\" {}", e.java_class()),
            },
            SimError::Java {
                class,
                message: Some(m),
            } => write!(f, "Exception in thread \"main\" {class}: {m}"),
            SimError::Java {
                class,
                message: None,
            } => write!(f, "Exception in thread \"main\" {class}"),
            SimError::Unsupported(what) => write!(f, "peersim-rs: not yet implemented: {what}"),
            SimError::Exit { stderr, .. } => f.write_str(stderr),
        }
    }
}

impl std::error::Error for SimError {}
