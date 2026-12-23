use crate::reader::{Checkpoint, DigestTrace, TraceError, TraceReader};
use std::collections::VecDeque;
use std::io::BufRead;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DigestDiff {
    Equal,
    /// `a`/`b` are the two sides' `D` lines at the first index where they disagree; `None` means
    /// that side has no such checkpoint. Both `None`: every `D` line matches and only `Z` differs.
    Differ {
        last_match: Option<Checkpoint>,
        a: Option<Checkpoint>,
        b: Option<Checkpoint>,
    },
}

pub fn diff_digests(a: &DigestTrace, b: &DigestTrace) -> DigestDiff {
    if a == b {
        return DigestDiff::Equal;
    }
    let matching = a
        .checkpoints
        .iter()
        .zip(&b.checkpoints)
        .take_while(|(x, y)| x == y)
        .count();
    DigestDiff::Differ {
        last_match: matching.checked_sub(1).map(|i| a.checkpoints[i]),
        a: a.checkpoints.get(matching).copied(),
        b: b.checkpoints.get(matching).copied(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

#[derive(Debug)]
pub struct InputError {
    pub side: Side,
    pub error: TraceError,
}

/// The first line at which two full traces differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullDiff {
    pub line: u64,
    pub a: Vec<u8>,
    pub b: Vec<u8>,
    /// Common lines just before `line`.
    pub before: Vec<Vec<u8>>,
    /// Lines following `line` on each side, as far as they could be read.
    pub a_after: Vec<Vec<u8>>,
    pub b_after: Vec<Vec<u8>>,
    /// `(seq, time)` of the last `C` record before `line`.
    pub checkpoint: Option<(u64, i64)>,
    /// The differing line belongs to that checkpoint's state dump on at least one side.
    pub in_dump: bool,
}

fn following<R: BufRead>(reader: &mut TraceReader<R>, count: usize) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    while lines.len() < count && matches!(reader.next_record(), Ok(Some(_))) {
        lines.push(reader.line().to_vec());
    }
    lines
}

/// Compares two full traces line by line in constant memory, validating both as it goes.
/// `Ok(None)` means equal, and then both are fully validated; after a difference the rest of
/// either trace is not checked.
pub fn diff_full<A: BufRead, B: BufRead>(
    a: &mut TraceReader<A>,
    b: &mut TraceReader<B>,
    context: usize,
) -> Result<Option<FullDiff>, InputError> {
    let mut before = VecDeque::with_capacity(context + 1);
    loop {
        let checkpoint = a.last_checkpoint();
        let record_a = a.next_record().map_err(|error| InputError {
            side: Side::A,
            error,
        })?;
        let record_b = b.next_record().map_err(|error| InputError {
            side: Side::B,
            error,
        })?;
        if record_a.is_none() && record_b.is_none() {
            return Ok(None);
        }
        if a.line() != b.line() {
            return Ok(Some(FullDiff {
                line: a.line_number(),
                a: a.line().to_vec(),
                b: b.line().to_vec(),
                before: before.into(),
                in_dump: [a.line(), b.line()]
                    .iter()
                    .any(|line| matches!(line.first(), Some(b'N' | b'P'))),
                a_after: following(a, context),
                b_after: following(b, context),
                checkpoint,
            }));
        }
        if before.len() == context {
            before.pop_front();
        }
        if context > 0 {
            before.push_back(a.line().to_vec());
        }
    }
}
