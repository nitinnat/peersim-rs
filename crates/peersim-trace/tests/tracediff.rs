mod common;

use common::{build, Variant};
use flate2::{write::GzEncoder, Compression};
use peersim_trace::Mode;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn trace(mode: Mode, variant: Variant, name: &str) -> PathBuf {
    file(name, &build(mode, variant))
}

fn tracediff(args: &[&PathBuf]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_tracediff"))
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn digest_equal() {
    let a = trace(Mode::Digest, Variant::Base, "de_a.digest");
    let b = trace(Mode::Digest, Variant::Base, "de_b.digest");
    let (code, out, _) = tracediff(&[&a, &b]);
    assert_eq!(code, 0);
    assert!(
        out.starts_with("equal: 3 checkpoints, 21 records, sha256 "),
        "{out}"
    );
}

#[test]
fn digest_different_checkpoint() {
    let a = trace(Mode::Digest, Variant::Base, "dd_a.digest");
    let b = trace(Mode::Digest, Variant::MidDraw, "dd_b.digest");
    let (code, out, _) = tracediff(&[&a, &b]);
    assert_eq!(code, 1);
    assert!(
        out.contains("first differing checkpoint: seq 1\n  a: time 10 records 15 sha256 "),
        "{out}"
    );
    assert!(
        out.contains("last matching checkpoint: seq 0 time 0 records 8\n"),
        "{out}"
    );
}

#[test]
fn digest_different_from_the_start() {
    let a = trace(Mode::Digest, Variant::Base, "ds_a.digest");
    let b = trace(Mode::Digest, Variant::EarlyDraw, "ds_b.digest");
    let (code, out, _) = tracediff(&[&a, &b]);
    assert_eq!(code, 1);
    assert!(out.contains("first differing checkpoint: seq 0\n"), "{out}");
    assert!(out.contains("last matching checkpoint: none\n"), "{out}");
}

#[test]
fn digest_missing_checkpoint_and_tail() {
    let a = trace(Mode::Digest, Variant::Base, "dm_a.digest");
    let short = trace(Mode::Digest, Variant::Short, "dm_b.digest");
    let (code, out, _) = tracediff(&[&a, &short]);
    assert_eq!(code, 1);
    assert!(
        out.contains("first differing checkpoint: seq 2\n  a: time 20 "),
        "{out}"
    );
    assert!(
        out.contains("  b: no such checkpoint (trace ends earlier than a)\n"),
        "{out}"
    );
    assert!(
        out.contains("last matching checkpoint: seq 1 time 10 records 15\n"),
        "{out}"
    );

    let tail = trace(Mode::Digest, Variant::Tail, "dm_c.digest");
    let (code, out, _) = tracediff(&[&a, &tail]);
    assert_eq!(code, 1);
    assert!(
        out.contains("all 3 checkpoints match; the traces differ after the final checkpoint\n"),
        "{out}"
    );
    assert!(
        out.contains("  a: Z records 21 ") && out.contains("  b: Z records 22 "),
        "{out}"
    );
    assert!(
        out.contains("last matching checkpoint: seq 2 time 20 records 21\n"),
        "{out}"
    );
}

#[test]
fn full_equal_plain_and_gzip() {
    let bytes = build(Mode::Full, Variant::Base);
    let a = file("fe_a.trace", &bytes);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&bytes).unwrap();
    let b = file("fe_b.trace.gz", &encoder.finish().unwrap());
    let (code, out, _) = tracediff(&[&a, &b]);
    assert_eq!((code, out.as_str()), (0, "equal: 22 lines\n"));
    let (code, _, _) = tracediff(&[&b, &b]);
    assert_eq!(code, 0);
}

