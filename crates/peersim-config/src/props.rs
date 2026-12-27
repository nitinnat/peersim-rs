//! Loading of properties: `ConfigProperties` (command line, `java.util.Properties`
//! syntax) and `ParsedProperties` (the PeerSim config file syntax).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;

/// Starts the line in [`Loaded::problems`] about an argument `!name` without such a property.
pub const NOTHING_REMOVED: &str = "ConfigProperties: no property to remove: ";

/// The key/value store behind a configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties {
    /// Keeps the defects of PeerSim 1.0.5 that docs/ROADMAP.md lists as fixed.
    pub compat_1_0_5: bool,
    map: HashMap<String, Property>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Property {
    value: String,
    read: Cell<bool>,
    /// Set on the command line, with no value in a file loaded before, or swept.
    added: bool,
}

/// Why loading one source stopped.
#[derive(Debug)]
pub enum LoadError {
    /// The file could not be read. `ConfigProperties` then treats the argument as a property.
    Io(std::io::Error),
    /// The parser printed this line to stderr and called `System.exit(1)`.
    Exit(String),
    /// A Java exception of this class and message was thrown. Properties set before it stay set.
    Exception {
        class: &'static str,
        message: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "{e}"),
            LoadError::Exit(message) => write!(f, "{message}"),
            LoadError::Exception { class, message } => write!(f, "{class}: {message}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Result of `ParsedProperties(String[])` when the JVM would have kept running.
#[derive(Debug)]
pub struct Loaded {
    pub properties: Properties,
    /// What was written to stderr, one entry per `println`.
    pub stderr: Vec<String>,
    /// Those of these lines that are about an error or a removal of nothing.
    pub problems: Vec<String>,
}

/// `ParsedProperties(String[])` ended in `System.exit(1)`.
#[derive(Debug)]
pub struct LoadExit {
    /// What was written to stderr up to the exit, one entry per `println`.
    pub stderr: Vec<String>,
    /// Those of these lines that are about an error.
    pub problems: Vec<String>,
}

impl fmt::Display for LoadExit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.stderr.last().map_or("", String::as_str))
    }
}

impl std::error::Error for LoadExit {}

/// `String.trim()`: strips everything up to U+0020 from both ends.
pub(crate) fn java_trim(s: &str) -> &str {
    s.trim_matches(|c| c <= ' ')
}

/// `BufferedReader.readLine()` until the end of the text.
fn java_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let line = &rest[..end];
        let terminator = if rest[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        rest = rest.get(end + terminator..).unwrap_or("");
        Some(line)
    })
}

fn malformed_escape() -> LoadError {
    LoadError::Exception {
        class: "java.lang.IllegalArgumentException",
        message: "Malformed \\uxxxx encoding.".to_string(),
    }
}

/// `Properties.loadConvert`.
fn load_convert(chars: &[u16]) -> Result<String, LoadError> {
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != b'\\' as u16 || i == chars.len() {
            out.push(c);
            continue;
        }
        let escaped = chars[i];
        i += 1;
        out.push(match escaped as u8 as char {
            _ if escaped > 0x7f => escaped,
            'u' => {
                let hex = chars.get(i..i + 4).ok_or_else(malformed_escape)?;
                i += 4;
                hex.iter().try_fold(0u16, |acc, &h| {
                    char::from_u32(h as u32)
                        .and_then(|h| h.to_digit(16))
                        .map(|d| acc << 4 | d as u16)
                        .ok_or_else(malformed_escape)
                })?
            }
            't' => b'\t' as u16,
            'r' => b'\r' as u16,
            'n' => b'\n' as u16,
            'f' => 0x0c,
            _ => escaped,
        });
    }
    Ok(String::from_utf16_lossy(&out))
}

