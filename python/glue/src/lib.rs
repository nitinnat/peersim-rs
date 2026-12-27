//! Turns the components of a [`Components`] type into a Python extension module.
//!
//! ```ignore
//! peersim_python::module!(mysim, Mine);
//! ```
//!
//! The module has the functions `run` and `sweep` and the classes `Results` and `SimulationError`,
//! like the Python package `peersim`, which is this macro with `peersim_protocols::Library`. The
//! README in the folder `python` of the repository has the other files that a package needs.

use peersim_config::log;
use peersim_core::cli::{self, Components};
use peersim_core::results::{self, Header, Outcome};
use peersim_core::{LoadError, Properties, SimError, Value};
use peersim_range::{checked_values, range_parts, sweep};
use pyo3::exceptions::{PyRuntimeError, PyUserWarning, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList, PyType};
use std::ffi::CString;
use std::num::NonZero;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Once;
use std::thread::{self, available_parallelism};
use std::time::Duration;
use std::{fs, io, panic};

pub use pyo3;

/// Defines the Python extension module `$name`, whose configurations can use the stock components
/// and those of `$components`.
#[macro_export]
macro_rules! module {
    ($name:ident, $components:ty) => {
        #[$crate::pyo3::pymodule]
        #[pyo3(crate = "peersim_python::pyo3")]
        fn $name(module: &$crate::pyo3::Bound<'_, $crate::pyo3::types::PyModule>) -> $crate::pyo3::PyResult<()> {
            use $crate::pyo3::{self, prelude::*, types::PyDict};

            /// Runs a simulation and returns what its observers report.
            ///
            /// `config` is the path of a configuration file, or the configuration itself if it is
            /// a string of more than one line. `overrides` sets further properties, such as
            /// `{"network.size": 1000}`. `None` removes a property, such as a flag.
            ///
            /// By default, known bugs of PeerSim are fixed. `compat_1_0_5=True` reproduces PeerSim
            /// 1.0.5 exactly, bugs included, and `False` does not. With `None`, the environment
            /// variable `PEERSIM_COMPAT` decides, as for the command `peersim`.
            ///
            /// Raises `SimulationError` if the simulation fails, and `OSError` if the file cannot
            /// be read. Other Python threads go on during the run. Ctrl-C takes effect at its end. The
            /// `KeyboardInterrupt` then has the results in an attribute `results`, which can be
            /// missing if Ctrl-C arrives before the simulation starts or just as the call returns.
            #[pyfunction]
            #[pyo3(crate = "peersim_python::pyo3")]
            #[pyo3(signature = (config, overrides=None, *, compat_1_0_5=None))]
            fn run(
                config: &Bound<'_, PyAny>,
                overrides: Option<&Bound<'_, PyDict>>,
                compat_1_0_5: Option<bool>,
            ) -> PyResult<$crate::Results> {
                $crate::run::<$components>(config, overrides, compat_1_0_5)
            }

            /// Runs a simulation for every combination of parameter values, several at a time.
            ///
            /// `ranges` maps property names to lists of values, or to strings in PeerSim's syntax
            /// for ranges, such as `"1:5"` or `"0:1|0.25"`. The last one varies fastest. They add
            /// to the ranges of the configuration, or replace those for the same property. The
            /// parameters are columns of the results.
            ///
            /// `jobs` is the number of simulations that run at once, by default one per core. The
            /// results do not depend on it. For the other arguments see `run`.
            ///
            /// If simulations fail, the others still run. `SimulationError` is raised at the end,
            /// with all results in its attribute `results`. Ctrl-C stops the sweep as soon as the
            /// simulations that are running have ended. The `KeyboardInterrupt` has the results so
            /// far in an attribute `results`, which can be missing in the same cases as for `run`.
            #[pyfunction]
            #[pyo3(crate = "peersim_python::pyo3")]
            #[pyo3(signature = (config, ranges=None, jobs=None, *, overrides=None, compat_1_0_5=None))]
            fn sweep(
                config: &Bound<'_, PyAny>,
                ranges: Option<&Bound<'_, PyDict>>,
                jobs: Option<::std::num::NonZero<usize>>,
                overrides: Option<&Bound<'_, PyDict>>,
                compat_1_0_5: Option<bool>,
            ) -> PyResult<$crate::Results> {
                $crate::sweep::<$components>(config, ranges, jobs, overrides, compat_1_0_5)
            }

            module.add_function(pyo3::wrap_pyfunction!(run, module)?)?;
            module.add_function(pyo3::wrap_pyfunction!(sweep, module)?)?;
            module.add("__version__", env!("CARGO_PKG_VERSION"))?;
            $crate::add_classes(module)
        }
    };
}

