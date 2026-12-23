//! What the Java original reports by throwing.

use peersim_config::ConfigError;
use std::any::Any;
use std::fmt;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

/// The Java `throw`, for code that cannot return a `SimResult`: the error unwinds to the
/// nearest [`catch`], or to the command line, which reports it like an uncaught exception.
pub fn throw(e: SimError) -> ! {
    resume_unwind(Box::new(e))
}

/// Runs `f`, turning a [`throw`]n error into `Err`, like a Java `catch (Exception e)`.
/// Other panics pass through.
pub fn catch<T>(f: impl FnOnce() -> T) -> SimResult<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| match SimError::of_panic(payload) {
        Ok(e) => e,
        Err(payload) => resume_unwind(payload),
    })
}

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
    pub(crate) fn uncaught_config(error: ConfigError) -> Self {
        Self::Java {
            class: error.java_class(),
            message: error.short_message(),
        }
    }

    pub fn java(class: &'static str, message: impl Into<String>) -> Self {
        SimError::Java {
            class,
            message: Some(message.into()),
        }
    }

    pub fn illegal_argument(message: impl Into<String>) -> Self {
        Self::java("java.lang.IllegalArgumentException", message)
    }

    /// The exception a panic payload stands for: a [`throw`]n error, or one of peersim-javarand's
    /// argument checks, which are `IllegalArgumentException`s in Java.
    pub fn of_panic(payload: Box<dyn Any + Send>) -> Result<Self, Box<dyn Any + Send>> {
        let payload = match payload.downcast::<SimError>() {
            Ok(e) => return Ok(*e),
            Err(payload) => payload,
        };
        let message = match payload.downcast_ref::<&str>() {
            Some(message) => message,
            None => match payload.downcast_ref::<String>() {
                Some(message) => message.as_str(),
                None => return Err(payload),
            },
        };
        if let "bound must be positive" | "n must be positive" = message {
            return Ok(Self::illegal_argument(message));
        }
        // a slice indexed past its end, or with a negative Java index cast to `usize`
        let rust_bounds = || {
            let (len, index) = message
                .strip_prefix("index out of bounds: the len is ")?
                .split_once(" but the index is ")?;
            Some((index.parse::<u64>().ok()? as i32 as i64, len.parse().ok()?))
        };
        // the kernel crates panic with the message of the Java exception
        let java_bounds = || {
            let (index, len) = message
                .strip_prefix("Index ")?
                .split_once(" out of bounds for length ")?;
            Some((index.parse().ok()?, len.parse().ok()?))
        };
        match rust_bounds().or_else(java_bounds) {
            Some((index, len)) => Ok(Self::index_out_of_bounds(index, len)),
            None => Err(payload),
        }
    }

    pub fn null_pointer(message: impl Into<String>) -> Self {
        Self::java("java.lang.NullPointerException", message)
    }

    /// What `CDState` throws when read under the event-driven engine.
    pub fn no_cycle_state() -> Self {
        Self::java(
            "java.lang.UnsupportedOperationException",
            "Cycle driven state accessed when no cycle state information is available.",
        )
    }

    /// A failed static initializer: the cause is only in the stack trace.
    pub fn initializer() -> Self {
        SimError::Java {
            class: "java.lang.ExceptionInInitializerError",
            message: None,
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self::java("java.lang.RuntimeException", message)
    }

    pub fn class_cast(from: &str, to: &str) -> Self {
        let mut message = format!("class {from} cannot be cast to class {to}");
        if !from.starts_with("java.") && !to.starts_with("java.") {
            message.push_str(&format!(" ({from} and {to} are in unnamed module of loader 'app')"));
        }
        Self::java(
            "java.lang.ClassCastException",
            message,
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

    pub(crate) fn is_unsupported_operation(&self) -> bool {
        matches!(self, SimError::Java { class: "java.lang.UnsupportedOperationException", .. })
    }

    /// The error without what the JVM prints around it.
    pub fn message(&self) -> String {
        match self {
            SimError::Config(error) => error.to_string(),
            error => {
                let text = error.to_string();
                match text.strip_prefix("Exception in thread \"main\" ") {
                    Some(message) => message.to_string(),
                    None => text,
                }
            }
        }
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