/// `Properties.LineReader`: the logical lines of ISO-8859-1 input, with comments and
/// blank lines dropped and continuation lines joined.
fn logical_lines(bytes: &[u8]) -> Vec<Vec<u16>> {
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut skip_white_space = true;
    let mut appended_line_begin = false;
    let mut preceding_backslash = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        i += 1;
        if skip_white_space {
            if matches!(c, b' ' | b'\t' | 0x0c)
                || (!appended_line_begin && matches!(c, b'\r' | b'\n'))
            {
                continue;
            }
            skip_white_space = false;
            appended_line_begin = false;
        }
        if line.is_empty() && matches!(c, b'#' | b'!') {
            match bytes[i..].iter().position(|b| matches!(b, b'\r' | b'\n')) {
                Some(end) => i += end + 1,
                None => return lines,
            }
            skip_white_space = true;
            continue;
        }
        if !matches!(c, b'\n' | b'\r') {
            line.push(c as u16);
            preceding_backslash = c == b'\\' && !preceding_backslash;
            continue;
        }
        if line.is_empty() {
            skip_white_space = true;
            continue;
        }
        if i >= bytes.len() {
            break;
        }
        if preceding_backslash {
            line.pop();
            skip_white_space = true;
            appended_line_begin = true;
            preceding_backslash = false;
            if c == b'\r' && bytes[i] == b'\n' {
                i += 1;
            }
        } else {
            lines.push(std::mem::take(&mut line));
            skip_white_space = true;
            appended_line_begin = false;
        }
    }
    if !line.is_empty() {
        if preceding_backslash {
            line.pop();
        }
        lines.push(line);
    }
    lines
}