/// What the observers of a simulation or a sweep reported, as a table.
///
/// `stdout` is what the simulator printed and `stderr` its log.
#[pyclass(frozen)]
pub struct Results {
    /// The columns by name. All have the same length, with `None` for missing values. A control can
    /// also report a list in one cell.
    #[pyo3(get)]
    columns: Py<PyDict>,
    #[pyo3(get)]
    stdout: String,
    #[pyo3(get)]
    stderr: String,
}

#[pymethods]
impl Results {
    #[new]
    fn new(columns: Py<PyDict>, stdout: String, stderr: String) -> Self {
        Results { columns, stdout, stderr }
    }

    /// The rows, each a dictionary with all columns.
    fn rows<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let columns = self.columns.bind(py);
        let rows = PyList::empty(py);
        for i in 0..self.__len__(py)? {
            let row = PyDict::new(py);
            for (name, values) in columns {
                row.set_item(name, values.get_item(i)?)?;
            }
            rows.append(row)?;
        }
        Ok(rows)
    }

    /// The table as a `pandas.DataFrame`. Needs pandas.
    fn to_pandas<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py.import("pandas")?.call_method1("DataFrame", (&self.columns,))
    }

    /// The table as a `polars.DataFrame`. Needs polars.
    fn to_polars<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py.import("polars")?.call_method1("DataFrame", (&self.columns,))
    }

    fn __len__(&self, py: Python<'_>) -> PyResult<usize> {
        self.columns.bind(py).values().iter().next().map_or(Ok(0), |column| column.len())
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let names: Vec<String> = self.columns.bind(py).keys().extract()?;
        Ok(format!("<Results: {} rows of {}>", self.__len__(py)?, names.join(", ")))
    }

    fn __reduce__<'py>(
        this: &Bound<'py, Self>,
    ) -> (Bound<'py, PyType>, (Py<PyDict>, String, String)) {
        let results = this.get();
        let columns = results.columns.clone_ref(this.py());
        (this.get_type(), (columns, results.stdout.clone(), results.stderr.clone()))
    }
}

#[derive(Default)]
struct Collector {
    table: Option<(Header, Vec<Vec<Option<Value>>>)>,
    len: usize,
    stdout: String,
    stderr: String,
}

impl Collector {
    fn add(&mut self, params: Vec<(String, Value)>, outcome: Outcome) {
        self.stdout += &outcome.stdout;
        self.stderr += &outcome.stderr;
        let (names, params): (Vec<_>, Vec<_>) = params.into_iter().unzip();
        let (header, columns) = self.table.get_or_insert_with(|| {
            let header = Header::new(&names);
            let columns = header.names().map(|_| Vec::new()).collect();
            (header, columns)
        });
        for row in &outcome.rows {
            for _ in 0..header.add(row) {
                columns.push(vec![None; self.len]);
            }
            for (column, cell) in columns.iter_mut().zip(header.cells(&params, row)) {
                column.push(cell.map(|value| value.into_owned()));
            }
            self.len += 1;
        }
    }

    fn finish(self, py: Python<'_>) -> PyResult<Results> {
        let columns = PyDict::new(py);
        if let Some((header, cells)) = self.table {
            for (name, cells) in header.names().zip(cells) {
                columns.set_item(name, column(py, cells)?)?;
            }
        }
        Ok(Results { columns: columns.unbind(), stdout: self.stdout, stderr: self.stderr })
    }
}

