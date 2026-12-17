//! `ConfigContainer`: typed access to the properties.

use crate::class::{short_class_name, ClassRegistry};
use crate::jep::{self, Number, Value};
use crate::props::{java_trim, Properties};
use std::collections::HashMap;
use std::fmt;

pub const DEFAULT_MAXDEPTH: i32 = 100;
const PAR_MAXDEPTH: &str = "expressions.maxdepth";
const PAR_ORDER: &str = "order";
const PAR_INCLUDE: &str = "include";
pub(crate) const PAR_PROT: &str = "protocol";

/// Reference chains this long end like the `StackOverflowError` Java runs into
/// when `expressions.maxdepth` is raised far enough. The exact Java depth depends on the JVM stack.
const STACK_LIMIT: i32 = 1024;

/// The exceptions the Java getters throw.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigError {
    /// `MissingParameterException`. With a default, getters return the default instead.
    Missing {
        name: String,
        motivation: Option<String>,
    },
    /// `IllegalParameterException`.
    Illegal { name: String, message: String },
    /// Any other Java exception a getter lets escape, such as the
    /// `NullPointerException` that follows a failed expression.
    Java {
        class: &'static str,
        message: Option<String>,
    },
}

impl ConfigError {
    pub(crate) fn missing(name: &str) -> Self {
        ConfigError::Missing {
            name: name.to_string(),
            motivation: None,
        }
    }

    pub(crate) fn illegal(name: &str, message: String) -> Self {
        ConfigError::Illegal {
            name: name.to_string(),
            message,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, ConfigError::Missing { .. })
    }

    /// Fully-qualified name of the Java exception class.
    pub fn java_class(&self) -> &'static str {
        match self {
            ConfigError::Missing { .. } => "peersim.config.MissingParameterException",
            ConfigError::Illegal { .. } => "peersim.config.IllegalParameterException",
            ConfigError::Java { class, .. } => class,
        }
    }

    /// `getShortMessage()` of the two PeerSim exceptions, `getMessage()` of any other.
    /// The PeerSim exceptions' `getMessage()` appends `"\nAt <class>.<method>:<line>"`
    /// for the calling Java code, which has no counterpart here.
    pub fn short_message(&self) -> Option<String> {
        match self {
            ConfigError::Missing {
                name,
                motivation: None,
            } => Some(format!("Parameter \"{name}\" not found.")),
            ConfigError::Missing {
                name,
                motivation: Some(m),
            } => Some(format!("Parameter \"{name}\" not found {m}")),
            ConfigError::Illegal { name, message } => {
                Some(format!("Parameter \"{name}\": {message}"))
            }
            ConfigError::Java { message, .. } => message.clone(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.short_message() {
            Some(message) => write!(f, "{message}"),
            None => write!(f, "{}", self.java_class()),
        }
    }
}

impl std::error::Error for ConfigError {}

fn cast_failure(class: &str) -> ConfigError {
    ConfigError::Java {
        class: "java.lang.ClassCastException",
        message: Some(format!(
            "class java.lang.{class} cannot be cast to class java.lang.Number \
             (java.lang.{class} and java.lang.Number are in module java.base of loader 'bootstrap')"
        )),
    }
}

/// `String.split("\\W+")`.
pub(crate) fn split_non_word(s: &str) -> Vec<&str> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut parts: Vec<&str> = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find(|c| !word(c)) {
        parts.push(&rest[..start]);
        rest = rest[start..].trim_start_matches(|c| !word(c));
    }
    parts.push(rest);
    while parts.len() > 1 && parts.last() == Some(&"") {
        parts.pop();
    }
    if parts == [""] && !s.is_empty() {
        parts.clear();
    }
    parts
}

/// `String.compareTo`: by UTF-16 code unit.
fn java_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Which getter dereferences the `null` of a failed expression. The names are the
/// local variable slots the PeerSim jar's bytecode reports in JDK 21's message.
#[derive(Clone, Copy)]
struct Narrowing {
    method: &'static str,
    slot: u8,
}

const INT: Narrowing = Narrowing {
    method: "intValue",
    slot: 2,
};
const LONG: Narrowing = Narrowing {
    method: "longValue",
    slot: 2,
};
const DOUBLE: Narrowing = Narrowing {
    method: "doubleValue",
    slot: 2,
};

impl Narrowing {
    /// The overload taking a default: the default occupies one slot, or two when it is 64 bits wide.
    fn with_default(self, slots: u8) -> Self {
        Narrowing {
            slot: self.slot + slots,
            ..self
        }
    }
}

/// PeerSim's `ConfigContainer`, without its `check` and `debug.config` modes.
#[derive(Clone, Debug)]
pub struct Config {
    properties: Properties,
    protocols: HashMap<String, i32>,
    maxdepth: i32,
}

