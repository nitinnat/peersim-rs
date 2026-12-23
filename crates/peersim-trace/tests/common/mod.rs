#![allow(dead_code)]

use peersim_trace::{FailState, Mode, TraceWriter, Tracer};
use sha2::{Digest, Sha256};

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Appends the `Z` line a full trace with this body (header included) must end with.
pub fn seal(body: &str) -> Vec<u8> {
    format!(
        "{body}Z {} {}\n",
        body.lines().count(),
        hex(&Sha256::digest(body))
    )
    .into_bytes()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Variant {
    Base,
    /// Line 3 differs, before the first checkpoint.
    EarlyDraw,
    /// Line 10 differs, between the dumps of checkpoints 0 and 1.
    MidDraw,
    /// Line 15 differs, inside the dump of checkpoint 1.
    DumpValue,
    /// An extra line 22 after the final checkpoint.
    Tail,
    /// The final checkpoint is missing.
    Short,
}

fn dump<T: Tracer>(t: &mut T, time: i64, values: [f64; 2]) {
    t.checkpoint_start(time, 2);
    for (index, value) in values.into_iter().enumerate() {
        t.node(index, index as i64, FailState::Ok);
        t.protocol(0, None, Some(value));
    }
    t.checkpoint_end();
}

pub fn build(mode: Mode, variant: Variant) -> Vec<u8> {
    let mut t = TraceWriter::new(Vec::new(), mode);
    t.seed(42);
    t.draw(32, (variant == Variant::EarlyDraw).into());
    dump(&mut t, 0, [1.0, 2.0]);
    t.event_removed(10, Some(1), 0, "example.Event");
    t.draw(31, if variant == Variant::MidDraw { 5 } else { 4 });
    dump(
        &mut t,
        10,
        [
            1.5,
            if variant == Variant::DumpValue {
                9.0
            } else {
                2.5
            },
        ],
    );
    t.stdout_line(b"done");
    if variant != Variant::Short {
        dump(&mut t, 20, [3.0, 4.0]);
    }
    if variant == Variant::Tail {
        t.stdout_line(b"tail");
    }
    t.close().unwrap();
    t.into_inner()
}
