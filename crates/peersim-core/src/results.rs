//! Rows of named values that controls report next to what they print, the files they are written
//! to, and [`run`], which returns them to a program.
//!
//! ```
//! use peersim_core::cli::Stock;
//! use peersim_core::{results, Properties, Value};
//!
//! let mut properties = Properties::new();
//! properties.load_parsed(
//!     "random.seed 1
//!      simulation.cycles 3
//!      network.size 10
//!      protocol.v SingleValueHolder
//!      init.v LinearDistribution
//!      init.v.protocol v
//!      init.v.max 10
//!      init.v.min 1
//!      control.o SingleValueObserver
//!      control.o.protocol v",
//! )?;
//! let outcome = results::run::<Stock>(properties);
//! outcome.result?;
//! assert_eq!(outcome.rows.len(), 3);
//! assert_eq!(outcome.rows[2].control, "control.o");
//! assert_eq!(outcome.rows[2].time, 2);
//! assert_eq!(outcome.rows[2].get("average"), Some(&Value::Float(5.5)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::cli::{self, Components};
use crate::error::{SimError, SimResult};
use crate::protocol::Num;
use crate::registry::Registry;
use crate::sim::{Sim, TraceObserver, UntracedRng, POST_SIMULATION};
use peersim_config::{log, Config, Properties};
use peersim_javafmt::JavaDouble;
use peersim_javarand::JavaRandom;
use peersim_kernel::IncrementalStats;
use peersim_trace::NullTracer;
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::fmt::{self, Write as _};
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, Write};
use std::iter;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Text(String),
    /// Several values in one cell, such as one for each node. See [`Table`] for how files show it.
    List(Vec<Value>),
}

impl Value {
    /// The number that `text` is, or else the text.
    pub fn parse(text: &str) -> Self {
        if let Ok(value) = text.parse() {
            return Value::Int(value);
        }
        match text {
            "NaN" => Value::Float(f64::NAN),
            "Infinity" => Value::Float(f64::INFINITY),
            "-Infinity" => Value::Float(f64::NEG_INFINITY),
            _ => match text.parse::<f64>() {
                Ok(value) if value.is_finite() => Value::Float(value),
                _ => Value::Text(text.to_string()),
            },
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::Int(value) => Some(value as f64),
            Value::Float(value) => Some(value),
            Value::Text(_) | Value::List(_) => None,
        }
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Value::Text(text) => write_json_string(text, out),
            // JSON has no such numbers
            Value::Float(value) if !value.is_finite() => write_json_string(&self.to_string(), out),
            Value::List(values) => {
                out.push('[');
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    value.write_json(out);
                }
                out.push(']');
            }
            _ => {
                let _ = write!(out, "{self}");
            }
        }
    }
}

/// Numbers look as they do on stdout, and lists as in JSON.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(value) => write!(f, "{value}"),
            Value::Float(value) => write!(f, "{}", JavaDouble(*value)),
            Value::Text(text) => f.write_str(text),
            Value::List(_) => {
                let mut text = String::new();
                self.write_json(&mut text);
                f.write_str(&text)
            }
        }
    }
}

macro_rules! from_int {
    ($($t:ty)*) => {$(
        impl From<$t> for Value {
            fn from(value: $t) -> Self {
                Value::Int(value as i64)
            }
        }
    )*};
}

from_int!(i32 i64 u32 u64 usize);

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Float(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::Text(value.to_string())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::Text(value)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(values: Vec<T>) -> Self {
        Value::List(values.into_iter().map(Into::into).collect())
    }
}

impl From<Num> for Value {
    fn from(value: Num) -> Self {
        match value {
            Num::Int(value) => value.into(),
            Num::Long(value) => value.into(),
            // widening would add digits that stdout does not show
            Num::Float(_) => Value::parse(&value.to_string()),
            Num::Double(value) => value.into(),
        }
    }
}

/// What a control reported with one call of [`Sim::report`].
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Counts from 1, like `EXP` in sweeps.
    pub experiment: i32,
    pub time: i64,
    /// The configuration name, like `control.avgo`.
    pub control: String,
    /// Whether it is from the run of the control after the end of the simulation, which `FINAL`
    /// asks for.
    pub is_final: bool,
    pub values: Vec<(String, Value)>,
}

