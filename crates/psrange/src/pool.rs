//! Runs the points of a sweep on several worker processes and prints what they print in the
//! order of the points.
//!
//! A worker is the calling program, started again with the arguments of its first point. It
//! reads those of further points from the pipe it got as stdin and marks in its output where a point ends. Stdout
//! and stderr are one pipe, so the order of their lines is kept.
//!
//! Workers are processes and not threads because a point can end its whole process: when an
//! allocation fails, when the system runs out of memory and when a component calls `exit`.
//! That has to remain the failure of one point.

use crate::restart;
use pscore::cli::{self, Components, UNREAD_WARNING};
use std::cell::OnceCell;
use std::collections::{HashSet, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, PipeReader, Read, Write};
use std::process::{exit, Child, ChildStdin, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Condvar, Mutex};
use std::thread;

/// The environment variable with the text that sets a worker's markers apart from its output.
const TOKEN: &str = "PEERSIM_WORKER_TOKEN";

/// The lines a worker adds to the output of its points.
struct Markers {
    passed: String,
    failed: String,
    /// Asks for an empty message once all earlier points have ended.
    turn: String,
}

impl Markers {
    fn new(token: &str) -> Self {
        let marker = |name| format!("\0{token} {name}\n");
        Self { passed: marker("passed"), failed: marker("failed"), turn: marker("turn") }
    }
}

/// How much output of later points is kept before they have to wait for the earlier ones.
const MAX_BUFFERED: usize = 64 << 20;
const MAX_UNPUBLISHED: usize = 1 << 16;

pub struct Point {
    /// The line that announces the point.
    pub header: String,
    /// The arguments to add to those of the sweep.
    pub args: Vec<String>,
}

#[derive(Default)]
pub struct Summary {
    pub failed: usize,
    pub first_failed: Option<usize>,
    /// The warnings about unread properties that every successful point gave.
    pub unread: Option<HashSet<String>>,
}

