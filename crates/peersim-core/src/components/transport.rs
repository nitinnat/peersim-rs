//! `peersim.transport`.

use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{CdProtocol, Control, Delivery, Event, Pid, Protocol, Transport};
use crate::reflect::{JavaType, Method};
use crate::sim::{Sim, SimRng};
use std::borrow::Cow;
use std::fs;

/// Reliable delivery after a uniform random delay.
pub struct UniformRandomTransport {
    min: i64,
    range: i64,
}

impl UniformRandomTransport {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let min = sim.config.get_long(&format!("{prefix}.mindelay"))?;
        let maxdelay = format!("{prefix}.maxdelay");
        let max = sim.config.get_long_or(&maxdelay, min)?;
        if max < min {
            return Err(SimError::illegal_parameter(
                maxdelay,
                "The maximum latency cannot be smaller than the minimum latency",
            ));
        }
        Ok(UniformRandomTransport {
            min,
            range: max.wrapping_sub(min).wrapping_add(1),
        })
    }

    fn delay<R: SimRng>(&self, sim: &mut Sim<R>) -> i64 {
        if self.range == 1 {
            self.min
        } else {
            self.min + sim.rng.next_long_bound(self.range)
        }
    }
}

impl<R: SimRng> Protocol<R> for UniformRandomTransport {
    fn java_class(&self) -> &'static str {
        "peersim.transport.UniformRandomTransport"
    }

    fn clone_node(&mut self, _from: NodeId) {}

    fn clone_into(&mut self, _from: NodeId, _to: NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        Some(self)
    }

    fn delivery(&self) -> Option<Delivery> {
        Some(Delivery::Uniform {
            min: self.min,
            max: self.min.wrapping_add(self.range).wrapping_sub(1),
        })
    }
}

impl<R: SimRng> Transport<R> for UniformRandomTransport {
    fn send(
        &mut self,
        _src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        let delay = self.delay(sim);
        sim.add_event(delay, msg, dest, pid)
    }

    fn latency(&mut self, _src: NodeId, _dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        Ok(self.delay(sim))
    }
}

/// Drops messages with a fixed probability and hands the rest to another transport.
#[derive(Clone, Copy)]
pub struct UnreliableTransport {
    pid: Pid,
    transport: Pid,
    loss: f32,
}

impl UnreliableTransport {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(UnreliableTransport {
            pid: sim.state.pid,
            transport: sim.config.get_pid(&format!("{prefix}.transport"))? as Pid,
            loss: sim.config.get_double(&format!("{prefix}.drop"))? as f32,
        })
    }
}

impl<R: SimRng> Protocol<R> for UnreliableTransport {
    fn java_class(&self) -> &'static str {
        "peersim.transport.UnreliableTransport"
    }

    fn clone_node(&mut self, _from: NodeId) {}

    fn clone_into(&mut self, _from: NodeId, _to: NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        Some(self)
    }

    fn detached_transport(&self) -> Option<Box<dyn Transport<R>>> {
        Some(Box::new(*self))
    }

    fn delivery(&self) -> Option<Delivery> {
        Some(Delivery::Lossy {
            loss: self.loss,
            over: self.transport,
        })
    }

    fn counts_traffic(&self) -> bool {
        true
    }
}

impl<R: SimRng> Transport<R> for UnreliableTransport {
    fn send(
        &mut self,
        src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        sim.count_sent(self.pid, msg.as_ref());
        if sim.rng.next_float() >= self.loss {
            sim.send(self.transport, src, dest, msg, pid)
                .map_err(|e| match e {
                    SimError::Java {
                        class: "java.lang.ClassCastException",
                        ..
                    } => SimError::illegal_argument(format!(
                        "Protocol {} does not implement Transport",
                        sim.config
                            .lookup_pid_name(self.transport as i32)
                            .unwrap_or_default()
                    )),
                    e => e,
                })?;
        } else {
            sim.count_lost(self.pid, src, dest, msg.as_ref(), pid);
        }
        Ok(())
    }

    fn latency(&mut self, src: NodeId, dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        sim.latency(self.transport, src, dest)
    }
}

/// `E2ENetwork`: the static matrix of latencies between routers.
#[derive(Default)]
pub struct E2ENetwork {
    symm: bool,
    size: i32,
    array: Option<Vec<Vec<i32>>>,
}