impl Row {
    pub fn get(&self, column: &str) -> Option<&Value> {
        self.values.iter().find(|(name, _)| name == column).map(|(_, value)| value)
    }

    /// The row as one line of JSON, for [`Row::from_json`].
    pub fn to_json(&self) -> String {
        let leading = [
            ("experiment", Value::from(self.experiment)),
            ("time", self.time.into()),
            ("control", self.control.as_str().into()),
            ("final", i64::from(self.is_final).into()),
        ];
        let values = self.values.iter().map(|(name, value)| (name.as_str(), value));
        json_object(leading.iter().map(|(name, value)| (*name, value)).chain(values))
    }

    pub fn from_json(line: &str) -> Option<Self> {
        let mut cells = parse_json_object(line)?;
        let values = cells.split_off(cells.len().min(4));
        let Ok(
            [(_, Value::Int(experiment)), (_, Value::Int(time)), (_, control), (_, Value::Int(is_final))],
        ) = <[_; 4]>::try_from(cells)
        else {
            return None;
        };
        Some(Row {
            experiment: experiment as i32,
            time,
            control: control.to_string(),
            is_final: is_final != 0,
            values,
        })
    }
}

/// The columns of [`IncrementalStats`], in the order in which it is printed.
pub fn stats_columns(stats: &IncrementalStats) -> [(&'static str, Value); 7] {
    [
        ("min", stats.min().into()),
        ("max", stats.max().into()),
        ("n", stats.n().into()),
        ("average", stats.average().into()),
        ("variance", stats.var().into()),
        ("min_count", stats.min_count().into()),
        ("max_count", stats.max_count().into()),
    ]
}

/// What became of a simulation that [`run`] ran. After a failure, the rest is what there was
/// until then.
#[derive(Clone, Debug)]
#[must_use]
pub struct Outcome {
    pub result: SimResult<()>,
    pub rows: Vec<Row>,
    pub stdout: String,
    /// The log, which the commands write to stderr. It does not include the error.
    pub stderr: String,
    /// Properties set only by an argument of [`Properties::from_args`] that nothing read.
    pub warnings: Vec<String>,
}

#[derive(Clone, Default)]
struct Buffer(Rc<RefCell<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs a simulation in this thread. It prints nothing and reads no environment variable, so
/// several threads can each run one. [`Properties::from_args`] loads files and overrides, and
/// [`Properties::set`] sets single properties. For sweeps there is `peersim_range::sweep::points`.
///
/// The simulation shares the process with the caller: a component that calls `exit` ends both.
pub fn run<C: Components>(properties: Properties) -> Outcome {
    run_point::<C>(properties, None, &OnceCell::new())
}

/// [`run`] for a point of a sweep, with the parameters of [`cli::run_point`].
#[doc(hidden)]
pub fn run_point<C: Components>(
    properties: Properties,
    before_files: Option<Box<dyn FnOnce()>>,
    registry: &OnceCell<Rc<Registry<UntracedRng>>>,
) -> Outcome {
    let log = log::Capture::new();
    let stdout = Buffer::default();
    let rows = Rc::new(RefCell::new(Vec::new()));
    let mut warnings = Vec::new();
    let result = Config::new(properties).map_err(SimError::Config).and_then(|config| {
        let registry = Rc::clone(registry.get_or_init(|| Rc::new(cli::registered::<C, _>())));
        let rng = JavaRandom::with_observer(0, TraceObserver(NullTracer));
        let mut sim = Sim::new(config, registry, rng, Box::new(stdout.clone()), 0);
        sim.before_files = before_files;
        let collected = Rc::clone(&rows);
        sim.on_report(move |row| collected.borrow_mut().push(row));
        let result = cli::execute(&mut sim).unwrap_or_else(|panic| {
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied());
            Err(SimError::runtime(message.unwrap_or("a component panicked")))
        });
        let finished = sim.finish().map_err(|error| SimError::runtime(error.to_string()));
        if result?.is_none() {
            return Err(SimError::illegal_argument(
                "the configuration sets neither simulation.cycles nor simulation.endtime",
            ));
        }
        warnings = cli::unread_warnings(&sim);
        finished
    });
    Outcome {
        result,
        rows: rows.take(),
        stdout: String::from_utf8_lossy(&stdout.0.take()).into_owned(),
        stderr: log.take(),
        warnings,
    }
}

/// The column names of a table of [`Row`]s: the experiment, the parameters of a sweep, the time,
/// the control, whether the row is final (1 or 0), and then every column that any control has reported so far.
///
/// A name that another column has already gets a `_` appended.
pub struct Header {
    leading: Vec<String>,
    /// The reported names with those in the table.
    reported: Vec<(String, String)>,
}

impl Header {
    /// `params` are the names of the sweep's parameters.
    pub fn new<'a>(params: impl IntoIterator<Item = &'a String>) -> Self {
        let mut leading = FIXED.map(String::from).to_vec();
        for param in params {
            leading.push(unique(param, leading.iter()));
        }
        leading[1..].rotate_left(FIXED.len() - 1);
        Header { leading, reported: Vec::new() }
    }

    /// Adds the columns of `row` that are new, and returns how many there were.
    pub fn add(&mut self, row: &Row) -> usize {
        let known = self.reported.len();
        for (name, _) in &row.values {
            if !self.reported.iter().any(|(reported, _)| reported == name) {
                let shown = unique(name, self.names());
                self.reported.push((name.clone(), shown));
            }
        }
        self.reported.len() - known
    }

    pub fn names(&self) -> impl Iterator<Item = &String> + Clone {
        self.leading.iter().chain(self.reported.iter().map(|(_, shown)| shown))
    }

    /// The cells of a row that was added, one for each name. `params` are the values of the
    /// parameters given to [`Header::new`].
    pub fn cells<'a>(
        &'a self,
        params: &'a [Value],
        row: &'a Row,
    ) -> impl Iterator<Item = Option<Cow<'a, Value>>> {
        let end =
            [row.time.into(), row.control.as_str().into(), i64::from(row.is_final).into()];
        iter::once(row.experiment.into())
            .map(Cow::Owned)
            .chain(params.iter().map(Cow::Borrowed))
            .chain(end.map(Cow::Owned))
            .map(Some)
            .chain(self.reported.iter().map(|(name, _)| row.get(name).map(Cow::Borrowed)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The cells of columns that a control lacks are empty. A [`Value::List`] is one quoted cell
    /// with its JSON, such as `"[1.0,2.5]"`.
    Csv,
    /// One JSON object per line, which leaves out the columns that a control lacks.
    JsonLines,
}

impl Format {
    /// The format of the option `--results-format`.
    pub fn named(name: &str) -> Result<Self, String> {
        match name {
            "csv" => Ok(Format::Csv),
            "jsonl" => Ok(Format::JsonLines),
            _ => Err("--results-format must be csv or jsonl".into()),
        }
    }

    fn of(path: &Path) -> io::Result<Self> {
        let extension = path.extension().and_then(|extension| extension.to_str());
        extension.and_then(|extension| Self::named(extension).ok()).ok_or_else(|| {
            let path = path.display();
            io::Error::other(format!("{path}: the name has to end in .csv or .jsonl without --results-format"))
        })
    }
}

/// A results file with one line per [`Row`] and the columns of [`Header`].
pub struct Table {
    path: PathBuf,
    file: BufWriter<File>,
    format: Format,
    header: Header,
    header_len: usize,
    error: Option<io::Error>,
}

fn unique<'a>(name: &str, taken: impl Iterator<Item = &'a String> + Clone) -> String {
    let mut name = name.to_string();
    while taken.clone().any(|other| *other == name) {
        name.push('_');
    }
    name
}