#[test]
fn full_different() {
    let a = trace(Mode::Full, Variant::Base, "fd_a.trace");
    let b = trace(Mode::Full, Variant::DumpValue, "fd_b.trace");
    let (code, out, _) = tracediff(&[&a, &b]);
    assert_eq!(code, 1);
    let expected = "\
different
first differing line: 15
  a: [P protocol state] P 0 V4004000000000000
  b: [P protocol state] P 0 V4022000000000000
enclosing checkpoint: seq 1 time 10, inside its state dump
context:
    12: N 0 0 0
    13: P 0 V3ff8000000000000
    14: N 1 1 0
  a 15: P 0 V4004000000000000
  a 16: O done
  a 17: C 2 20 2
  a 18: N 0 0 0
  b 15: P 0 V4022000000000000
  b 16: O done
  b 17: C 2 20 2
  b 18: N 0 0 0
";
    assert_eq!(out, expected);

    let c = trace(Mode::Full, Variant::MidDraw, "fd_c.trace");
    let (code, out, _) = tracediff(&[&a, &c]);
    assert_eq!(code, 1);
    assert!(
        out.contains("first differing line: 10\n  a: [R random draw] R 31 4\n"),
        "{out}"
    );
    assert!(
        out.contains("enclosing checkpoint: after the state dump of seq 0 time 0\n"),
        "{out}"
    );

    let d = trace(Mode::Full, Variant::EarlyDraw, "fd_d.trace");
    let (_, out, _) = tracediff(&[&a, &d]);
    assert!(
        out.contains("enclosing checkpoint: none, before the first checkpoint\n"),
        "{out}"
    );

    let e = trace(Mode::Full, Variant::Tail, "fd_e.trace");
    let (code, out, _) = tracediff(&[&a, &e]);
    assert_eq!(code, 1);
    assert!(
        out.contains("first differing line: 22\n  a: [Z end] Z 21 "),
        "{out}"
    );
    assert!(out.contains("  b: [O stdout line] O tail\n"), "{out}");
}

#[test]
fn full_against_digest() {
    let full = trace(Mode::Full, Variant::Base, "fg_a.trace");
    let digest = trace(Mode::Digest, Variant::Base, "fg_b.digest");
    for pair in [[&full, &digest], [&digest, &full]] {
        let (code, out, _) = tracediff(&pair);
        assert_eq!(code, 0);
        assert!(out.contains("\nequal: 3 checkpoints, 21 records"), "{out}");
    }
    let other = trace(Mode::Digest, Variant::DumpValue, "fg_c.digest");
    let (code, out, _) = tracediff(&[&full, &other]);
    assert_eq!(code, 1);
    assert!(out.contains("first differing checkpoint: seq 1\n"), "{out}");
    assert!(
        out.contains("last matching checkpoint: seq 0 time 0 records 8\n"),
        "{out}"
    );
}

#[test]
fn malformed_input() {
    let good = trace(Mode::Full, Variant::Base, "mi_good.trace");
    let bytes = build(Mode::Full, Variant::Base);
    let truncated = file("mi_truncated.trace", &bytes[..bytes.len() - 70]);
    let (code, out, err) = tracediff(&[&good, &truncated]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.contains("mi_truncated.trace: line 22: trace ends without a Z record"),
        "{err}"
    );

    let mut corrupt = build(Mode::Full, Variant::Base);
    corrupt[20] = b'9';
    let corrupt = file("mi_corrupt.trace", &corrupt);
    let (code, _, err) = tracediff(&[&corrupt, &corrupt]);
    assert_eq!(code, 2);
    assert!(
        err.contains("mi_corrupt.trace: line 22: Z sha256 does not match"),
        "{err}"
    );

    let digest = trace(Mode::Digest, Variant::Base, "mi_good.digest");
    let (code, _, err) = tracediff(&[&digest, &corrupt]);
    assert_eq!(code, 2);
    assert!(err.contains("Z sha256 does not match"), "{err}");

    let garbage = file("mi_garbage.trace", b"not a trace\n");
    let (code, _, err) = tracediff(&[&garbage, &good]);
    assert_eq!(code, 2);
    assert!(err.contains("line 1: missing header"), "{err}");

    let missing = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mi_does_not_exist");
    assert_eq!(tracediff(&[&good, &missing]).0, 2);
    let (code, _, err) = tracediff(&[&good]);
    assert_eq!(code, 2);
    assert!(err.contains("usage: tracediff <a> <b>"), "{err}");
}

#[test]
fn version() {
    let (code, out, _) = tracediff(&[&"--version".into()]);
    assert_eq!((code, out), (0, format!("tracediff {}\n", env!("CARGO_PKG_VERSION"))));
}
