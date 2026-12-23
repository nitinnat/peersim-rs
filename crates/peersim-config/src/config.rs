//! `ConfigContainer`: typed access to the properties.

use crate::class::{short_class_name, ClassRegistry};
use crate::jep::{self, Number, Value};
use crate::props::{java_trim, Properties};
use peersim_javafmt::JavaDouble;
use std::cell::Cell;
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

fn number_from_value(value: Value) -> Result<Number, ConfigError> {
    match value {
        Value::Num(number) => Ok(number),
        Value::Bool(_) => Err(cast_failure("Boolean")),
        Value::Str => Err(cast_failure("String")),
    }
}

/// Evaluates a standalone JEP expression without property lookups or diagnostics.
pub fn constant_number(
    expression: &str,
    compat_1_0_5: bool,
) -> Result<Option<Number>, ConfigError> {
    match jep::evaluate(&jep::parse(expression), &HashMap::new(), compat_1_0_5) {
        Ok(value) => number_from_value(value).map(Some),
        Err(_) => Ok(None),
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

#[derive(Clone, Copy, Debug)]
enum DebugConfig {
    Off,
    Regular,
    Context,
}

/// PeerSim's `ConfigContainer`.
#[derive(Clone, Debug)]
pub struct Config {
    properties: Properties,
    protocols: HashMap<String, i32>,
    maxdepth: i32,
    debug: DebugConfig,
    check: bool,
    reported_error: Cell<bool>,
}

impl Config {
    /// Fails where the Java constructor throws: when `expressions.maxdepth` does not
    /// evaluate, or when the protocol list cannot be ordered.
    pub fn new(properties: Properties) -> Result<Self, ConfigError> {
        Self::with_mode(properties, false)
    }

    pub fn checking(properties: Properties) -> Result<Self, ConfigError> {
        Self::with_mode(properties, true)
    }

    fn with_mode(properties: Properties, check: bool) -> Result<Self, ConfigError> {
        let mut config = Config {
            properties,
            protocols: HashMap::new(),
            maxdepth: 0,
            debug: DebugConfig::Off,
            check,
            reported_error: Cell::new(false),
        };
        // evaluated while the depth limit is still zero, so it cannot refer to other properties
        config.maxdepth = config.get_int_or(PAR_MAXDEPTH, DEFAULT_MAXDEPTH)?;
        let protocols = config.get_names(PAR_PROT)?;
        config.protocols = protocols
            .iter()
            .zip(0..)
            .map(|(name, pid)| (name[PAR_PROT.len() + 1..].to_string(), pid))
            .collect();
        config.debug = match config.properties.get("debug.config") {
            Some("full") => {
                let mut names: Vec<_> = config.properties.names().collect();
                names.sort_by(|a, b| java_cmp(a, b));
                for name in names {
                    let value = config.properties.peek(name).unwrap();
                    if value.is_empty() {
                        eprintln!("DEBUG {name}");
                    } else {
                        eprintln!("DEBUG {name} = {value}");
                    }
                }
                DebugConfig::Off
            }
            Some("context") => DebugConfig::Context,
            Some(_) => DebugConfig::Regular,
            None => DebugConfig::Off,
        };
        Ok(config)
    }

    pub fn is_checking(&self) -> bool {
        self.check
    }

    // CheckConfig changes the original Properties after ConfigContainer has assigned PIDs.
    pub fn set_property(&mut self, name: &str, value: &str) {
        self.properties.set(name, value);
    }

    /// Prints an error that a configuration check found.
    pub fn report_error(&self, message: impl fmt::Display) {
        println!("Error: {message}");
        self.reported_error.set(true);
    }

    pub fn has_reported_error(&self) -> bool {
        self.reported_error.get()
    }

    pub fn check_result<T>(
        &self,
        result: Result<T, ConfigError>,
        fallback: T,
    ) -> Result<T, ConfigError> {
        match result {
            Err(error) if self.check && error.java_class() != "java.lang.StackOverflowError" => {
                self.report_error(error.short_message().as_deref().unwrap_or("null"));
                Ok(fallback)
            }
            result => result,
        }
    }

    pub fn properties(&self) -> &Properties {
        &self.properties
    }

    pub fn maxdepth(&self) -> i32 {
        self.maxdepth
    }

    #[track_caller]
    fn debug(&self, name: &str, value: impl fmt::Display) {
        match self.debug {
            DebugConfig::Off => {}
            DebugConfig::Regular => eprintln!("DEBUG {name} = {value}"),
            DebugConfig::Context => {
                let caller = std::panic::Location::caller();
                eprintln!("DEBUG {name} = {value}\n  at {caller}");
            }
        }
    }

    #[track_caller]
    fn debug_default(&self, name: &str, value: impl fmt::Display) {
        self.debug(name, format_args!("{value} (DEFAULT)"));
        if self.check {
            println!("Warning: Property {name} = {value} (DEFAULT)");
        }
    }

    #[track_caller]
    pub fn contains(&self, name: &str) -> bool {
        let present = self.properties.contains_key(name);
        self.debug(name, present);
        present
    }

    /// `true` only for a value equal to "true" ignoring case; any other non-blank value is `false`.
    #[track_caller]
    pub fn get_boolean(&self, name: &str) -> Result<bool, ConfigError> {
        self.check_result(self.boolean(name), false)
    }

    #[track_caller]
    fn boolean(&self, name: &str) -> Result<bool, ConfigError> {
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
        let result = value.eq_ignore_ascii_case("true");
        self.debug(name, result);
        Ok(result)
    }

    #[track_caller]
    pub fn get_boolean_or(&self, name: &str, default: bool) -> Result<bool, ConfigError> {
        self.or_default(name, self.boolean(name), default, default)
    }

    #[track_caller]
    pub fn get_int(&self, name: &str) -> Result<i32, ConfigError> {
        self.check_result(self.required(name, INT).map(|n| n.int_value()), 0)
    }

    #[track_caller]
    pub fn get_int_or(&self, name: &str, default: i32) -> Result<i32, ConfigError> {
        self.or_default(
            name,
            self.number(name, INT.with_default(1))
                .map(|n| n.int_value()),
            default,
            default,
        )
    }

    #[track_caller]
    pub fn get_long(&self, name: &str) -> Result<i64, ConfigError> {
        self.check_result(self.required(name, LONG).map(|n| n.long_value()), 0)
    }

    #[track_caller]
    pub fn get_long_or(&self, name: &str, default: i64) -> Result<i64, ConfigError> {
        self.or_default(
            name,
            self.number(name, LONG.with_default(2))
                .map(|n| n.long_value()),
            default,
            default,
        )
    }

    #[track_caller]
    pub fn get_double(&self, name: &str) -> Result<f64, ConfigError> {
        self.check_result(
            self.required(name, DOUBLE).map(|n| n.double_value()),
            0.0,
        )
    }

    #[track_caller]
    pub fn get_double_or(&self, name: &str, default: f64) -> Result<f64, ConfigError> {
        self.or_default(
            name,
            self.number(name, DOUBLE.with_default(2))
                .map(|n| n.double_value()),
            default,
            JavaDouble(default),
        )
    }

    /// The value of an expression before narrowing: an arbitrary-precision integer or a double.
    #[track_caller]
    pub fn get_number(&self, name: &str) -> Result<Number, ConfigError> {
        self.required(name, INT)
    }

    /// [`Self::number`] for a getter without a default. An undefined reference is reported
    /// as a bad value here only, because it makes the other getters return their default.
    #[track_caller]
    fn required(&self, name: &str, narrowing: Narrowing) -> Result<Number, ConfigError> {
        self.number(name, narrowing).map_err(|error| match error {
            ConfigError::Missing { name: missing, .. }
                if !self.properties.compat_1_0_5 && self.properties.peek(&missing).is_none() =>
            {
                match self.properties.peek(name) {
                    None => ConfigError::missing(name),
                    Some(value) if !jep::parse(value).is_valid() => {
                        ConfigError::illegal(name, format!("syntax error in \"{value}\""))
                    }
                    Some(value) if java_trim(value) == missing => ConfigError::illegal(
                        name,
                        format!("\"{missing}\" is neither a number nor the name of a property"),
                    ),
                    Some(value) => ConfigError::illegal(
                        name,
                        format!("cannot evaluate \"{value}\": no property is named \"{missing}\""),
                    ),
                }
            }
            error => error,
        })
    }

    #[track_caller]
    fn number(&self, name: &str, narrowing: Narrowing) -> Result<Number, ConfigError> {
        let value = self.get_val(name, name, 0)?;
        match &value {
            Ok(Number::Int(value)) => self.debug(name, value),
            Ok(Number::Double(value)) => self.debug(name, JavaDouble(*value)),
            Err(_) => self.debug(name, "null"),
        }
        value.map_err(|failure| {
            if !self.properties.compat_1_0_5 {
                return ConfigError::illegal(name, failure);
            }
            ConfigError::Java {
                class: "java.lang.NullPointerException",
                message: Some(format!(
                    "Cannot invoke \"java.lang.Number.{}()\" because \"<local{}>\" is null",
                    narrowing.method, narrowing.slot
                )),
            }
        })
    }

    /// `getVal`. `Ok(Err(_))` stands for the `null` JEP returns for an expression it cannot
    /// parse or evaluate, and says which one that was. It is passed on to the referring
    /// expression, which then fails too.
    fn get_val(
        &self,
        initial: &str,
        property: &str,
        depth: i32,
    ) -> Result<Result<Number, String>, ConfigError> {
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
        let mut failure = None;
        for symbol in &expression.symbols {
            let value = match self.get_val(initial, symbol, depth + 1)? {
                Ok(number) => Some(number),
                Err(reason) => {
                    failure.get_or_insert(reason);
                    None
                }
            };
            variables.insert(symbol.clone(), value);
        }
        match jep::evaluate(&expression, &variables, self.properties.compat_1_0_5) {
            Ok(value) => match number_from_value(value) {
                Err(_) if !self.properties.compat_1_0_5 => Err(ConfigError::illegal(
                    initial,
                    format!("{s} is not a number"),
                )),
                number => number.map(Ok),
            },
            Err(error) => {
                eprintln!("{error}\n");
                Ok(Err(failure.unwrap_or_else(|| {
                    let problem = if expression.is_valid() {
                        "cannot evaluate"
                    } else {
                        "syntax error in"
                    };
                    if property == initial {
                        format!("{problem} \"{s}\"")
                    } else {
                        format!("{problem} \"{s}\", the value of {property}")
                    }
                })))
            }
        }
    }

    /// The value with characters up to U+0020 stripped from both ends.
    #[track_caller]
    pub fn get_string(&self, name: &str) -> Result<String, ConfigError> {
        self.check_result(self.string(name), String::new())
    }

    #[track_caller]
    fn string(&self, name: &str) -> Result<String, ConfigError> {
        let value = self
            .properties
            .get(name)
            .ok_or_else(|| ConfigError::missing(name))?;
        self.debug(name, value);
        Ok(java_trim(value).to_string())
    }

    #[track_caller]
    pub fn get_string_or(&self, name: &str, default: &str) -> String {
        match self.string(name) {
            Ok(value) => value,
            Err(_) => {
                self.debug_default(name, default);
                default.to_string()
            }
        }
    }

    /// Reads the name of a protocol and returns its pid.
    #[track_caller]
    pub fn get_pid(&self, name: &str) -> Result<i32, ConfigError> {
        self.check_result(self.pid(name), 0)
    }

    #[track_caller]
    fn pid(&self, name: &str) -> Result<i32, ConfigError> {
        self.lookup_pid(&self.string(name)?)
    }

    /// The default also covers a value that names no protocol.
    #[track_caller]
    pub fn get_pid_or(&self, name: &str, default: i32) -> Result<i32, ConfigError> {
        self.or_default(name, self.pid(name), default, default)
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
    #[track_caller]
    pub fn get_class_string(&self, name: &str) -> Result<&str, ConfigError> {
        let value = self
            .properties
            .get(name)
            .ok_or_else(|| ConfigError::missing(name))?;
        self.debug(name, value);
        Ok(value)
    }

    /// `getClass` up to the point of loading: the fully-qualified name the component's
    /// class-name string stands for among the classes of `registry`.
    #[track_caller]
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
    #[track_caller]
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
        let include = self.get_optional_string(&format!("{PAR_INCLUDE}.{name}"));
        let (parameter, order) = match include {
            Some(order) => (PAR_INCLUDE, Some(order)),
            None => (
                PAR_ORDER,
                self.get_optional_string(&format!("{PAR_ORDER}.{name}")),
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
        for name in &names {
            self.properties.get(name);
        }
        Ok(names)
    }
    #[track_caller]
    pub fn get_optional_string(&self, name: &str) -> Option<String> {
        match self.string(name) {
            Ok(value) => Some(value),
            Err(_) => {
                self.debug_default(name, "null");
                None
            }
        }
    }

    #[track_caller]
    fn or_default<T>(
        &self,
        name: &str,
        result: Result<T, ConfigError>,
        default: T,
        display: impl fmt::Display,
    ) -> Result<T, ConfigError> {
        match result {
            Err(error) if error.is_missing() => {
                self.debug_default(name, display);
                Ok(default)
            }
            Err(error) => {
                if error.java_class() != "java.lang.StackOverflowError" {
                    self.debug_default(name, display);
                }
                self.check_result(Err(error), default)
            }
            ok => ok,
        }
    }
}

/// The symbols of an expression in the order `ConfigContainer` resolves them, and
/// whether the expression parses.
pub fn expression_symbols(expression: &str) -> (Vec<String>, bool) {
    let parsed = jep::parse(expression);
    let valid = parsed.is_valid();
    (parsed.symbols, valid)
}
