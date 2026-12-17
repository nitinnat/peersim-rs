use sha2::{Digest, Sha256};
use std::io::{self, Write};

pub const HEADER: &[u8] = b"H peersim-trace 1\n";
pub const DIGEST_HEADER: &[u8] = b"H peersim-digest 1\n";

const BUF: usize = 1 << 16;
const HEX: &[u8; 16] = b"0123456789abcdef";
/// "00", "01", ... "99".
const PAIRS: [u8; 200] = {
    let mut pairs = [0; 200];
    let mut i = 0;
    while i < 100 {
        pairs[2 * i] = b'0' + (i / 10) as u8;
        pairs[2 * i + 1] = b'0' + (i % 10) as u8;
        i += 1;
    }
    pairs
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    Digest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailState {
    Ok = 0,
    Dead = 1,
    Down = 2,
}

/// One method per record kind. Simulator code should be generic over `T: Tracer` so that
/// `NullTracer` calls vanish; the trait is also usable as `dyn Tracer`.
pub trait Tracer {
    /// False for `NullTracer`. Lets callers skip work whose only purpose is tracing.
    fn enabled(&self) -> bool;
    fn seed(&mut self, seed: i64);
    fn draw(&mut self, bits: u32, value: i32);
    fn event_added(&mut self, time: i64, node: Option<i64>, pid: i32, class: &str);
    fn event_removed(&mut self, time: i64, node: Option<i64>, pid: i32, class: &str);
    fn queue_empty(&mut self);
    /// `text` is one stdout line without its terminator.
    fn stdout_line(&mut self, text: &[u8]);
    /// Starts a state dump. `seq` is assigned by the tracer, counting from 0.
    fn checkpoint_start(&mut self, time: i64, size: usize);
    fn node(&mut self, index: usize, id: i64, failstate: FailState);
    /// `links` is the `L[...]` part (`None` entries print as `null`), `value` the `V` part.
    fn protocol(
        &mut self,
        pid: i32,
        links: Option<&mut dyn Iterator<Item = Option<i64>>>,
        value: Option<f64>,
    );
    /// Must follow the last `node`/`protocol` call of a dump; digest mode emits its `D` line here.
    fn checkpoint_end(&mut self);
    /// Writes `Z` and flushes. Returns the first I/O error hit at any point of the run.
    fn close(&mut self) -> io::Result<()>;
}

pub struct NullTracer;

impl Tracer for NullTracer {
    #[inline(always)]
    fn enabled(&self) -> bool {
        false
    }
    #[inline(always)]
    fn seed(&mut self, _: i64) {}
    #[inline(always)]
    fn draw(&mut self, _: u32, _: i32) {}
    #[inline(always)]
    fn event_added(&mut self, _: i64, _: Option<i64>, _: i32, _: &str) {}
    #[inline(always)]
    fn event_removed(&mut self, _: i64, _: Option<i64>, _: i32, _: &str) {}
    #[inline(always)]
    fn queue_empty(&mut self) {}
    #[inline(always)]
    fn stdout_line(&mut self, _: &[u8]) {}
    #[inline(always)]
    fn checkpoint_start(&mut self, _: i64, _: usize) {}
    #[inline(always)]
    fn node(&mut self, _: usize, _: i64, _: FailState) {}
    #[inline(always)]
    fn protocol(
        &mut self,
        _: i32,
        _: Option<&mut dyn Iterator<Item = Option<i64>>>,
        _: Option<f64>,
    ) {
    }
    #[inline(always)]
    fn checkpoint_end(&mut self) {}
    #[inline(always)]
    fn close(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Records are formatted into a fixed buffer that is hashed (and, in full mode, written) in
/// 64 KiB batches, so no record allocates and the hasher never sees a per-record call.
pub struct TraceWriter<W: Write> {
    out: W,
    mode: Mode,
    buf: Box<[u8]>,
    len: usize,
    hasher: Sha256,
    records: u64,
    next_seq: u64,
    open_checkpoint: Option<(u64, i64)>,
    digest_lines: Vec<u8>,
    error: Option<io::Error>,
    closed: bool,
}

impl<W: Write> TraceWriter<W> {
    pub fn new(out: W, mode: Mode) -> Self {
        let mut writer = TraceWriter {
            out,
            mode,
            buf: vec![0; BUF].into_boxed_slice(),
            len: 0,
            hasher: Sha256::new(),
            records: 0,
            next_seq: 0,
            open_checkpoint: None,
            digest_lines: Vec::new(),
            error: None,
            closed: false,
        };
        writer.bytes(HEADER);
        writer.records = 1;
        if mode == Mode::Digest {
            writer.digest_lines.extend_from_slice(DIGEST_HEADER);
        }
        writer
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Lines emitted so far in the (possibly virtual) full trace, header included.
    pub fn records(&self) -> u64 {
        self.records
    }

    pub fn into_inner(self) -> W {
        self.out
    }

    fn write_out(out: &mut W, error: &mut Option<io::Error>, bytes: &[u8]) {
        if error.is_none() {
            *error = out.write_all(bytes).err();
        }
    }

    #[cold]
    #[inline(never)]
    fn flush(&mut self) {
        let chunk = &self.buf[..self.len];
        self.hasher.update(chunk);
        if self.mode == Mode::Full {
            Self::write_out(&mut self.out, &mut self.error, chunk);
        }
        self.len = 0;
    }

    #[inline(always)]
    fn reserve(&mut self, n: usize) {
        if self.len + n > BUF {
            self.flush();
        }
    }

    /// Needs 1 byte reserved.
    #[inline(always)]
    fn byte(&mut self, b: u8) {
        self.buf[self.len] = b;
        self.len += 1;
    }

    /// Needs `s.len()` bytes reserved.
    #[inline(always)]
    fn small(&mut self, s: &[u8]) {
        self.buf[self.len..self.len + s.len()].copy_from_slice(s);
        self.len += s.len();
    }

    /// Any length; reserves for itself.
    fn bytes(&mut self, s: &[u8]) {
        if s.len() > BUF - self.len {
            self.flush();
            if s.len() > BUF {
                self.hasher.update(s);
                if self.mode == Mode::Full {
                    Self::write_out(&mut self.out, &mut self.error, s);
                }
                return;
            }
        }
        self.small(s);
    }

    /// Needs 20 bytes reserved.
    #[inline(always)]
    fn uint(&mut self, mut v: u64) {
        let mut tmp = [0u8; 20];
        let mut i = tmp.len();
        while v >= 100 {
            let pair = (v % 100) as usize * 2;
            v /= 100;
            i -= 2;
            tmp[i..i + 2].copy_from_slice(&PAIRS[pair..pair + 2]);
        }
        if v >= 10 {
            i -= 2;
            tmp[i..i + 2].copy_from_slice(&PAIRS[v as usize * 2..v as usize * 2 + 2]);
        } else {
            i -= 1;
            tmp[i] = b'0' + v as u8;
        }
        self.small(&tmp[i..]);
    }

    /// Needs 20 bytes reserved.
    #[inline(always)]
    fn int(&mut self, v: i64) {
        if v < 0 {
            self.byte(b'-');
        }
        self.uint(v.unsigned_abs());
    }

    #[inline(always)]
    fn end_line(&mut self) {
        self.reserve(1);
        self.byte(b'\n');
        self.records += 1;
    }

    fn event(&mut self, kind: u8, time: i64, node: Option<i64>, pid: i32, class: &str) {
        self.reserve(64);
        self.byte(kind);
        self.byte(b' ');
        self.int(time);
        self.byte(b' ');
        match node {
            Some(id) => self.int(id),
            None => self.byte(b'-'),
        }
        self.byte(b' ');
        self.int(pid.into());
        self.byte(b' ');
        self.bytes(class.as_bytes());
        self.end_line();
    }
}

fn hex(bytes: &[u8], out: &mut Vec<u8>) {
    for b in bytes {
        out.push(HEX[usize::from(b >> 4)]);
        out.push(HEX[usize::from(b & 15)]);
    }
}

impl<W: Write> Tracer for TraceWriter<W> {
    #[inline(always)]
    fn enabled(&self) -> bool {
        true
    }

    fn seed(&mut self, seed: i64) {
        self.reserve(32);
        self.small(b"S ");
        self.int(seed);
        self.end_line();
    }

    #[inline]
    fn draw(&mut self, bits: u32, value: i32) {
        self.reserve(32);
        self.small(b"R ");
        self.uint(bits.into());
        self.byte(b' ');
        self.int(value.into());
        self.byte(b'\n');
        self.records += 1;
    }

    fn event_added(&mut self, time: i64, node: Option<i64>, pid: i32, class: &str) {
        self.event(b'A', time, node, pid, class);
    }

    fn event_removed(&mut self, time: i64, node: Option<i64>, pid: i32, class: &str) {
        self.event(b'E', time, node, pid, class);
    }

    fn queue_empty(&mut self) {
        self.reserve(2);
        self.small(b"Q\n");
        self.records += 1;
    }

    fn stdout_line(&mut self, text: &[u8]) {
        self.reserve(2);
        self.small(b"O ");
        self.bytes(text);
        self.end_line();
    }

    fn checkpoint_start(&mut self, time: i64, size: usize) {
        debug_assert!(
            self.open_checkpoint.is_none(),
            "previous checkpoint not ended"
        );
        self.open_checkpoint = Some((self.next_seq, time));
        self.reserve(72);
        self.small(b"C ");
        self.uint(self.next_seq);
        self.byte(b' ');
        self.int(time);
        self.byte(b' ');
        self.uint(size as u64);
        self.end_line();
        self.next_seq += 1;
    }

    fn node(&mut self, index: usize, id: i64, failstate: FailState) {
        self.reserve(72);
        self.small(b"N ");
        self.uint(index as u64);
        self.byte(b' ');
        self.int(id);
        self.byte(b' ');
        self.byte(b'0' + failstate as u8);
        self.end_line();
    }

    fn protocol(
        &mut self,
        pid: i32,
        links: Option<&mut dyn Iterator<Item = Option<i64>>>,
        value: Option<f64>,
    ) {
        self.reserve(32);
        self.small(b"P ");
        self.int(pid.into());
        self.byte(b' ');
        if links.is_none() && value.is_none() {
            self.byte(b'-');
        }
        if let Some(links) = links {
            self.small(b"L[");
            for (i, link) in links.enumerate() {
                self.reserve(32);
                if i > 0 {
                    self.byte(b',');
                }
                match link {
                    Some(id) => self.int(id),
                    None => self.small(b"null"),
                }
            }
            self.reserve(1);
            self.byte(b']');
        }
        if let Some(value) = value {
            self.reserve(17);
            self.byte(b'V');
            let bits = value.to_bits();
            for shift in (0..16).rev() {
                self.byte(HEX[(bits >> (shift * 4)) as usize & 15]);
            }
        }
        self.end_line();
    }

    fn checkpoint_end(&mut self) {
        let Some((seq, time)) = self.open_checkpoint.take() else {
            debug_assert!(false, "checkpoint_end without checkpoint_start");
            return;
        };
        if self.mode == Mode::Full {
            return;
        }
        self.flush();
        let hash = self.hasher.clone().finalize();
        let _ = write!(self.digest_lines, "D {seq} {time} {} ", self.records);
        hex(&hash, &mut self.digest_lines);
        self.digest_lines.push(b'\n');
        if self.digest_lines.len() >= BUF {
            Self::write_out(&mut self.out, &mut self.error, &self.digest_lines);
            self.digest_lines.clear();
        }
    }

    fn close(&mut self) -> io::Result<()> {
        if !self.closed {
            debug_assert!(self.open_checkpoint.is_none(), "closed inside a checkpoint");
            self.closed = true;
            self.flush();
            let hash = self.hasher.clone().finalize();
            let _ = write!(self.digest_lines, "Z {} ", self.records);
            hex(&hash, &mut self.digest_lines);
            self.digest_lines.push(b'\n');
            Self::write_out(&mut self.out, &mut self.error, &self.digest_lines);
            if self.error.is_none() {
                self.error = self.out.flush().err();
            }
        }
        match self.error.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Turns a stream of stdout bytes into `O` records, one per `\n`-terminated line.
#[derive(Default)]
pub struct StdoutLines {
    partial: Vec<u8>,
}

impl StdoutLines {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed<T: Tracer + ?Sized>(&mut self, tracer: &mut T, mut bytes: &[u8]) {
        if !tracer.enabled() {
            return;
        }
        while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            if self.partial.is_empty() {
                tracer.stdout_line(&bytes[..end]);
            } else {
                self.partial.extend_from_slice(&bytes[..end]);
                tracer.stdout_line(&self.partial);
                self.partial.clear();
            }
            bytes = &bytes[end + 1..];
        }
        self.partial.extend_from_slice(bytes);
    }

    /// Emits the partial last line, if any. Call once stdout is finished, before `close`.
    pub fn finish<T: Tracer + ?Sized>(&mut self, tracer: &mut T) {
        if !self.partial.is_empty() {
            tracer.stdout_line(&self.partial);
            self.partial.clear();
        }
    }
}