impl Config {
    /// Fails where the Java constructor throws: when `expressions.maxdepth` does not
    /// evaluate, or when the protocol list cannot be ordered.
    pub fn new(properties: Properties) -> Result<Self, ConfigError> {
        let mut config = Config {
            properties,
            protocols: HashMap::new(),
            maxdepth: 0,
        };
        // evaluated while the depth limit is still zero, so it cannot refer to other properties
        config.maxdepth = config.get_int_or(PAR_MAXDEPTH, DEFAULT_MAXDEPTH)?;
        let protocols = config.get_names(PAR_PROT)?;
        config.protocols = protocols
            .iter()
            .zip(0..)
            .map(|(name, pid)| (name[PAR_PROT.len() + 1..].to_string(), pid))
            .collect();
        Ok(config)
    }

    pub fn properties(&self) -> &Properties {
        &self.properties
    }

    pub fn maxdepth(&self) -> i32 {
        self.maxdepth
    }

    pub fn contains(&self, name: &str) -> bool {
        self.properties.contains_key(name)
    }

    /// `true` only for a value equal to "true" ignoring case; any other non-blank value is `false`.
    pub fn get_boolean(&self, name: &str) -> Result<bool, ConfigError> {
        let value = self
            .properties
            .get(name)
            .ok_or_else(|| ConfigError::missing(name))?;
        if value.chars().all(|c| c == ' ' || c == '\t') {
            return Err(ConfigError::Missing {
                name: name.to_string(),
                motivation: Some("Blank value is not accepted when parsing Boolean.".to_string()),
            });
        }
        Ok(value.eq_ignore_ascii_case("true"))
    }

    pub fn get_boolean_or(&self, name: &str, default: bool) -> Result<bool, ConfigError> {
        or_default(self.get_boolean(name), default)
    }

    pub fn get_int(&self, name: &str) -> Result<i32, ConfigError> {
        Ok(self.number(name, INT)?.int_value())
    }

    pub fn get_int_or(&self, name: &str, default: i32) -> Result<i32, ConfigError> {
        or_default(
            self.number(name, INT.with_default(1))
                .map(|n| n.int_value()),
            default,
        )
    }

    pub fn get_long(&self, name: &str) -> Result<i64, ConfigError> {
        Ok(self.number(name, LONG)?.long_value())
    }

    pub fn get_long_or(&self, name: &str, default: i64) -> Result<i64, ConfigError> {
        or_default(
            self.number(name, LONG.with_default(2))
                .map(|n| n.long_value()),
            default,
        )
    }

    pub fn get_double(&self, name: &str) -> Result<f64, ConfigError> {
        Ok(self.number(name, DOUBLE)?.double_value())
    }

    pub fn get_double_or(&self, name: &str, default: f64) -> Result<f64, ConfigError> {
        or_default(
            self.number(name, DOUBLE.with_default(2))
                .map(|n| n.double_value()),
            default,
        )
    }

    /// The value of an expression before narrowing: an arbitrary-precision integer or a double.
    pub fn get_number(&self, name: &str) -> Result<Number, ConfigError> {
        self.number(name, INT)
    }

    fn number(&self, name: &str, narrowing: Narrowing) -> Result<Number, ConfigError> {
        self.get_val(name, name, 0)?
            .ok_or_else(|| ConfigError::Java {
                class: "java.lang.NullPointerException",
                message: Some(format!(
                    "Cannot invoke \"java.lang.Number.{}()\" because \"<local{}>\" is null",
                    narrowing.method, narrowing.slot
                )),
            })
    }