/// Gives all cells the same type, which dataframes need: text if there is any, or else floats. If all
/// cells are lists, this holds for the elements of all of them together.
fn column(py: Python<'_>, cells: Vec<Option<Value>>) -> PyResult<Bound<'_, PyList>> {
    let has = |matches: fn(&Value) -> bool| cells.iter().flatten().any(matches);
    let lists = has(|value| matches!(value, Value::List(_)));
    if lists && !has(|value| !matches!(value, Value::List(_))) {
        let mut elements = Vec::new();
        let ends: Vec<_> = cells
            .into_iter()
            .map(|cell| match cell {
                Some(Value::List(values)) => {
                    elements.extend(values.into_iter().map(Some));
                    Some(elements.len())
                }
                _ => None,
            })
            .collect();
        let elements = column(py, elements)?;
        let mut start = 0;
        let lists = ends.into_iter().map(|end| {
            end.map(|end| elements.get_slice(std::mem::replace(&mut start, end), end))
        });
        return PyList::new(py, lists.collect::<Vec<_>>());
    }
    if lists || has(|value| matches!(value, Value::Text(_))) {
        return PyList::new(py, cells.into_iter().map(|cell| cell.map(|value| value.to_string())));
    }
    if has(|value| matches!(value, Value::Float(_))) {
        return PyList::new(py, cells.iter().map(|cell| cell.as_ref().and_then(Value::as_f64)));
    }
    PyList::new(
        py,
        cells.into_iter().map(|cell| match cell {
            Some(Value::Int(value)) => Some(value),
            _ => None,
        }),
    )
}

static ERROR: PyOnceLock<Py<PyType>> = PyOnceLock::new();

fn error(py: Python<'_>, message: String, results: Option<Results>) -> PyErr {
    let error = PyErr::from_type(ERROR.get(py).expect("the module is set up").bind(py).clone(), message);
    match results.map(|results| error.value(py).setattr("results", Py::new(py, results)?)) {
        Some(Err(failed)) => failed,
        _ => error,
    }
}

#[doc(hidden)]
pub fn add_classes(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let name = module.name()?.to_string();
    // maturin puts the module `mysim` into a package of the same name, which exports all of it
    let name = match name.split_once('.') {
        Some((package, inner)) if package == inner => inner,
        _ => &name,
    };
    let error = ERROR.get_or_try_init(py, || {
        let error = PyErr::new_type(
            py,
            &CString::new(format!("{name}.SimulationError"))?,
            Some(c"The simulator's error message.\n\nThe attribute `results` has the results from before the failure, or `None` if nothing ran."),
            Some(&py.get_type::<PyRuntimeError>()),
            None,
        )?;
        error.bind(py).setattr("results", py.None())?;
        PyResult::Ok(error)
    })?;
    module.add("SimulationError", error)?;
    module.add_class::<Results>()?;
    // for pickle, which finds a class by its module
    module.getattr("Results")?.setattr("__module__", name)?;

    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let print = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !log::captured(format_args!("{info}")) {
                print(info);
            }
        }));
    });
    Ok(())
}

