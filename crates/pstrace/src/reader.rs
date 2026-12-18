use crate::writer::{FailState, DIGEST_HEADER, HEADER};
use flate2::bufread::MultiGzDecoder;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::str::FromStr;

pub type Sha256Hash = [u8; 32];

#[derive(Debug)]
pub enum TraceError {
    Io(io::Error),
    Malformed { line: u64, message: String },
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TraceError::Io(e) => write!(f, "{e}"),
            TraceError::Malformed { line, message } => write!(f, "line {line}: {message}"),
        }
    }
}

impl std::error::Error for TraceError {}

impl From<io::Error> for TraceError {
    fn from(e: io::Error) -> Self {
        TraceError::Io(e)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceKind {
    Full,
    Digest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub time: i64,
    pub node: Option<i64>,
    pub pid: i32,
    pub class: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolState {
    pub links: Option<Vec<Option<i64>>>,
    /// Raw IEEE-754 bits.
    pub value: Option<u64>,
}

/// A `D` line: the full trace's cumulative record count and hash once a state dump is complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub seq: u64,
    pub time: i64,
    pub records: u64,
    pub sha256: Sha256Hash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Seed(i64),
    Draw {
        bits: u32,
        value: i32,
    },
    Added(Event),
    Removed(Event),
    QueueEmpty,
    /// Raw stdout bytes of one line; not necessarily UTF-8.
    Stdout(Vec<u8>),
    CheckpointStart {
        seq: u64,
        time: i64,
        size: i32,
    },
    Node {
        index: u32,
        id: i64,
        failstate: FailState,
    },
    Protocol {
        pid: i32,
        state: ProtocolState,
    },
    Digest(Checkpoint),
    End {
        records: u64,
        sha256: Sha256Hash,
    },
}

fn text(field: &[u8]) -> String {
    String::from_utf8_lossy(field).into_owned()
}

/// Accepts only the canonical decimal form, since traces are compared byte for byte.
fn int<T: FromStr>(field: &[u8], what: &str) -> Result<T, String> {
    let digits = field.strip_prefix(b"-").unwrap_or(field);
    let canonical = !digits.is_empty()
        && digits.iter().all(u8::is_ascii_digit)
        && (digits[0] != b'0' || field == b"0");
    std::str::from_utf8(field)
        .ok()
        .filter(|_| canonical)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("bad {what} '{}'", text(field)))
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn hex<const N: usize>(field: &[u8], what: &str) -> Result<[u8; N], String> {
    let mut out = [0u8; N];
    let ok = field.len() == 2 * N
        && field.chunks(2).zip(&mut out).all(|(pair, byte)| {
            match (hex_digit(pair[0]), hex_digit(pair[1])) {
                (Some(hi), Some(lo)) => {
                    *byte = hi << 4 | lo;
                    true
                }
                _ => false,
            }
        });
    if ok {
        Ok(out)
    } else {
        Err(format!(
            "bad {what} '{}': want {} lowercase hex digits",
            text(field),
            2 * N
        ))
    }
}

fn fields<const N: usize>(rest: &[u8]) -> Result<[&[u8]; N], String> {
    let mut out = [&rest[..0]; N];
    let mut parts = rest.split(|&b| b == b' ');
    for slot in &mut out {
        *slot = parts.next().ok_or_else(|| format!("want {N} fields"))?;
    }
    match parts.next() {
        None => Ok(out),
        Some(_) => Err(format!("want {N} fields")),
    }
}

fn event(rest: &[u8]) -> Result<Event, String> {
    let [time, node, pid, class] = fields(rest)?;
    if class.is_empty() {
        return Err("empty event class".into());
    }
    Ok(Event {
        time: int(time, "time")?,
        node: if node == b"-" {
            None
        } else {
            Some(int(node, "node id")?)
        },
        pid: int(pid, "pid")?,
        class: String::from_utf8(class.to_vec()).map_err(|_| "event class is not UTF-8")?,
    })
}

fn protocol_state(field: &[u8]) -> Result<ProtocolState, String> {
    let bad = || format!("bad protocol state '{}'", text(field));
    if field == b"-" {
        return Ok(ProtocolState {
            links: None,
            value: None,
        });
    }
    let mut rest = field;
    let mut state = ProtocolState {
        links: None,
        value: None,
    };
    if let Some(after) = rest.strip_prefix(b"L[") {
        let end = after.iter().position(|&b| b == b']').ok_or_else(bad)?;
        let inner = &after[..end];
        state.links = Some(if inner.is_empty() {
            Vec::new()
        } else {
            inner
                .split(|&b| b == b',')
                .map(|id| {
                    if id == b"null" {
                        Ok(None)
                    } else {
                        int(id, "neighbour id").map(Some)
                    }
                })
                .collect::<Result<_, _>>()?
        });
        rest = &after[end + 1..];
    }
    if let Some(bits) = rest.strip_prefix(b"V") {
        state.value = Some(u64::from_be_bytes(hex(bits, "value bits")?));
        rest = &[];
    }
    if !rest.is_empty() || (state.links.is_none() && state.value.is_none()) {
        return Err(bad());
    }
    Ok(state)
}

impl Record {
    /// The record's first character.
    pub fn kind(&self) -> char {
        match self {
            Record::Seed(_) => 'S',
            Record::Draw { .. } => 'R',
            Record::Added(_) => 'A',
            Record::Removed(_) => 'E',
            Record::QueueEmpty => 'Q',
            Record::Stdout(_) => 'O',
            Record::CheckpointStart { .. } => 'C',
            Record::Node { .. } => 'N',
            Record::Protocol { .. } => 'P',
            Record::Digest(_) => 'D',
            Record::End { .. } => 'Z',
        }
    }

    /// Parses one line (without its `\n`) other than the header.
    pub fn parse(line: &[u8]) -> Result<Record, String> {
        if line == b"Q" {
            return Ok(Record::QueueEmpty);
        }
        let (kind, rest) = match line {
            [kind, b' ', rest @ ..] => (*kind, rest),
            _ => return Err(format!("unparseable record '{}'", text(line))),
        };
        Ok(match kind {
            b'S' => Record::Seed(int(rest, "seed")?),
            b'R' => {
                let [bits, value] = fields(rest)?;
                let bits = int(bits, "bits")?;
                if !(1..=32).contains(&bits) {
                    return Err(format!("bits {bits} out of range 1..=32"));
                }
                Record::Draw {
                    bits,
                    value: int(value, "value")?,
                }
            }
            b'A' => Record::Added(event(rest)?),
            b'E' => Record::Removed(event(rest)?),
            b'O' => Record::Stdout(rest.to_vec()),
            b'C' => {
                let [seq, time, size] = fields(rest)?;
                Record::CheckpointStart {
                    seq: int(seq, "seq")?,
                    time: int(time, "time")?,
                    size: int(size, "size")?,
                }
            }
            b'N' => {
                let [index, id, failstate] = fields(rest)?;
                Record::Node {
                    index: int(index, "index")?,
                    id: int(id, "node id")?,
                    failstate: match failstate {
                        b"0" => FailState::Ok,
                        b"1" => FailState::Dead,
                        b"2" => FailState::Down,
                        _ => return Err(format!("bad failstate '{}'", text(failstate))),
                    },
                }
            }
            b'P' => {
                let [pid, state] = fields(rest)?;
                Record::Protocol {
                    pid: int(pid, "pid")?,
                    state: protocol_state(state)?,
                }
            }
            b'D' => {
                let [seq, time, records, sha256] = fields(rest)?;
                Record::Digest(Checkpoint {
                    seq: int(seq, "seq")?,
                    time: int(time, "time")?,
                    records: int(records, "record count")?,
                    sha256: hex(sha256, "sha256")?,
                })
            }
            b'Z' => {
                let [records, sha256] = fields(rest)?;
                Record::End {
                    records: int(records, "record count")?,
                    sha256: hex(sha256, "sha256")?,
                }
            }
            b'Q' => return Err("Q record takes no fields".into()),
            b'H' => return Err("header after line 1".into()),
            _ => return Err(format!("unknown record kind '{}'", text(&[kind]))),
        })
    }
}

struct Dump {
    seq: u64,
    time: i64,
    size: u32,
    nodes: u32,
    last_pid: Option<i32>,
}

/// Streaming, validating reader for full and digest traces. Holds two lines at a time.
///
/// Full traces: structure of state dumps, `Z` count and hash. Digest traces: `D` sequence and
/// consistency with `Z`. Every line must end in `\n` and nothing may follow `Z`.
pub struct TraceReader<R> {
    input: R,
    cur: Vec<u8>,
    next: Vec<u8>,
    line_no: u64,
    kind: TraceKind,
    hasher: Sha256,
    ended: bool,
    next_seq: u64,
    last_checkpoint: Option<(u64, i64)>,
    dump: Option<Dump>,
    completed: Option<Checkpoint>,
    last_digest: Option<Checkpoint>,
}

impl<R: BufRead> TraceReader<R> {
    /// Consumes and checks the header line.
    pub fn new(input: R) -> Result<Self, TraceError> {
        let mut reader = TraceReader {
            input,
            cur: Vec::new(),
            next: Vec::new(),
            line_no: 0,
            kind: TraceKind::Full,
            hasher: Sha256::new(),
            ended: false,
            next_seq: 0,
            last_checkpoint: None,
            dump: None,
            completed: None,
            last_digest: None,
        };
        reader.fill_next()?;
        if reader.next == DIGEST_HEADER {
            reader.kind = TraceKind::Digest;
        } else if reader.next != HEADER {
            return Err(reader.malformed(
                1,
                "missing header 'H peersim-trace 1' or 'H peersim-digest 1'",
            ));
        }
        reader.hasher.update(HEADER);
        reader.line_no = 1;
        reader.fill_next()?;
        Ok(reader)
    }

    /// Decided by the header line.
    pub fn kind(&self) -> TraceKind {
        self.kind
    }

    /// Line number of the record last returned (the header is line 1).
    pub fn line_number(&self) -> u64 {
        self.line_no
    }

    /// Raw bytes of the record last returned, without the `\n`.
    pub fn line(&self) -> &[u8] {
        &self.cur[..self.cur.len().saturating_sub(1)]
    }

    /// `(seq, time)` of the last `C` record read so far.
    pub fn last_checkpoint(&self) -> Option<(u64, i64)> {
        self.last_checkpoint
    }

    /// In a full trace, set when the record last returned was the final line of a state dump:
    /// the `D` line a digest trace would carry for it.
    pub fn completed_checkpoint(&self) -> Option<Checkpoint> {
        self.completed
    }

    fn malformed(&self, line: u64, message: impl Into<String>) -> TraceError {
        TraceError::Malformed {
            line,
            message: message.into(),
        }
    }

    fn fill_next(&mut self) -> Result<(), TraceError> {
        self.next.clear();
        self.input.read_until(b'\n', &mut self.next)?;
        if self.next.last().is_some_and(|&b| b != b'\n') {
            return Err(self.malformed(
                self.line_no + 1,
                "line does not end in a newline (truncated?)",
            ));
        }
        Ok(())
    }

    /// `Ok(None)` once `Z` has been returned.
    pub fn next_record(&mut self) -> Result<Option<Record>, TraceError> {
        self.completed = None;
        if self.ended {
            return Ok(None);
        }
        if self.next.is_empty() {
            return Err(self.malformed(self.line_no + 1, "trace ends without a Z record"));
        }
        std::mem::swap(&mut self.cur, &mut self.next);
        self.line_no += 1;
        self.fill_next()?;
        let record =
            Record::parse(self.line()).map_err(|message| self.malformed(self.line_no, message))?;
        let checked = match self.kind {
            TraceKind::Full => self.check_full(&record),
            TraceKind::Digest => self.check_digest(&record),
        };
        checked.map_err(|message| self.malformed(self.line_no, message))?;
        if matches!(record, Record::End { .. }) {
            if !self.next.is_empty() {
                return Err(self.malformed(self.line_no + 1, "data after the Z record"));
            }
            self.ended = true;
        }
        Ok(Some(record))
    }

    fn check_full(&mut self, record: &Record) -> Result<(), String> {
        match *record {
            Record::Digest(_) => return Err("D record in a full trace".into()),
            Record::End { records, sha256 } => {
                if records != self.line_no - 1 {
                    return Err(format!(
                        "Z says {records} records, counted {}",
                        self.line_no - 1
                    ));
                }
                if sha256 != Sha256Hash::from(self.hasher.clone().finalize()) {
                    return Err("Z sha256 does not match the preceding bytes".into());
                }
                return Ok(());
            }
            Record::CheckpointStart { seq, time, size } => {
                if seq != self.next_seq {
                    return Err(format!("checkpoint seq {seq}, expected {}", self.next_seq));
                }
                self.next_seq += 1;
                self.last_checkpoint = Some((seq, time));
                self.dump = Some(Dump {
                    seq,
                    time,
                    size: size.max(0) as u32,
                    nodes: 0,
                    last_pid: None,
                });
            }
            Record::Node { index, .. } => {
                let dump = self.dump.as_mut().ok_or("N record outside a state dump")?;
                if index != dump.nodes || index >= dump.size {
                    return Err(format!(
                        "node index {index}, expected {} of {}",
                        dump.nodes, dump.size
                    ));
                }
                dump.nodes += 1;
                dump.last_pid = None;
            }
            Record::Protocol { pid, .. } => {
                let dump = self.dump.as_mut().filter(|d| d.nodes > 0);
                let dump = dump.ok_or("P record without a preceding N record")?;
                if dump.last_pid.is_some_and(|last| pid <= last) {
                    return Err(format!("pid {pid} is not in pid order"));
                }
                dump.last_pid = Some(pid);
            }
            _ => {}
        }
        self.hasher.update(&self.cur);
        if let Some(dump) = &self.dump {
            if !matches!(self.next.first(), Some(b'N' | b'P')) {
                if dump.nodes != dump.size {
                    return Err(format!(
                        "state dump of checkpoint {} ends after {} of {} nodes",
                        dump.seq, dump.nodes, dump.size
                    ));
                }
                self.completed = Some(Checkpoint {
                    seq: dump.seq,
                    time: dump.time,
                    records: self.line_no,
                    sha256: self.hasher.clone().finalize().into(),
                });
                self.dump = None;
            }
        }
        Ok(())
    }

    fn check_digest(&mut self, record: &Record) -> Result<(), String> {
        let covered = self.last_digest.map_or(1, |d| d.records);
        match *record {
            Record::Digest(checkpoint) => {
                if checkpoint.seq != self.next_seq {
                    return Err(format!(
                        "checkpoint seq {}, expected {}",
                        checkpoint.seq, self.next_seq
                    ));
                }
                if checkpoint.records <= covered {
                    return Err(format!(
                        "record count {} does not grow past {covered}",
                        checkpoint.records
                    ));
                }
                self.next_seq += 1;
                self.last_checkpoint = Some((checkpoint.seq, checkpoint.time));
                self.last_digest = Some(checkpoint);
                Ok(())
            }
            Record::End { records, sha256 } => {
                if records < covered {
                    return Err(format!("Z says {records} records, last D covers {covered}"));
                }
                if self
                    .last_digest
                    .is_some_and(|d| d.records == records && d.sha256 != sha256)
                {
                    return Err(
                        "Z and the last D cover the same records with different hashes".into(),
                    );
                }
                Ok(())
            }
            _ => Err(format!("{} record in a digest trace", record.kind())),
        }
    }
}

/// A digest trace in memory: read from a digest file, or derived from a full trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestTrace {
    pub checkpoints: Vec<Checkpoint>,
    pub records: u64,
    pub sha256: Sha256Hash,
}

impl DigestTrace {
    /// Reads the rest of `reader`, validating it. Works for both kinds: a full trace is reduced
    /// to its digest form in constant memory per checkpoint.
    pub fn read<R: BufRead>(reader: &mut TraceReader<R>) -> Result<Self, TraceError> {
        let mut checkpoints = Vec::new();
        loop {
            match reader.next_record()? {
                Some(Record::Digest(checkpoint)) => checkpoints.push(checkpoint),
                Some(Record::End { records, sha256 }) => {
                    return Ok(DigestTrace {
                        checkpoints,
                        records,
                        sha256,
                    })
                }
                Some(_) => checkpoints.extend(reader.completed_checkpoint()),
                None => return Err(reader.malformed(reader.line_no, "trace already consumed")),
            }
        }
    }