impl Summary {
    /// `warnings` is `None` if the point failed.
    fn add(&mut self, index: usize, warnings: Option<HashSet<String>>) {
        match (warnings, &mut self.unread) {
            (Some(warnings), Some(unread)) => unread.retain(|warning| warnings.contains(warning)),
            (Some(warnings), None) => self.unread = Some(warnings),
            (None, _) => {
                self.failed += 1;
                self.first_failed = Some(self.first_failed.map_or(index, |i| i.min(index)));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stream {
    Out,
    Err,
}

#[derive(Default)]
struct Output {
    parts: Vec<(Stream, Vec<u8>)>,
    size: usize,
    ended: bool,
}

impl Output {
    fn line(&mut self, stream: Stream, text: &[u8]) {
        if self.parts.last().is_none_or(|(last, _)| *last != stream) {
            self.parts.push((stream, Vec::new()));
        }
        let (_, part) = self.parts.last_mut().unwrap();
        part.extend_from_slice(text);
        part.push(b'\n');
        self.size += text.len() + 1;
    }
}

struct State<F> {
    next_point: F,
    started: usize,
    /// The point whose output is printed as it comes. All earlier ones have ended.
    printing: usize,
    /// The unprinted output of `printing` and the points started after it.
    outputs: VecDeque<Output>,
    buffered: usize,
    summary: Summary,
    error: Option<io::Error>,
}

struct Pool<'a, F> {
    args: &'a [String],
    runs: usize,
    compat_1_0_5: bool,
    token: String,
    markers: Markers,
    state: Mutex<State<F>>,
    /// Signals new output of the point that is printed.
    printable: Condvar,
    /// Signals that output was printed.
    printed: Condvar,
    /// The stdin of each worker. A worker ends itself when its stdin is closed.
    stdins: Vec<Mutex<Option<ChildStdin>>>,
    /// Held while a worker starts. Without it another worker started at the same time could
    /// inherit its pipes on systems that cannot create them closed on `exec`.
    starting: Mutex<()>,
}

struct Worker {
    process: Child,
    output: BufReader<PipeReader>,
}

impl<F: FnMut(usize) -> Point + Send> Pool<'_, F> {
    fn send(&self, slot: usize, message: &[u8]) {
        if let Some(stdin) = &mut *self.stdins[slot].lock().unwrap() {
            // fails if the worker has ended, which its output shows
            let _ = stdin.write_all(message);
        }
    }

    fn close(&self, slot: usize) {
        *self.stdins[slot].lock().unwrap() = None;
    }

    fn stop(&self, error: io::Error) {
        self.state.lock().unwrap().error.get_or_insert(error);
        (0..self.stdins.len()).for_each(|slot| self.close(slot));
        self.printable.notify_all();
        self.printed.notify_all();
    }

    /// Prints until all points have ended.
    fn print(&self) -> io::Result<()> {
        loop {
            let mut state = self
                .printable
                .wait_while(self.state.lock().unwrap(), |state| {
                    state.printing < self.runs
                        && state.error.is_none()
                        && state.outputs.front().is_none_or(|o| o.parts.is_empty() && !o.ended)
                })
                .unwrap();
            if state.error.is_some() || state.printing == self.runs {
                return Ok(());
            }
            let mut parts = Vec::new();
            while let Some(output) = state.outputs.front_mut() {
                parts.append(&mut output.parts);
                let size = std::mem::take(&mut output.size);
                let ended = output.ended;
                state.buffered -= size;
                if !ended {
                    break;
                }
                state.outputs.pop_front();
                state.printing += 1;
            }
            drop(state);
            self.printed.notify_all();
            for (stream, text) in parts {
                match stream {
                    Stream::Out => io::stdout().write_all(&text)?,
                    Stream::Err => io::stderr().write_all(&text)?,
                }
            }
        }
    }

    /// Hands over what point `index` printed since the last call.
    fn publish(&self, index: usize, output: &mut Output) -> io::Result<()> {
        let mut state = self
            .printed
            .wait_while(self.state.lock().unwrap(), |state| {
                let size = match index - state.printing {
                    0 => state.outputs[0].size,
                    _ => state.buffered,
                };
                size > MAX_BUFFERED && state.error.is_none()
            })
            .unwrap();
        if state.error.is_some() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        state.buffered += output.size;
        let position = index - state.printing;
        let queued = &mut state.outputs[position];
        queued.parts.append(&mut output.parts);
        queued.size += std::mem::take(&mut output.size);
        queued.ended = output.ended;
        if position == 0 {
            self.printable.notify_one();
        }
        Ok(())
    }

    /// Waits until the earlier points have ended.
    fn await_turn(&self, index: usize) {
        drop(self.printed.wait_while(self.state.lock().unwrap(), |state| {
            state.printing != index && state.error.is_none()
        }));
    }

    fn start_worker(&self, slot: usize, point: &[String]) -> io::Result<Worker> {
        let _starting = self.starting.lock().unwrap();
        let (reader, writer) = io::pipe()?;
        let mut process = restart(self.args)?
            .args(point)
            .env(TOKEN, &self.token)
            .stdin(Stdio::piped())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .spawn()?;
        *self.stdins[slot].lock().unwrap() = process.stdin.take();
        if self.state.lock().unwrap().error.is_some() {
            self.close(slot);
        }
        Ok(Worker { process, output: BufReader::with_capacity(1 << 16, reader) })
    }

    /// Gives an idle worker its next point, or that point to a new worker if it has died.
    fn reuse_worker(&self, mut worker: Worker, slot: usize, point: &[String]) -> io::Result<Worker> {
        self.send(slot, ([self.args, point].concat().join("\0") + "\0\0").as_bytes());
        if worker.output.fill_buf()?.is_empty() {
            worker.process.wait()?;
            return self.start_worker(slot, point);
        }
        Ok(worker)
    }

    /// Passes on what a point prints until it ends, and returns whether the worker lives on.
    fn relay(&self, index: usize, slot: usize, worker: &mut Worker) -> io::Result<bool> {
        let mut output = Output::default();
        let mut warnings = HashSet::new();
        let mut line = Vec::new();
        let status = loop {
            let mut status = None;
            let ended = worker.output.read_until(b'\n', &mut line)? == 0;
            if line.ends_with(self.markers.turn.as_bytes()) {
                line.truncate(line.len() - self.markers.turn.len());
                self.publish(index, &mut output)?;
                self.await_turn(index);
                self.send(slot, b"\0");
                continue;
            }
            for (marker, passed) in [(&self.markers.passed, true), (&self.markers.failed, false)] {
                if line.ends_with(marker.as_bytes()) {
                    line.truncate(line.len() - marker.len());
                    status = Some(passed);
                }
            }
            if !line.is_empty() {
                self.split(&line, &mut output, &mut warnings);
                line.clear();
            }
            if ended || status.is_some() {
                break status;
            }
            if worker.output.buffer().is_empty() || output.size > MAX_UNPUBLISHED {
                self.publish(index, &mut output)?;
            }
        };
        let passed = match status {
            Some(passed) => passed,
            None => {
                let passed = worker.process.wait()?.success();
                self.close(slot);
                passed
            }
        };
        self.state.lock().unwrap().summary.add(index, passed.then_some(warnings));
        output.ended = true;
        self.publish(index, &mut output)?;
        Ok(status.is_some())
    }

    /// Sorts a line into stdout and stderr, or into the warnings about unread properties.
    fn split(&self, line: &[u8], output: &mut Output, warnings: &mut HashSet<String>) {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Some(warning) = line
            .strip_prefix(b"peersim: ")
            .filter(|text| !self.compat_1_0_5 && text.starts_with(UNREAD_WARNING.as_bytes()))
        {
            warnings.insert(String::from_utf8_lossy(warning).into_owned());
            return;
        }
        for text in line.split(|&byte| byte == b'\r') {
            match text.strip_suffix(b"\x01") {
                Some(text) => output.line(Stream::Out, text),
                None if text.is_empty() => output.line(Stream::Out, text),
                None => output.line(Stream::Err, text),
            }
        }
    }

    fn work(&self, slot: usize) -> io::Result<()> {
        let mut idle = None;
        loop {
            let mut header = Output::default();
            let (index, args) = {
                let mut state = self.state.lock().unwrap();
                let index = state.started;
                if index == self.runs || state.error.is_some() {
                    break;
                }
                state.started += 1;
                state.outputs.push_back(Output::default());
                let point = (state.next_point)(index);
                header.line(Stream::Err, point.header.as_bytes());
                (index, point.args)
            };
            self.publish(index, &mut header)?;
            let mut worker = match idle.take() {
                Some(worker) => self.reuse_worker(worker, slot, &args)?,
                None => self.start_worker(slot, &args)?,
            };
            if self.relay(index, slot, &mut worker)? {
                idle = Some(worker);
            }
        }
        if let Some(mut worker) = idle {
            self.close(slot);
            worker.process.wait()?;
        }
        Ok(())
    }
}

/// Runs the points that `next_point` gives for `0..runs`, up to `jobs` at a time.
/// It is called in order.
pub fn run(
    args: &[String],
    jobs: usize,
    runs: usize,
    compat_1_0_5: bool,
    next_point: impl FnMut(usize) -> Point + Send,
) -> io::Result<Summary> {
    let jobs = jobs.min(runs);
    let token = format!("{:016x}", RandomState::new().hash_one(0));
    let pool = Pool {
        markers: Markers::new(&token),
        token,
        args,
        runs,
        compat_1_0_5,
        state: Mutex::new(State {
            next_point,
            started: 0,
            printing: 0,
            outputs: VecDeque::new(),
            buffered: 0,
            summary: Summary::default(),
            error: None,
        }),
        printable: Condvar::new(),
        printed: Condvar::new(),
        stdins: (0..jobs).map(|_| Mutex::new(None)).collect(),
        starting: Mutex::new(()),
    };
    thread::scope(|scope| {
        for slot in 0..jobs {
            let pool = &pool;
            scope.spawn(move || {
                if let Err(error) = pool.work(slot) {
                    pool.stop(error);
                }
            });
        }
        if let Err(error) = pool.print() {
            pool.stop(error);
        }
    });
    let state = pool.state.into_inner().unwrap();
    state.error.map_or(Ok(state.summary), Err)
}

/// A message is a list of NUL-terminated strings that ends with an empty one.
fn receive(input: &mut impl BufRead) -> io::Result<Vec<String>> {
    let mut message = Vec::new();
    loop {
        let mut text = Vec::new();
        input.read_until(0, &mut text)?;
        if text.pop() != Some(0) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if text.is_empty() {
            return Ok(message);
        }
        message.push(String::from_utf8(text).map_err(io::Error::other)?);
    }
}

/// Moves the pipe with the work to another descriptor, so that components find stdin empty.
#[cfg(unix)]
fn take_stdin() -> io::Result<impl Read> {
    use std::fs::File;
    use std::os::fd::{AsFd, AsRawFd};

    let work = io::stdin().as_fd().try_clone_to_owned()?;
    let empty = File::open("/dev/null")?;
    // SAFETY: `empty` is open, and no object owns the descriptor of stdin.
    if unsafe { libc::dup2(empty.as_raw_fd(), libc::STDIN_FILENO) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(File::from(work))
}

#[cfg(not(unix))]
fn take_stdin() -> io::Result<impl Read> {
    Ok(io::stdin())
}

/// The worker's side: runs the point in `args`, then those it receives if its process may be
/// used again, and returns the exit status.
pub fn work<C: Components>(mut args: Vec<String>) -> i32 {
    let markers = Markers::new(&std::env::var(TOKEN).unwrap_or_default());
    std::env::remove_var(TOKEN);
    let mut input = match take_stdin() {
        Ok(input) => BufReader::new(input),
        Err(error) => {
            eprintln!("rangesim: {error}");
            return 1;
        }
    };
    let (sender, messages) = mpsc::channel();
    // reads during a run too, so that the worker ends as soon as the sweep does
    thread::spawn(move || {
        while let Ok(message) = receive(&mut input) {
            let _ = sender.send(message);
        }
        exit(1);
    });
    let messages = Rc::new(messages);
    let registry = OnceCell::new();
    loop {
        let turn = Rc::clone(&messages);
        let marker = markers.turn.clone();
        let before_files = Box::new(move || {
            print!("{marker}");
            let _ = turn.recv();
        });
        let code = cli::run_point::<C>(args, Some(before_files), &registry);
        if !C::REUSE_PROCESS {
            return code;
        }
        print!("{}", if code == 0 { &markers.passed } else { &markers.failed });
        match messages.recv() {
            Ok(message) => args = message,
            Err(_) => return 1,
        }
    }
}