fn load(
    config: &Bound<'_, PyAny>,
    overrides: Option<&Bound<'_, PyDict>>,
    compat_1_0_5: Option<bool>,
) -> PyResult<Properties> {
    let py = config.py();
    let mut properties = Properties::new();
    properties.compat_1_0_5 = match compat_1_0_5 {
        Some(compat) => compat,
        None => cli::compat_from_env().map_err(PyValueError::new_err)?,
    };
    let text = match config.extract::<String>() {
        Ok(text) if text.contains('\n') => text,
        _ => {
            let path: PathBuf = config.extract()?;
            let bytes = py.detach(|| fs::read(&path)).map_err(|error| {
                let message = format!("cannot read configuration file: {}: {error}", path.display());
                io::Error::new(error.kind(), message)
            })?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
    };
    match properties.load_parsed(&text) {
        // PeerSim 1.0.5 goes on with the properties before the error
        Err(failed @ LoadError::Exception { .. }) => {
            warn(py, &[format!("the rest of the configuration is ignored: {failed}")])?;
        }
        result => result.map_err(|failed| error(py, failed.to_string(), None))?,
    }
    for (name, value) in overrides.into_iter().flatten() {
        let name: String = name.extract()?;
        if value.is_none() {
            properties.remove(&name);
        } else {
            let value = text_of(&name, &value)?;
            properties.set_override(name, value);
        }
    }
    Ok(properties)
}

fn text_of(name: &str, value: &Bound<'_, PyAny>) -> PyResult<String> {
    match value.extract::<bool>() {
        Ok(true) => Ok("true".into()),
        Ok(false) => Err(PyValueError::new_err(format!(
            "{name}: False is ambiguous, because PeerSim's flags are on whenever the property exists. \
             To remove it, use the override None. To set it to the text, use \"false\"."
        ))),
        Err(_) => Ok(value.str()?.to_string()),
    }
}

const INCLUDE: &str = "include.range";

/// Adds a range to the configuration, or replaces its one for the same parameter.
fn add_range(properties: &mut Properties, index: usize, parameter: &str, values: &str) {
    let existing = properties
        .names()
        .filter(|name| name.strip_prefix("range.").is_some_and(|name| !name.contains('.')))
        .filter(|name| {
            let range = properties.get(name).and_then(range_parts);
            range.is_some_and(|(swept, _)| swept == parameter)
        })
        .max()
        .map(str::to_string);
    // sorts after the names of the configuration
    let name = existing.unwrap_or_else(|| format!("range.zzzz_{index:04}"));
    if let Some(included) = properties.get(INCLUDE) {
        let short = &name["range.".len()..];
        if !included.split(|c: char| !c.is_alphanumeric() && c != '_').any(|name| name == short) {
            let included = format!("{included} {short}");
            properties.set(INCLUDE, included);
        }
    }
    properties.set(name, format!("{parameter};{values}"));
}

/// The errors that a range would cause in the sweep, which knows only the name `range.*`.
fn check_range(parameter: &str, values: &str, compat_1_0_5: bool) -> Result<(), String> {
    let definition = format!("{parameter};{values}");
    let (_, list) = range_parts(&definition).ok_or_else(|| {
        format!("range of {parameter}: {values:?} is neither a range such as 1:10|3 nor a list such as 1,2,5")
    })?;
    let values = checked_values(list, compat_1_0_5)
        .map_err(|error| format!("range of {parameter}: {error}"))?;
    if values.is_empty() && !compat_1_0_5 {
        return Err(format!("range of {parameter}: no values (a range has to go up, as in 1:10|3)"));
    }
    Ok(())
}

fn range_text(parameter: &str, values: &Bound<'_, PyAny>) -> PyResult<String> {
    if let Ok(range) = values.extract() {
        return Ok(range);
    }
    let mut texts = Vec::new();
    for value in values.try_iter()? {
        let value = value?;
        if value.is_none() {
            return Err(PyValueError::new_err(format!("range of {parameter}: None is not a value")));
        }
        let text = text_of(parameter, &value)?;
        if text.is_empty() || !text.is_ascii() || text.contains([',', ':', ';', '\\', '\n']) {
            return Err(PyValueError::new_err(format!(
                "range of {parameter}: the value {text:?} is empty, not ASCII, or has one of , : ; \\ or a line break",
            )));
        }
        texts.push(text);
    }
    if texts.is_empty() {
        return Err(PyValueError::new_err(format!("range of {parameter}: no values")));
    }
    Ok(texts.join(","))
}

fn warn(py: Python<'_>, warnings: &[String]) -> PyResult<()> {
    for warning in warnings {
        let message = CString::new(warning.strip_prefix("warning: ").unwrap_or(warning))?;
        PyErr::warn(py, &py.get_type::<PyUserWarning>(), &message, 1)?;
    }
    Ok(())
}

/// As much as the main thread of the commands has. Other threads of Python can have 512 KiB, too
/// little for the nesting that the simulator allows.
const STACK: usize = 8 << 20;

/// Runs `work` without the GIL. Ctrl-C sets the flag that `work` gets. Its exception is returned
/// next to the result.
fn in_thread<T: Send>(
    py: Python<'_>,
    work: impl FnOnce(&AtomicBool) -> T + Send,
) -> PyResult<(T, Option<PyErr>)> {
    let stop = AtomicBool::new(false);
    let mut interrupted = None;
    let result = py.detach(|| {
        thread::scope(|scope| {
            let (running, ended) = mpsc::channel::<()>();
            let stop = &stop;
            let worker = thread::Builder::new().stack_size(STACK).spawn_scoped(scope, move || {
                let _running = running;
                work(stop)
            })?;
            while ended.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
                if interrupted.is_none() {
                    interrupted = Python::attach(|py| py.check_signals()).err();
                    stop.store(interrupted.is_some(), Ordering::Relaxed);
                }
            }
            io::Result::Ok(worker.join().unwrap_or_else(|panic| panic::resume_unwind(panic)))
        })
    })?;
    Ok((result, interrupted))
}