impl Properties {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let property = self.map.get(name)?;
        property.read.set(true);
        Some(&property.value)
    }

    /// [`Self::get`] without counting as a read.
    pub(crate) fn peek(&self, name: &str) -> Option<&str> {
        self.map.get(name).map(|property| property.value.as_str())
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let property = Property {
            value: value.into(),
            ..Property::default()
        };
        self.map.insert(name.into(), property);
    }

    pub fn remove(&mut self, name: &str) {
        self.map.remove(name);
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// The properties that only the command line sets, or that [`Self::mark_swept`] named, and that
    /// nothing has read, sorted.
    pub fn unread_overrides(&self) -> Vec<&str> {
        let mut names: Vec<_> = self
            .map
            .iter()
            .filter(|(_, property)| property.added && !property.read.get())
            .map(|(name, _)| name.as_str())
            .collect();
        names.sort_unstable();
        names
    }

    /// Makes [`Self::unread_overrides`] cover this property even if a file sets it too.
    pub fn mark_swept(&mut self, name: &str) {
        if let Some(property) = self.map.get_mut(name) {
            property.added = true;
        }
    }

    /// The property names, in no particular order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// `new ParsedProperties(args)`, which is what `peersim.Simulator.main` builds its
    /// configuration from. Each argument is loaded as a config file if it can be read
    /// as one, and otherwise as a line of a `java.util.Properties` file.
    ///
    /// Unless `compat_1_0_5` is set, `!name` removes a property that an earlier argument set. In
    /// Java this is a comment, which sets nothing. Also, an argument that must have been meant as a file is an
    /// error instead: a path without a value, or a first argument that is neither `key=value`
    /// nor a global setting when the other arguments define no protocol.
    pub fn from_args<S: AsRef<str>>(
        args: &[S],
        compat_1_0_5: bool,
    ) -> Result<Loaded, LoadExit> {
        let mut properties = Properties {
            compat_1_0_5,
            ..Properties::default()
        };
        let mut stderr = Vec::new();
        let mut problems = Vec::new();
        let mut unreadable = None;
        let mut is_path = false;
        for (index, arg) in args.iter().enumerate() {
            let arg = arg.as_ref();
            let mut removed_nothing = None;
            let mut result = properties
                .load_file(arg)
                .map(|()| format!("File {arg} loaded."));
            if let Err(LoadError::Io(error)) = &result {
                let key = arg.split(['=', ':', ' ', '\t']).next().unwrap_or("");
                let removed = arg
                    .strip_prefix('!')
                    .filter(|name| !compat_1_0_5 && !name.contains(['\n', '\r']));
                let bare_path = key == arg && arg.contains('/') && removed.is_none();
                let is_setting = key == "simulation.nodefaultcycle"
                    || key != arg
                        && ["simulation.", "network.", "random."]
                            .iter()
                            .any(|section| key.starts_with(section));
                if bare_path
                    || index == 0
                        && !is_setting
                        && (!arg.contains('=') || key.contains('/'))
                {
                    is_path |= bare_path;
                    unreadable.get_or_insert_with(|| {
                        format!("cannot read configuration file: {arg}: {error}")
                    });
                }
                result = match removed {
                    Some(name) => properties.remove_override(name).map(|found| {
                        removed_nothing = (!found).then(|| format!("{NOTHING_REMOVED}{name}"));
                        format!("Property '{name}' removed.")
                    }),
                    None => properties
                        .load_override(arg)
                        .map(|()| format!("Property '{arg}' set.")),
                };
            }
            if let Some(message) = removed_nothing {
                stderr.push(message.clone());
                problems.push(message);
                continue;
            }
            match result {
                Ok(message) => stderr.push(format!("ConfigProperties: {message}")),
                Err(LoadError::Exit(message)) => {
                    stderr.push(message.clone());
                    problems.push(message);
                    return Err(LoadExit { stderr, problems });
                }
                Err(e) => {
                    let message = format!("ConfigProperties: {e}");
                    stderr.push(message.clone());
                    problems.push(message);
                }
            }
        }
        match unreadable {
            Some(message) if !compat_1_0_5 && (is_path || !properties.define_protocol()) => {
                Err(LoadExit {
                    stderr: vec![message.clone()],
                    problems: vec![message],
                })
            }
            _ => Ok(Loaded { properties, stderr, problems }),
        }
    }

    fn define_protocol(&self) -> bool {
        self.names()
            .filter_map(|name| name.strip_prefix("protocol."))
            .any(|name| !name.contains('.'))
    }

    fn load_override(&mut self, property: &str) -> Result<(), LoadError> {
        let mut overrides = Properties::new();
        let result = overrides.load_property_string(property);
        for (name, property) in overrides.map {
            self.set_override(name, property.value);
        }
        result
    }

    /// Returns whether there was such a property.
    fn remove_override(&mut self, name: &str) -> Result<bool, LoadError> {
        if name.is_empty() || name.contains(['=', ':', ' ', '\t', '\x0c']) {
            return Err(LoadError::Exit(format!(
                "Error: !{name} should be ! and the name of the property to remove"
            )));
        }
        Ok(self.map.remove(name).is_some())
    }

    /// Sets a property like an argument `name=value` of [`Self::from_args`], but takes the value
    /// as it is, without escapes.
    pub fn set_override(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name = name.into();
        let property = Property {
            value: value.into(),
            added: self.map.get(&name).is_none_or(|earlier| earlier.added),
            ..Property::default()
        };
        self.map.insert(name, property);
    }

    /// `ParsedProperties.load(fileName)`. The file is decoded as UTF-8, the default
    /// charset of the pinned JDK.
    pub fn load_file(&mut self, path: &str) -> Result<(), LoadError> {
        let bytes = std::fs::read(path).map_err(LoadError::Io)?;
        self.load_parsed(&String::from_utf8_lossy(&bytes))
    }

    /// `ParsedProperties.load` on the text of a config file.
    pub fn load_parsed(&mut self, text: &str) -> Result<(), LoadError> {
        self.parse_stream(&mut java_lines(text), "", 0, 0, &mut HashSet::new())
            .map(|_| ())
    }

    fn parse_stream<'a>(
        &mut self,
        input: &mut impl Iterator<Item = &'a str>,
        prefix: &str,
        pars: usize,
        mut lines: usize,
        prefixes: &mut HashSet<String>,
    ) -> Result<usize, LoadError> {
        if prefix == "." {
            return Err(LoadError::Exit(format!(
                "Error at line {lines}: bracket block not associated with any configuration entry"
            )));
        }
        if !prefixes.insert(prefix.to_string()) {
            return Err(LoadError::Exit(format!(
                "Error at line {lines}: multiple bracket blocks referring to the same configuration entry {prefix}"
            )));
        }
        let mut complete = true;
        let mut line = String::new();
        let mut last = String::new();
        while let Some(part) = input.next() {
            lines += 1;
            if complete {
                line.clear();
            }
            let part = java_trim(part.split('#').next().unwrap_or(""));
            if part.is_empty() {
                continue;
            }
            complete = !part.ends_with('\\');
            if !complete && !self.compat_1_0_5 {
                let kept = part[..part.len() - 1].trim_end_matches(|c| c <= ' ');
                if !kept.is_empty() {
                    line.push_str(kept);
                    line.push(' ');
                }
                continue;
            }
            if !complete {
                // substring(0, length-2): the character before the backslash goes too
                let mut kept = part.chars();
                kept.next_back();
                match kept.next_back() {
                    None => {
                        return Err(LoadError::Exception {
                            class: "java.lang.StringIndexOutOfBoundsException",
                            message: "Range [0, -1) out of bounds for length 1".to_string(),
                        })
                    }
                    Some(c) => {
                        line.push_str(kept.as_str());
                        // Java cuts a UTF-16 unit, which leaves half of a surrogate pair
                        if c.len_utf16() == 2 {
                            line.push(char::REPLACEMENT_CHARACTER);
                        }
                    }
                }
                line.push(' ');
                continue;
            }
            line.push_str(part);
            if line == "{" {
                lines = self.parse_stream(input, &format!("{last}."), pars + 1, lines, prefixes)?;
            } else if line == "}" {
                if pars == 0 {
                    return Err(LoadError::Exit(format!(
                        "Error: Additional }} at line {lines} when parsing the configuration file"
                    )));
                }
                return Ok(lines);
            } else {
                // split("[\\s:=]+", 2)
                let separator =
                    |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r' | ':' | '=');
                let (key, value) = match line.find(separator) {
                    Some(start) => (&line[..start], line[start..].trim_start_matches(separator)),
                    None => (line.as_str(), ""),
                };
                last = format!("{prefix}{key}");
                self.set(last.clone(), value);
            }
        }
        match pars {
            0 => Ok(lines),
            1 => Err(LoadError::Exit(
                "Error: One closing bracket ('}') is missing".to_string(),
            )),
            _ => Err(LoadError::Exit(format!(
                "Error: {pars} closing brackets ('}}') are missing"
            ))),
        }
    }

    /// `ConfigProperties.loadPropertyString`: the string is loaded as a
    /// `java.util.Properties` file. Its UTF-8 bytes are read as ISO-8859-1, as the
    /// original does, so characters outside ASCII do not survive.
    pub fn load_property_string(&mut self, property: &str) -> Result<(), LoadError> {
        let mut bytes = property.as_bytes().to_vec();
        bytes.push(b'\n');
        for line in logical_lines(&bytes) {
            let is = |i: usize, set: &[u8]| set.iter().any(|&c| line[i] == c as u16);
            let mut key_len = 0;
            let mut value_start = line.len();
            let mut has_separator = false;
            let mut preceding_backslash = false;
            while key_len < line.len() {
                if !preceding_backslash && is(key_len, b"=: \t\x0c") {
                    value_start = key_len + 1;
                    has_separator = is(key_len, b"=:");
                    break;
                }
                preceding_backslash = is(key_len, b"\\") && !preceding_backslash;
                key_len += 1;
            }
            while value_start < line.len() {
                if !is(value_start, b" \t\x0c") {
                    if has_separator || !is(value_start, b"=:") {
                        break;
                    }
                    has_separator = true;
                }
                value_start += 1;
            }
            let key = load_convert(&line[..key_len])?;
            let value = load_convert(&line[value_start..])?;
            self.set(key, value);
        }
        Ok(())
    }
}