impl E2ENetwork {
    /// A symmetric network keeps the lower triangle only.
    pub fn reset(&mut self, size: i32, symm: bool) -> SimResult<()> {
        self.symm = symm;
        self.size = size;
        let rows = usize::try_from(size).map_err(|_| {
            SimError::java("java.lang.NegativeArraySizeException", size.to_string())
        })?;
        self.array = Some(
            (0..rows)
                .map(|i| vec![0; if symm { i } else { rows }])
                .collect(),
        );
        Ok(())
    }

    fn cell(&mut self, mut sender: i32, mut receiver: i32) -> SimResult<&mut i32> {
        if self.symm && sender < receiver {
            std::mem::swap(&mut sender, &mut receiver);
        }
        let array = self.array.as_mut().ok_or(SimError::Java {
            class: "java.lang.NullPointerException",
            message: None,
        })?;
        let rows = array.len();
        let row = usize::try_from(sender)
            .ok()
            .and_then(|i| array.get_mut(i))
            .ok_or_else(|| SimError::index_out_of_bounds(sender.into(), rows))?;
        let columns = row.len();
        usize::try_from(receiver)
            .ok()
            .and_then(|i| row.get_mut(i))
            .ok_or_else(|| SimError::index_out_of_bounds(receiver.into(), columns))
    }

    pub fn latency(&mut self, sender: i32, receiver: i32) -> SimResult<i32> {
        if sender == receiver {
            return Ok(0);
        }
        self.cell(sender, receiver).map(|cell| *cell)
    }

    pub fn set_latency(&mut self, sender: i32, receiver: i32, latency: i32) -> SimResult<()> {
        *self.cell(sender, receiver)? = latency;
        Ok(())
    }

    pub fn size(&self) -> i32 {
        self.size
    }
}

/// The static fields of `E2ETransport`: the last constructed instance sets them for all. A
/// node has one router in the global [`E2ENetwork`], so only `local` counts as a defect.
#[derive(Default)]
struct E2EStatics {
    tid: Pid,
    local: i64,
}

/// Reliable delivery with the latency between the routers of the two nodes, taken from
/// [`E2ENetwork`], plus a fixed delay at both ends. Also the only `RouterInfo`.
pub struct E2ETransport {
    pid: Pid,
    local: i64,
    router: Vec<i32>,
}

impl E2ETransport {
    pub fn new<R: SimRng>(prefix: &str, sim: &mut Sim<R>) -> SimResult<Self> {
        let pid = sim.state.pid;
        sim.statics::<E2EStatics>().tid = pid;
        let local = sim.config.get_long_or(&format!("{prefix}.local"), 0)?;
        sim.statics::<E2EStatics>().local = local;
        Ok(E2ETransport {
            pid,
            local,
            router: vec![-1],
        })
    }

    fn delay<R: SimRng>(&self, src: NodeId, dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        let compat = sim.compat_1_0_5;
        let &mut E2EStatics { tid, local } = sim.statics();
        let local = if compat { local } else { self.local };
        let routers = if tid == self.pid {
            &self.router
        } else {
            &sim.protocols.column::<E2ETransport>(tid)?.router
        };
        let (sender, receiver) = (routers[src.slot()], routers[dest.slot()]);
        let latency = sim.statics::<E2ENetwork>().latency(sender, receiver)?;
        Ok(i64::from(latency).wrapping_add(local.wrapping_mul(2)))
    }
}

impl<R: SimRng> Protocol<R> for E2ETransport {
    fn java_class(&self) -> &'static str {
        "peersim.transport.E2ETransport"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.router.push(self.router[from.slot()]);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.router[to.slot()] = self.router[from.slot()];
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn transport(&mut self) -> Option<&mut dyn Transport<R>> {
        Some(self)
    }

    fn methods(&self) -> Vec<Method<R>> {
        use JavaType::{Int, Long, Object, Void};
        let mut methods = Method::inherited(self);
        methods.extend([
            Method::getter("getRouter", |p: &Self, n| p.router[n.slot()]),
            Method::setter("setRouter", |p: &mut Self, n, v| p.router[n.slot()] = v),
            Method::declared("send", &[Object, Object, Object, Int], Void),
            Method::declared("getLatency", &[Object, Object], Long),
        ]);
        methods
    }
}

impl<R: SimRng> Transport<R> for E2ETransport {
    fn send(
        &mut self,
        src: NodeId,
        dest: NodeId,
        msg: Box<dyn Event>,
        pid: Pid,
        sim: &mut Sim<R>,
    ) -> SimResult<()> {
        let delay = self.delay(src, dest, sim)?;
        sim.add_event(delay, msg, dest, pid)
    }