const FIXED: [&str; 4] = ["experiment", "time", "control", "final"];

impl Table {
    /// Creates or replaces the file, in the format that its extension names. `params` are the names
    /// of the sweep's parameters.
    pub fn create(path: impl AsRef<Path>, params: &[String]) -> io::Result<Self> {
        Self::create_as(path, None, params)
    }

    /// [`Table::create`] for a file with any name, if `format` is given.
    pub fn create_as(
        path: impl AsRef<Path>,
        format: Option<Format>,
        params: &[String],
    ) -> io::Result<Self> {
        let path = path.as_ref();
        let format = format.map_or_else(|| Format::of(path), Ok)?;
        let file = File::options().read(true).write(true).create(true).truncate(true).open(path);
        let mut table = Table {
            path: path.to_path_buf(),
            file: BufWriter::new(file.map_err(|error| cannot("write", path, error))?),
            format,
            header: Header::new(params),
            header_len: 0,
            error: None,
        };
        if format == Format::Csv {
            table.write_header().map_err(|error| cannot("write", path, error))?;
        }
        Ok(table)
    }

    /// Adds a row, with the values of the parameters given to [`Table::create`]. Failures show up
    /// in [`Table::finish`].
    pub fn write(&mut self, params: &[Value], row: &Row) {
        if self.error.is_none() {
            self.error = self.try_write(params, row).err();
        }
    }