    pub fn write_to(&self, mut out: impl Write) -> io::Result<()> {
        out.write_all(DIGEST_HEADER)?;
        for c in &self.checkpoints {
            writeln!(
                out,
                "D {} {} {} {}",
                c.seq,
                c.time,
                c.records,
                hex_string(&c.sha256)
            )?;
        }
        writeln!(out, "Z {} {}", self.records, hex_string(&self.sha256))
    }
}

pub(crate) fn hex_string(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A trace file, transparently gunzipped when it starts with the gzip magic bytes.
pub enum Input {
    Plain(BufReader<File>),
    Gzip(Box<BufReader<MultiGzDecoder<BufReader<File>>>>),
}

pub fn open(path: impl AsRef<Path>) -> io::Result<Input> {
    let mut file = BufReader::with_capacity(1 << 16, File::open(path)?);
    Ok(if file.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        Input::Gzip(Box::new(BufReader::with_capacity(
            1 << 16,
            MultiGzDecoder::new(file),
        )))
    } else {
        Input::Plain(file)
    })
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Input::Plain(r) => r.read(buf),
            Input::Gzip(r) => r.read(buf),
        }
    }
}

impl BufRead for Input {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        match self {
            Input::Plain(r) => r.fill_buf(),
            Input::Gzip(r) => r.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Input::Plain(r) => r.consume(amount),
            Input::Gzip(r) => r.consume(amount),
        }
    }
}