    /// `getVal`. `Ok(None)` is the `null` JEP returns for an expression it cannot
    /// parse or evaluate; it is passed on to the referring expression, which then fails too.
    fn get_val(
        &self,
        initial: &str,
        property: &str,
        depth: i32,
    ) -> Result<Option<Number>, ConfigError> {
        if depth > self.maxdepth {
            return Err(ConfigError::illegal(
                initial,
                format!(
                    "Probable recursive definition - exceeded maximum depth {}",
                    self.maxdepth
                ),
            ));
        }
        if depth > STACK_LIMIT {
            return Err(ConfigError::Java {
                class: "java.lang.StackOverflowError",
                message: None,
            });
        }
        let s = self
            .properties
            .get(property)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ConfigError::Missing {
                name: property.to_string(),
                motivation: Some(format!(" when evaluating property {initial}")),
            })?;
        let expression = jep::parse(s);
        let mut variables = HashMap::new();
        for symbol in &expression.symbols {
            variables.insert(symbol.clone(), self.get_val(initial, symbol, depth + 1)?);
        }
        match jep::evaluate(&expression, &variables) {
            Some(Value::Num(n)) => Ok(Some(n)),
            Some(Value::Bool(_)) => Err(cast_failure("Boolean")),
            Some(Value::Str) => Err(cast_failure("String")),
            None => Ok(None),
        }
    }

    /// The value with characters up to U+0020 stripped from both ends.
    pub fn get_string(&self, name: &str) -> Result<String, ConfigError> {
        self.properties
            .get(name)
            .map(|s| java_trim(s).to_string())
            .ok_or_else(|| ConfigError::missing(name))
    }

    pub fn get_string_or(&self, name: &str, default: &str) -> String {
        self.get_string(name)
            .unwrap_or_else(|_| default.to_string())
    }

    /// Reads the name of a protocol and returns its pid.
    pub fn get_pid(&self, name: &str) -> Result<i32, ConfigError> {
        self.lookup_pid(&self.get_string(name)?)
    }

    /// The default also covers a value that names no protocol.
    pub fn get_pid_or(&self, name: &str, default: i32) -> Result<i32, ConfigError> {
        or_default(self.get_pid(name), default)
    }

    pub fn lookup_pid(&self, protocol: &str) -> Result<i32, ConfigError> {
        self.protocols
            .get(protocol)
            .copied()
            .ok_or_else(|| ConfigError::missing(&format!("{PAR_PROT}.{protocol}")))
    }

    pub fn lookup_pid_name(&self, pid: i32) -> Option<&str> {
        self.protocols
            .iter()
            .find(|(_, &p)| p == pid)
            .map(|(name, _)| name.as_str())
    }

    /// The untrimmed class-name string of a component, as `getClass` reads it.
    pub fn get_class_string(&self, name: &str) -> Result<&str, ConfigError> {
        self.properties
            .get(name)
            .ok_or_else(|| ConfigError::missing(name))
    }

    /// `getClass` up to the point of loading: the fully-qualified name the component's
    /// class-name string stands for among the classes of `registry`.
    pub fn get_class_name(
        &self,
        name: &str,
        registry: &ClassRegistry,
    ) -> Result<String, ConfigError> {
        let classname = self.get_class_string(name)?;
        if registry.contains(classname) {
            return Ok(classname.to_string());
        }
        if let Some(fullname) = registry.qualified_name(classname) {
            if registry.contains(fullname) {
                return Ok(fullname.to_string());
            }
            let names: Vec<&str> = fullname.split(',').collect();
            if let Some(twice) = names
                .iter()
                .enumerate()
                .find(|(i, n)| names[i + 1..].contains(n))
            {
                return Err(ConfigError::illegal(
                    name,
                    format!(
                        "The class {} appears more than once in the classpath; please check \
                         your classpath to avoid duplications.",
                        twice.1
                    ),
                ));
            }
            return Err(ConfigError::illegal(
                name,
                format!(
                    "The non-qualified class name {classname}corresponds to multiple fully-qualified classes:{fullname}"
                ),
            ));
        }
        Err(ConfigError::illegal(
            name,
            match registry.qualified_name(short_class_name(classname)) {
                Some(fullname) => {
                    format!("Class {classname} does not exist. Possible candidate(s): {fullname}")
                }
                None => format!("Class {classname} not found"),
            },
        ))
    }

    /// The property names `name.X` with no further dot, ordered as `order.name` or
    /// `include.name` says and alphabetically otherwise.
    pub fn get_names(&self, name: &str) -> Result<Vec<String>, ConfigError> {
        let prefix = format!("{name}.");
        let mut names: Vec<String> = self
            .properties
            .names()
            .filter(|key| {
                key.strip_prefix(&prefix)
                    .is_some_and(|rest| !rest.contains('.'))
            })
            .map(str::to_string)
            .collect();
        let include = self.get_string(&format!("{PAR_INCLUDE}.{name}")).ok();
        let (parameter, order) = match include {
            Some(order) => (PAR_INCLUDE, Some(order)),
            None => (
                PAR_ORDER,
                self.get_string(&format!("{PAR_ORDER}.{name}")).ok(),
            ),
        };
        let mut placed = 0;
        for item in order
            .iter()
            .filter(|o| !o.is_empty())
            .flat_map(|o| split_non_word(o))
        {
            let wanted = format!("{name}.{item}");
            let found = names[placed..]
                .iter()
                .position(|n| *n == wanted)
                .ok_or_else(|| {
                    ConfigError::illegal(
                        &format!("{parameter}.{name}"),
                        format!("{wanted} is not defined."),
                    )
                })?;
            names.swap(placed, placed + found);
            placed += 1;
        }
        names[placed..].sort_by(|a, b| java_cmp(a, b));
        if parameter == PAR_INCLUDE {
            names.truncate(placed);
        }
        Ok(names)
    }
}

fn or_default<T>(result: Result<T, ConfigError>, default: T) -> Result<T, ConfigError> {
    match result {
        Err(e) if e.is_missing() => Ok(default),
        other => other,
    }
}

/// The symbols of an expression in the order `ConfigContainer` resolves them, and
/// whether the expression parses.
pub fn expression_symbols(expression: &str) -> (Vec<String>, bool) {
    let parsed = jep::parse(expression);
    let valid = parsed.is_valid();
    (parsed.symbols, valid)
}