    pub fn flush(&mut self) {
        if self.error.is_none() {
            self.error = self.file.flush().err();
        }
    }

    pub fn finish(&mut self) -> io::Result<()> {
        self.flush();
        self.error.take().map_or(Ok(()), |error| Err(cannot("write", &self.path, error)))
    }

    fn try_write(&mut self, params: &[Value], row: &Row) -> io::Result<()> {
        let added = self.header.add(row);
        if self.format == Format::Csv && added > 0 {
            self.widen(added)?;
        }
        let cells = self.header.cells(params, row);
        let mut line = if self.format == Format::JsonLines {
            let cells: Vec<_> =
                self.header.names().zip(cells).filter_map(|(name, cell)| Some((name, cell?))).collect();
            json_object(cells.iter().map(|(name, value)| (name.as_str(), &**value)))
        } else {
            let cells: Vec<_> =
                cells.map(|cell| cell.map_or(String::new(), |value| value.to_string())).collect();
            csv_record(cells.iter())
        };
        line.push('\n');
        self.file.write_all(line.as_bytes())
    }

    fn write_header(&mut self) -> io::Result<()> {
        let header = csv_record(self.header.names()) + "\n";
        self.header_len = header.len();
        self.file.write_all(header.as_bytes())
    }

    /// Writes the file again with columns added to its end. Most controls report first at the
    /// start of a run, when there is little to write.
    fn widen(&mut self, added: usize) -> io::Result<()> {
        self.file.flush()?;
        let mut content = Vec::new();
        self.file.rewind()?;
        self.file.get_mut().read_to_end(&mut content)?;
        let rows = &content[self.header_len..];
        self.file.rewind()?;
        self.file.get_mut().set_len(0)?;
        self.write_header()?;
        let mut quoted = false;
        for part in rows.split_inclusive(|&byte| byte == b'\n') {
            quoted ^= part.iter().filter(|&&byte| byte == b'"').count() % 2 == 1;
            if quoted {
                self.file.write_all(part)?;
                continue;
            }
            self.file.write_all(&part[..part.len() - 1])?;
            self.file.write_all(&vec![b','; added])?;
            self.file.write_all(b"\n")?;
        }
        Ok(())
    }
}

fn cannot(what: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("cannot {what} {}: {error}", path.display()))
}

fn csv_record<'a>(cells: impl Iterator<Item = &'a String>) -> String {
    let mut line = String::new();
    for (i, cell) in cells.enumerate() {
        if i > 0 {
            line.push(',');
        }
        if cell.contains([',', '"', '\n', '\r']) {
            let _ = write!(line, "\"{}\"", cell.replace('"', "\"\""));
        } else {
            line.push_str(cell);
        }
    }
    line
}

fn json_object<'a>(cells: impl Iterator<Item = (&'a str, &'a Value)>) -> String {
    let mut line = String::from("{");
    for (i, (name, value)) in cells.enumerate() {
        if i > 0 {
            line.push(',');
        }
        write_json_string(name, &mut line);
        line.push(':');
        value.write_json(&mut line);
    }
    line.push('}');
    line
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\0'..='\x1f' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

type Cells = Vec<(String, Value)>;