fn with_results(py: Python<'_>, exception: PyErr, results: Results) -> PyErr {
    // a signal handler can raise an exception that takes no attributes
    let _ = exception.value(py).setattr("results", results);
    exception
}

/// Python code can run in a warning, and Ctrl-C can raise its exception there.
fn warn_and_return(py: Python<'_>, warnings: &[String], results: Results) -> PyResult<Results> {
    match warn(py, warnings).and_then(|()| py.check_signals()) {
        Ok(()) => Ok(results),
        Err(exception) => Err(with_results(py, exception, results)),
    }
}

#[doc(hidden)]
pub fn run<C: Components>(
    config: &Bound<'_, PyAny>,
    overrides: Option<&Bound<'_, PyDict>>,
    compat_1_0_5: Option<bool>,
) -> PyResult<Results> {
    let py = config.py();
    let properties = load(config, overrides, compat_1_0_5)?;
    let (mut outcome, interrupted) = in_thread(py, |_| results::run::<C>(properties))?;
    let result = std::mem::replace(&mut outcome.result, Ok(()));
    let warnings = std::mem::take(&mut outcome.warnings);
    let mut collector = Collector::default();
    py.detach(|| collector.add(Vec::new(), outcome));
    let results = collector.finish(py)?;
    // Without this check, Python would raise a Ctrl-C from after the last one in `in_thread` when
    // the call returns, without the results. A later exception replaces an earlier one.
    if let Some(exception) = py.check_signals().err().or(interrupted) {
        return Err(with_results(py, exception, results));
    }
    if let Err(failed) = result {
        return Err(error(py, failed.message(), Some(results)));
    }
    warn_and_return(py, &warnings, results)
}

#[doc(hidden)]
pub fn sweep<C: Components>(
    config: &Bound<'_, PyAny>,
    ranges: Option<&Bound<'_, PyDict>>,
    jobs: Option<NonZero<usize>>,
    overrides: Option<&Bound<'_, PyDict>>,
    compat_1_0_5: Option<bool>,
) -> PyResult<Results> {
    let py = config.py();
    let mut properties = load(config, overrides, compat_1_0_5)?;
    let compat_1_0_5 = properties.compat_1_0_5;
    let mut added = Vec::new();
    for (index, (parameter, values)) in ranges.into_iter().flatten().enumerate() {
        let parameter: String = parameter.extract()?;
        let values = range_text(&parameter, &values)?;
        add_range(&mut properties, index, &parameter, &values);
        added.push((parameter, values));
    }
    let jobs = jobs.or(available_parallelism().ok()).map_or(1, NonZero::get);

    let mut collector = Collector::default();
    let mut runs = 0;
    let mut failed = 0;
    let mut first_failed = None;
    let mut unread: Option<Vec<String>> = None;
    let (result, interrupted) = in_thread(py, |stop| -> Result<_, String> {
        for (parameter, values) in &added {
            check_range(parameter, values, compat_1_0_5)?;
        }
        Ok(sweep::points::<C>(properties, jobs, |mut point| {
            runs += 1;
            if let Err(error) = std::mem::replace(&mut point.outcome.result, Ok(())) {
                failed += 1;
                first_failed.get_or_insert_with(|| describe(runs, &point.params, &error));
            }
            let warnings = std::mem::take(&mut point.outcome.warnings);
            match &mut unread {
                Some(unread) => unread.retain(|warning| warnings.contains(warning)),
                None => unread = Some(warnings),
            }
            collector.add(point.params, point.outcome);
            if stop.load(Ordering::Relaxed) {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        }))
    })?;
    let results = collector.finish(py)?;
    if let Some(exception) = py.check_signals().err().or(interrupted) {
        return Err(with_results(py, exception, results));
    }
    result
        .map_err(PyValueError::new_err)?
        .map_err(|failed| error(py, failed.message(), None))?;
    if let Some(first) = first_failed {
        let message = format!("{failed} of {runs} runs failed, the first was {first}");
        return Err(error(py, message, Some(results)));
    }
    warn_and_return(py, &unread.unwrap_or_default(), results)
}

fn describe(run: usize, params: &[(String, Value)], error: &SimError) -> String {
    let params: Vec<_> = params.iter().map(|(name, value)| format!("{name}={value}")).collect();
    format!("run {run} ({}): {}", params.join(", "), error.message())
}