    fn latency(&mut self, src: NodeId, dest: NodeId, sim: &mut Sim<R>) -> SimResult<i64> {
        self.delay(src, dest, sim)
    }
}

/// Assigns every node a uniformly random router of the [`E2ENetwork`].
pub struct UniformRouterAssignment {
    pid: Pid,
}

impl UniformRouterAssignment {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(UniformRouterAssignment {
            pid: sim.config.get_pid(&format!("{prefix}.protocol"))? as Pid,
        })
    }
}

impl<R: SimRng> Control<R> for UniformRouterAssignment {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        if sim.network.size() == 0 {
            return Ok(false);
        }
        let nrouters = sim.statics::<E2ENetwork>().size();
        let class = sim.protocols.get(self.pid)?.java_class();
        let transport = sim
            .protocols
            .column_mut::<E2ETransport>(self.pid)
            .map_err(|_| SimError::class_cast(class, "peersim.transport.RouterInfo"))?;
        for node in sim.network.nodes() {
            transport.router[node.slot()] = sim.rng.next_int_bound(nrouters);
        }
        Ok(false)
    }
}

/// `BufferedReader.readLine` over the whole text: `\n`, `\r` and `\r\n` all end a line.
fn java_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let line = &rest[..end];
        let terminator = if rest[end..].starts_with("\r\n") { 2 } else { 1 };
        rest = rest.get(end + terminator..).unwrap_or_default();
        Some(line)
    })
}

fn number_format(input: &str) -> SimError {
    SimError::java(
        "java.lang.NumberFormatException",
        format!("For input string: \"{input}\""),
    )
}

fn parse_router(token: &str) -> SimResult<i32> {
    // JDK 21 Integer.parseInt uses Character.digit(char, 10), which accepts only BMP digits.
    const DECIMAL_ZEROES: [u32; 36] = [
        0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66,
        0x0CE6, 0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810,
        0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0,
        0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    ];
    let normalized = if token.is_ascii() {
        Cow::Borrowed(token)
    } else {
        let digits = token
            .chars()
            .map(|c| {
                if c.is_ascii() {
                    return Some(c);
                }
                let code = c as u32;
                let zero = DECIMAL_ZEROES
                    .iter()
                    .find(|&&zero| (zero..zero + 10).contains(&code))?;
                char::from_digit(code - zero, 10)
            })
            .collect::<Option<String>>()
            .ok_or_else(|| number_format(token))?;
        Cow::Owned(digits)
    };
    normalized.parse().map_err(|_| number_format(token))
}

/// Loads the [`E2ENetwork`] from a text file: lines starting with `node`, one per router,
/// then one `a, b, latency` line per pair, with routers counted from 1.
pub struct KingParser {
    prefix: String,
    filename: Option<String>,
    ratio: f64,
}

impl KingParser {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let ratio = sim.config.get_double_or(&format!("{prefix}.ratio"), 1.0)?;
        let file = format!("{prefix}.file");
        Ok(KingParser {
            prefix: prefix.to_string(),
            filename: sim
                .config
                .contains(&file)
                .then(|| sim.config.get_string_or(&file, "")),
            ratio,
        })
    }
}

impl<R: SimRng> Control<R> for KingParser {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        // without a file Java asks the class loader for `t-king.map`, which the distribution
        // does not contain, and fails on the null stream
        let Some(filename) = &self.filename else {
            return Err(SimError::Java {
                class: "java.lang.NullPointerException",
                message: None,
            });
        };
        let bytes = fs::read(filename).map_err(|_| {
            SimError::illegal_parameter(
                format!("{}.file", self.prefix),
                format!("{filename} does not exist"),
            )
        })?;
        let text: Cow<str> = String::from_utf8_lossy(&bytes);
        let exit = |lc: i32, message: &str| SimError::Exit {
            code: 1,
            stderr: format!("KingParser: {filename}, line {lc}:\n{message}"),
        };