/// The rows of a file that [`Table`] wrote, without empty cells. The content tells the format.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<Cells>> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path).map_err(|error| cannot("read", path, error))?;
    if text.starts_with('{') {
        return text
            .lines()
            .enumerate()
            .map(|(i, line)| {
                parse_json_object(line).ok_or_else(|| {
                    io::Error::other(format!("{}: line {} is no result", path.display(), i + 1))
                })
            })
            .collect();
    }
    let mut records = parse_csv(&text).into_iter();
    let header = records.next().unwrap_or_default();
    Ok(records
        .map(|record| {
            header
                .iter()
                .zip(record)
                .filter(|(_, cell)| !cell.is_empty())
                .map(|(name, cell)| {
                    let value = parse_list_cell(&cell).unwrap_or_else(|| Value::parse(&cell));
                    (name.clone(), value)
                })
                .collect()
        })
        .collect())
}

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.next_if_eq(&'"').is_some() => cell.push('"'),
            '"' => quoted = !quoted,
            ',' if !quoted => record.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                record.push(std::mem::take(&mut cell));
                records.push(std::mem::take(&mut record));
            }
            _ => cell.push(c),
        }
    }
    records
}

/// An object without white space, as [`json_object`] writes it.
fn parse_json_object(line: &str) -> Option<Cells> {
    let mut rest = line.strip_prefix('{')?;
    let mut cells = Vec::new();
    loop {
        let name = parse_json_string(&mut rest)?;
        rest = rest.strip_prefix(':')?;
        cells.push((name, parse_json_value(&mut rest)?));
        match rest.strip_prefix(',') {
            Some(tail) => rest = tail,
            None => return (rest == "}").then_some(cells),
        }
    }
}

fn parse_json_value(rest: &mut &str) -> Option<Value> {
    if rest.starts_with('"') {
        let text = parse_json_string(rest)?;
        return Some(match text.as_str() {
            "NaN" | "Infinity" | "-Infinity" => Value::parse(&text),
            _ => Value::Text(text),
        });
    }
    if let Some(mut tail) = rest.strip_prefix('[') {
        let mut values = Vec::new();
        while !tail.starts_with(']') {
            if !values.is_empty() {
                tail = tail.strip_prefix(',')?;
            }
            values.push(parse_json_value(&mut tail)?);
        }
        *rest = &tail[1..];
        return Some(Value::List(values));
    }
    let (number, tail) = rest.split_at(rest.find([',', ']', '}'])?);
    *rest = tail;
    match Value::parse(number) {
        Value::Text(_) => None,
        value => Some(value),
    }
}

/// A list that takes up a whole CSV cell.
fn parse_list_cell(mut cell: &str) -> Option<Value> {
    let list = cell.starts_with('[').then(|| parse_json_value(&mut cell))??;
    cell.is_empty().then_some(list)
}

fn parse_json_string(rest: &mut &str) -> Option<String> {
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut text = String::new();
    loop {
        match chars.next()? {
            '"' => break,
            '\\' => match chars.next()? {
                'u' => {
                    let code = u32::from_str_radix(chars.as_str().get(..4)?, 16).ok()?;
                    text.push(char::from_u32(code)?);
                    chars.nth(3);
                }
                c => text.push(c),
            },
            c => text.push(c),
        }
    }
    *rest = chars.as_str();
    Some(text)
}

impl<R: crate::SimRng> Sim<R> {
    /// Calls `sink` with every row that is reported from now on.
    pub fn on_report(&mut self, sink: impl FnMut(Row) + 'static) {
        self.report_sink = Some(Box::new(sink));
    }

    /// Whether anything takes the rows. Ask before going through all nodes only to report them.
    pub fn is_reporting(&self) -> bool {
        self.report_sink.is_some()
    }

    /// Adds a row to the results, if anything takes them. `control` is the configuration name of
    /// the control:
    /// `sim.report(&self.prefix, [("holders", holders.into()), ("max", max.into())])`.
    /// [`stats_columns`] gives the columns of statistics. A vector becomes a list in one cell, for
    /// example with a value per node: `("values", values.into())`.
    pub fn report<'a>(
        &mut self,
        control: &str,
        values: impl IntoIterator<Item = (&'a str, Value)>,
    ) {
        let time = self.time();
        let is_final = self.state.phase == POST_SIMULATION;
        if let Some(sink) = &mut self.report_sink {
            sink(Row {
                experiment: self.experiment,
                time,
                control: control.to_string(),
                is_final,
                values: values.into_iter().map(|(name, value)| (name.to_string(), value)).collect(),
            });
        }
    }
}
