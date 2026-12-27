//! The log that the simulator writes to stderr, which a program can collect instead.

use std::cell::{Cell, RefCell};
use std::fmt;

thread_local! {
    static CAPTURED: RefCell<Option<String>> = const { RefCell::new(None) };
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Collects the log lines of its thread while it exists.
pub struct Capture(Option<String>);

impl Capture {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Capture(CAPTURED.replace(Some(String::new())))
    }

    /// The lines since the last call.
    pub fn take(&self) -> String {
        CAPTURED.with_borrow_mut(|log| log.replace(String::new())).unwrap_or_default()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        CAPTURED.set(self.0.take());
    }
}

/// Keeps the [`progress`] of its thread off stderr while it exists. A [`Capture`] still gets it.
pub struct Quiet(bool);

impl Quiet {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Quiet(QUIET.replace(true))
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        QUIET.set(self.0);
    }
}

/// Adds a line to the [`Capture`] of this thread. Returns whether there is one.
pub fn captured(line: fmt::Arguments) -> bool {
    if CAPTURED.with_borrow(Option::is_none) {
        return false;
    }
    let line = format!("{line}\n");
    CAPTURED.with_borrow_mut(|log| log.as_mut().is_some_and(|log| {
        log.push_str(&line);
        true
    }))
}

/// Writes a line that is a warning or an error, at once. The standard macro writes every part of it on its own, which is slow in
/// short runs.
pub fn line(line: fmt::Arguments) {
    if !captured(line) {
        eprint!("{}", format!("{line}\n"));
    }
}

pub fn is_quiet() -> bool {
    QUIET.get()
}

/// [`line`] for what [`Quiet`] leaves out: lines that only tell how far the simulator is.
pub fn progress(message: fmt::Arguments) {
    if !captured(message) && !is_quiet() {
        line(message);
    }
}
