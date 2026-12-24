use peersim_trace::{
    diff_digests, diff_full, open, Checkpoint, DigestDiff, DigestTrace, FullDiff, Input, Side,
    TraceKind, TraceReader,
};
use std::process::ExitCode;

const CONTEXT: usize = 3;
const MAX_SHOWN: usize = 160;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn shown(line: &[u8]) -> String {
    let text = String::from_utf8_lossy(line);
    if text.chars().count() <= MAX_SHOWN {
        return text.into_owned();
    }
    let head: String = text.chars().take(MAX_SHOWN).collect();
    format!("{head}... ({} bytes)", line.len())
}

fn kind_name(line: &[u8]) -> &'static str {
    match line.first() {
        Some(b'S') => "S seed",
        Some(b'R') => "R random draw",
        Some(b'A') => "A event added",
        Some(b'E') => "E event removed",
        Some(b'Q') => "Q queue empty",
        Some(b'O') => "O stdout line",
        Some(b'C') => "C checkpoint start",
        Some(b'N') => "N node",
        Some(b'P') => "P protocol state",
        Some(b'Z') => "Z end",
        _ => "?",
    }
}

fn describe(checkpoint: Option<Checkpoint>, other_side: &str) -> String {
    match checkpoint {
        Some(c) => format!(
            "time {} records {} sha256 {}",
            c.time,
            c.records,
            hex(&c.sha256)
        ),
        None => format!("no such checkpoint (trace ends earlier than {other_side})"),
    }
}

fn report_digests(a: &DigestTrace, b: &DigestTrace) -> bool {
    let DigestDiff::Differ {
        last_match,
        a: at_a,
        b: at_b,
    } = diff_digests(a, b)
    else {
        println!(
            "equal: {} checkpoints, {} records, sha256 {}",
            a.checkpoints.len(),
            a.records,
            hex(&a.sha256)
        );
        return true;
    };
    println!("different");
    if at_a.is_none() && at_b.is_none() {
        println!(
            "all {} checkpoints match; the traces differ after the final checkpoint",
            a.checkpoints.len()
        );
        println!("  a: Z records {} sha256 {}", a.records, hex(&a.sha256));
        println!("  b: Z records {} sha256 {}", b.records, hex(&b.sha256));
    } else {
        let seq = at_a.or(at_b).map_or(0, |c| c.seq);
        println!("first differing checkpoint: seq {seq}");
        println!("  a: {}", describe(at_a, "b"));
        println!("  b: {}", describe(at_b, "a"));
    }
    match last_match {
        Some(c) => println!(
            "last matching checkpoint: seq {} time {} records {}",
            c.seq, c.time, c.records
        ),
        None => println!("last matching checkpoint: none"),
    }
    false
}

fn report_full(diff: &FullDiff) {
    println!("different");
    println!("first differing line: {}", diff.line);
    println!("  a: [{}] {}", kind_name(&diff.a), shown(&diff.a));
    println!("  b: [{}] {}", kind_name(&diff.b), shown(&diff.b));
    match diff.checkpoint {
        Some((seq, time)) if diff.in_dump => {
            println!("enclosing checkpoint: seq {seq} time {time}, inside its state dump")
        }
        Some((seq, time)) => {
            println!("enclosing checkpoint: after the state dump of seq {seq} time {time}")
        }
        None => println!("enclosing checkpoint: none, before the first checkpoint"),
    }
    let first = diff.line - diff.before.len() as u64;
    println!("context:");
    for (number, line) in (first..).zip(&diff.before) {
        println!("    {number}: {}", shown(line));
    }
    for (side, at, after) in [("a", &diff.a, &diff.a_after), ("b", &diff.b, &diff.b_after)] {
        for (number, line) in (diff.line..).zip(std::iter::once(at).chain(after)) {
            println!("  {side} {number}: {}", shown(line));
        }
    }
}

fn run(path_a: &str, path_b: &str) -> Result<bool, String> {
    let load = |path: &str| -> Result<TraceReader<Input>, String> {
        let input = open(path).map_err(|e| format!("{path}: {e}"))?;
        TraceReader::new(input).map_err(|e| format!("{path}: {e}"))
    };
    let (mut a, mut b) = (load(path_a)?, load(path_b)?);
    if a.kind() == TraceKind::Full && b.kind() == TraceKind::Full {
        let diff = diff_full(&mut a, &mut b, CONTEXT).map_err(|e| {
            format!(
                "{}: {}",
                if e.side == Side::A { path_a } else { path_b },
                e.error
            )
        })?;
        return Ok(match diff {
            Some(diff) => {
                report_full(&diff);
                false
            }
            None => {
                println!("equal: {} lines", a.line_number());
                true
            }
        });
    }
    let mixed = a.kind() != b.kind();
    let digest_a = DigestTrace::read(&mut a).map_err(|e| format!("{path_a}: {e}"))?;
    let digest_b = DigestTrace::read(&mut b).map_err(|e| format!("{path_b}: {e}"))?;
    if mixed {
        println!("comparing the digest derived from the full trace with the digest trace");
    }
    Ok(report_digests(&digest_a, &digest_b))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--version") {
        println!("tracediff {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let [a, b] = args.as_slice() else {
        eprintln!("usage: tracediff <a> <b>");
        eprintln!("compares two peersim traces (full or digest, optionally gzipped)");
        eprintln!("exit status: 0 equal, 1 different, 2 malformed input");
        return ExitCode::from(2);
    };
    match run(a, b) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("tracediff: {message}");
            ExitCode::from(2)
        }
    }
}