        let mut lines = java_lines(&text).peekable();
        let mut lc = 1;
        while lines.next_if(|line| !line.starts_with("node")).is_some() {
            lc += 1;
        }
        let mut size = 0;
        while lines.next_if(|line| line.starts_with("node")).is_some() {
            size += 1;
            lc += 1;
        }
        let network = sim.statics::<E2ENetwork>();
        network.reset(size, true)?;
        if lines.peek().is_none() {
            return Err(exit(lc, "No latency matrix contained in the specified file"));
        }
        progress!("KingParser: read {size} entries");
        for line in lines {
            let tokens: Vec<&str> = line.split([',', ' ']).filter(|t| !t.is_empty()).collect();
            let &[n1, n2, latency] = tokens.as_slice() else {
                return Err(exit(
                    lc,
                    "Specified line does not contain a <node1, node2, latency> triple",
                ));
            };
            let n1 = parse_router(n1)?.wrapping_sub(1);
            let n2 = parse_router(n2)?.wrapping_sub(1);
            let latency = peersim_javafmt::parse_double(latency).map_err(|_| number_format(latency))?;
            network.set_latency(n1, n2, (latency * self.ratio) as i32)?;
            lc += 1;
        }
        Ok(false)
    }
}

/// The primitive data of a Java `ObjectOutputStream`: a header, then the bytes in blocks.
struct ObjectInput<'a> {
    rest: &'a [u8],
    block_remaining: usize,
}

/// `IOException.getMessage()`; `EOFException` has none.
type StreamError = Option<String>;

impl<'a> ObjectInput<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], StreamError> {
        let (head, rest) = self.rest.split_at_checked(n).ok_or(None)?;
        self.rest = rest;
        Ok(head)
    }

    fn new(bytes: &'a [u8]) -> Result<Self, StreamError> {
        let mut input = ObjectInput {
            rest: bytes,
            block_remaining: 0,
        };
        let header = input.take(4)?;
        if header != [0xAC, 0xED, 0x00, 0x05] {
            let header = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
            return Err(Some(format!("invalid stream header: {header:08X}")));
        }
        Ok(input)
    }

    fn read_byte(&mut self) -> Result<u8, StreamError> {
        let header_eof = |_| Some("unexpected EOF while reading block data header".into());
        while self.block_remaining == 0 {
            self.block_remaining = match self.take(1)?[0] {
                0x77 => usize::from(self.take(1).map_err(header_eof)?[0]),
                0x7A => {
                    let length = self.take(4).map_err(header_eof)?;
                    let length = i32::from_be_bytes([length[0], length[1], length[2], length[3]]);
                    usize::try_from(length).map_err(|_| {
                        Some(format!("illegal block data header length: {length}"))
                    })?
                }
                0x79 => 0,
                0x70..=0x7E => return Err(None),
                code => return Err(Some(format!("invalid type code: {code:02X}"))),
            };
        }
        let byte = self
            .take(1)
            .map_err(|_| Some("unexpected EOF in middle of data block".into()))?[0];
        self.block_remaining -= 1;
        Ok(byte)
    }

    fn read_int(&mut self) -> Result<i32, StreamError> {
        let mut bytes = [0; 4];
        for byte in &mut bytes {
            *byte = self.read_byte()?;
        }
        Ok(i32::from_be_bytes(bytes))
    }
}

/// Loads the [`E2ENetwork`] from a file written with `ObjectOutputStream.writeInt`: the
/// number of routers, then the upper triangle of the latency matrix row by row.
pub struct TriangularMatrixParser {
    filename: String,
    ratio: f64,
}

impl TriangularMatrixParser {
    pub fn new<R: SimRng>(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(TriangularMatrixParser {
            filename: sim.config.get_string(&format!("{prefix}.file"))?,
            ratio: sim.config.get_double(&format!("{prefix}.ratio"))?,
        })
    }

    fn load(&self, bytes: &[u8], network: &mut E2ENetwork) -> SimResult<()> {
        let io = |message: StreamError| SimError::Java {
            class: "java.lang.RuntimeException",
            message,
        };
        let mut input = ObjectInput::new(bytes).map_err(io)?;
        progress!(
            "TriangularMatrixParser: Reading {} from local file system",
            self.filename
        );
        let size = input.read_int().map_err(io)?;
        network.reset(size, true)?;
        progress!("TriangularMatrixParser: reading {size} rows");
        let mut count = 0;
        for r in 0..size {
            for c in r + 1..size {
                let x = (self.ratio * f64::from(input.read_int().map_err(io)?)) as i32;
                count += 1;
                network.set_latency(r, c, x)?;
            }
        }
        progress!("TriangularMatrixParser: Read {count} entries");
        Ok(())
    }
}

impl<R: SimRng> Control<R> for TriangularMatrixParser {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        // a file that cannot be opened is looked up through the class loader, where it is
        // not found either, and reading the null stream fails
        let bytes = fs::read(&self.filename)
            .map_err(|_| SimError::runtime("Stream closed"))?;
        self.load(&bytes, sim.statics())?;
        Ok(false)
    }
}
