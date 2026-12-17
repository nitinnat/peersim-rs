//! The Rust side of docs/TRACE_FORMAT.md: writer, validating reader and trace comparison.

mod diff;
mod reader;
mod writer;

pub use diff::{diff_digests, diff_full, DigestDiff, FullDiff, InputError, Side};
pub use reader::{
    open, Checkpoint, DigestTrace, Event, Input, ProtocolState, Record, Sha256Hash, TraceError,
    TraceKind, TraceReader,
};
pub use writer::{FailState, Mode, NullTracer, StdoutLines, TraceWriter, Tracer, DIGEST_HEADER, HEADER};
