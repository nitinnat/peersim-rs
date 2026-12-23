mod common;

use common::{build, hex, seal, Variant};
use peersim_trace::{
    diff_digests, diff_full, Checkpoint, DigestDiff, DigestTrace, Event, FailState, Mode,
    NullTracer, ProtocolState, Record, StdoutLines, TraceError, TraceKind, TraceReader,
    TraceWriter, Tracer,
};
use sha2::{Digest, Sha256};

// Written by hand from docs/TRACE_FORMAT.md. The three hashes come from `sha256sum` over the
// first 16 lines (end of checkpoint 0's dump) and over all 21 lines.
const BODY: &str = concat!(
    "H peersim-trace 1\n",
    "S 1234567890\n",
    "R 31 1553932502\n",
    "R 32 -1155099828\n",
    "O hello world\n",
    "A 100 5 1 peersim.edsim.NextCycleEvent\n",
    "R 31 7\n",
    "A 0 - 0 peersim.edsim.ControlEvent\n",
    "E 0 - 0 peersim.edsim.ControlEvent\n",
    "C 0 0 2\n",
    "N 0 0 0\n",
    "P 0 L[1,null]V3ff0000000000000\n",
    "P 1 -\n",
    "N 1 -7 2\n",
    "P 0 L[]\n",
    "P 1 V7ff8000000000000\n",
    "E 100 5 1 peersim.edsim.NextCycleEvent\n",
    "Q\n",
    "O \n",
    "O partial\n",
    "C 1 100 0\n",
);
const SHA_16: &str = "9b2fc83f186ef0ce843b1dc6f2ca62e444f250a0706e467480e063e745f7bfcb";
const SHA_21: &str = "dd0f17daf1c8bae05c96f29142674108e1066d80bdcb8ccd1ede491b68a64642";
const SHA_HEADER: &str = "52d600febdf074ffaa80c11e09761eccbb347a0fbcfed1a296c273051a934018";

fn write_sample<T: Tracer>(t: &mut T) {
    let mut stdout = StdoutLines::new();
    t.seed(1234567890);
    t.draw(31, 1553932502);
    t.draw(32, -1155099828);
    stdout.feed(t, b"hello ");
    stdout.feed(t, b"world\n");
    t.event_added(100, Some(5), 1, "peersim.edsim.NextCycleEvent");
    t.draw(31, 7);
    t.event_added(0, None, 0, "peersim.edsim.ControlEvent");
    t.event_removed(0, None, 0, "peersim.edsim.ControlEvent");
    t.checkpoint_start(0, 2);
    t.node(0, 0, FailState::Ok);
    t.protocol(0, Some(&mut [Some(1), None].into_iter()), Some(1.0));
    t.protocol(1, None, None);
    t.node(1, -7, FailState::Down);
    t.protocol(0, Some(&mut std::iter::empty()), None);
    t.protocol(1, None, Some(f64::from_bits(0x7ff8000000000000)));
    t.checkpoint_end();
    t.event_removed(100, Some(5), 1, "peersim.edsim.NextCycleEvent");
    t.queue_empty();
    stdout.feed(t, b"\npart");
    stdout.feed(t, b"ial");
    stdout.finish(t);
    t.checkpoint_start(100, 0);
    t.checkpoint_end();
}

fn sample(mode: Mode) -> Vec<u8> {
    let mut t = TraceWriter::new(Vec::new(), mode);
    write_sample(&mut t);
    assert_eq!(t.records(), 21);
    t.close().unwrap();
    t.into_inner()
}

fn records(bytes: &[u8]) -> Result<Vec<Record>, TraceError> {
    let mut reader = TraceReader::new(bytes)?;
    let mut out = Vec::new();
    while let Some(record) = reader.next_record()? {
        out.push(record);
    }
    Ok(out)
}

fn error(bytes: &[u8]) -> String {
    records(bytes).unwrap_err().to_string()
}

fn replay<T: Tracer>(record: &Record, t: &mut T) {
    match record {
        Record::Seed(seed) => t.seed(*seed),
        Record::Draw { bits, value } => t.draw(*bits, *value),
        Record::Added(e) => t.event_added(e.time, e.node, e.pid, &e.class),
        Record::Removed(e) => t.event_removed(e.time, e.node, e.pid, &e.class),
        Record::QueueEmpty => t.queue_empty(),
        Record::Stdout(text) => t.stdout_line(text),
        Record::CheckpointStart { time, size, .. } => t.checkpoint_start(*time, *size),
        Record::Node {
            index,
            id,
            failstate,
        } => t.node(*index as usize, *id, *failstate),
        Record::Protocol { pid, state } => match &state.links {
            Some(links) => t.protocol(
                *pid,
                Some(&mut links.iter().copied()),
                state.value.map(f64::from_bits),
            ),
            None => t.protocol(*pid, None, state.value.map(f64::from_bits)),
        },
        Record::Digest(_) | Record::End { .. } => unreachable!(),
    }
}

#[test]
fn full_mode_exact_bytes() {
    let expected = format!("{BODY}Z 21 {SHA_21}\n");
    assert_eq!(String::from_utf8(sample(Mode::Full)).unwrap(), expected);
}

#[test]
fn digest_mode_exact_bytes() {
    let expected =
        format!("H peersim-digest 1\nD 0 0 16 {SHA_16}\nD 1 100 21 {SHA_21}\nZ 21 {SHA_21}\n");
    assert_eq!(String::from_utf8(sample(Mode::Digest)).unwrap(), expected);
}

#[test]
fn empty_trace() {
    let mut t = TraceWriter::new(Vec::new(), Mode::Full);
    t.close().unwrap();
    t.close().unwrap();
    let bytes = t.into_inner();
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        format!("H peersim-trace 1\nZ 1 {SHA_HEADER}\n")
    );
    assert_eq!(records(&bytes).unwrap().len(), 1);
}

#[test]
fn integer_extremes() {
    let mut t = TraceWriter::new(Vec::new(), Mode::Full);
    t.seed(i64::MIN);
    t.seed(i64::MAX);
    t.draw(1, 0);
    t.draw(32, i32::MIN);
    t.draw(32, i32::MAX);
    t.event_added(i64::MAX, Some(i64::MIN), i32::MAX, "a.B$C");
    t.close().unwrap();
    let bytes = t.into_inner();
    let body = concat!(
        "H peersim-trace 1\n",
        "S -9223372036854775808\n",
        "S 9223372036854775807\n",
        "R 1 0\n",
        "R 32 -2147483648\n",
        "R 32 2147483647\n",
        "A 9223372036854775807 -9223372036854775808 2147483647 a.B$C\n",
    );
    assert_eq!(bytes, seal(body));
    assert_eq!(
        records(&bytes).unwrap()[3],
        Record::Draw {
            bits: 32,
            value: i32::MIN
        }
    );
}

#[test]
fn reader_yields_typed_records() {
    let parsed = records(&sample(Mode::Full)).unwrap();
    assert_eq!(parsed.len(), 21);
    assert_eq!(parsed[0], Record::Seed(1234567890));
    assert_eq!(
        parsed[2],
        Record::Draw {
            bits: 32,
            value: -1155099828
        }
    );
    assert_eq!(parsed[3], Record::Stdout(b"hello world".to_vec()));
    assert_eq!(
        parsed[4],
        Record::Added(Event {
            time: 100,
            node: Some(5),
            pid: 1,
            class: "peersim.edsim.NextCycleEvent".into()
        })
    );
    assert_eq!(
        parsed[7],
        Record::Removed(Event {
            time: 0,
            node: None,
            pid: 0,
            class: "peersim.edsim.ControlEvent".into()
        })
    );
    assert_eq!(
        parsed[8],
        Record::CheckpointStart {
            seq: 0,
            time: 0,
            size: 2
        }
    );
    assert_eq!(
        parsed[9],
        Record::Node {
            index: 0,
            id: 0,
            failstate: FailState::Ok
        }
    );
    assert_eq!(
        parsed[10],
        Record::Protocol {
            pid: 0,
            state: ProtocolState {
                links: Some(vec![Some(1), None]),
                value: Some(1f64.to_bits())
            }
        }
    );
    assert_eq!(
        parsed[11],
        Record::Protocol {
            pid: 1,
            state: ProtocolState {
                links: None,
                value: None
            }
        }
    );
    assert_eq!(
        parsed[12],
        Record::Node {
            index: 1,
            id: -7,
            failstate: FailState::Down
        }
    );
    assert_eq!(
        parsed[13],
        Record::Protocol {
            pid: 0,
            state: ProtocolState {
                links: Some(vec![]),
                value: None
            }
        }
    );
    assert_eq!(parsed[16], Record::QueueEmpty);
    assert_eq!(parsed[17], Record::Stdout(Vec::new()));
    assert_eq!(
        parsed[19],
        Record::CheckpointStart {
            seq: 1,
            time: 100,
            size: 0
        }
    );
    assert!(matches!(parsed[20], Record::End { records: 21, .. }));
    assert_eq!(
        parsed.iter().map(Record::kind).collect::<String>(),
        "SRROARAECNPPNPPEQOOCZ"
    );
}

#[test]
fn round_trip_writer_reader_writer() {
    let original = sample(Mode::Full);
    for mode in [Mode::Full, Mode::Digest] {
        let mut t = TraceWriter::new(Vec::new(), mode);
        let mut reader = TraceReader::new(&original[..]).unwrap();
        while let Some(record) = reader.next_record().unwrap() {
            if !matches!(record, Record::End { .. }) {
                replay(&record, &mut t);
            }
            if reader.completed_checkpoint().is_some() {
                t.checkpoint_end();
            }
        }
        t.close().unwrap();
        assert_eq!(t.into_inner(), sample(mode));
    }
}

#[test]
fn digest_matches_full() {
    let full = sample(Mode::Full);
    let digest = sample(Mode::Digest);
    let mut full_reader = TraceReader::new(&full[..]).unwrap();
    let mut digest_reader = TraceReader::new(&digest[..]).unwrap();
    assert_eq!(full_reader.kind(), TraceKind::Full);
    assert_eq!(digest_reader.kind(), TraceKind::Digest);
    let derived = DigestTrace::read(&mut full_reader).unwrap();
    let stored = DigestTrace::read(&mut digest_reader).unwrap();
    assert_eq!(diff_digests(&derived, &stored), DigestDiff::Equal);
    assert_eq!(hex(&stored.checkpoints[0].sha256), SHA_16);
    assert_eq!(
        (stored.checkpoints[1].seq, stored.checkpoints[1].time),
        (1, 100)
    );
    let mut rewritten = Vec::new();
    derived.write_to(&mut rewritten).unwrap();
    assert_eq!(rewritten, digest);
}

// Crosses the writer's 64 KiB buffer many times and checks every hash against one computed
// straight from the full trace's bytes.
#[test]
fn large_trace_hashes() {
    let long_line = vec![b'x'; 200_000];
    let write = |mode| {
        let mut t = TraceWriter::new(Vec::new(), mode);
        let mut state = 7u64;
        for round in 0..4 {
            for _ in 0..50_000 {
                state = state.wrapping_mul(0x5DEECE66D).wrapping_add(0xB);
                t.draw(32, (state >> 16) as i32);
            }
            t.stdout_line(&long_line[..50_000 * (round + 1)]);
            t.checkpoint_start(round as i64, 3000);
            for index in 0..3000 {
                t.node(index, index as i64, FailState::Ok);
                t.protocol(0, Some(&mut (0..30).map(Some)), Some(index as f64));
            }
            t.checkpoint_end();
        }
        t.close().unwrap();
        t.into_inner()
    };
    let full = write(Mode::Full);
    let digest = write(Mode::Digest);
    let z_at = full[..full.len() - 1]
        .iter()
        .rposition(|&b| b == b'\n')
        .unwrap()
        + 1;
    let lines = full[..z_at].iter().filter(|&&b| b == b'\n').count();
    assert_eq!(lines, 1 + 4 * (50_000 + 1 + 1 + 6000));
    assert_eq!(
        &full[z_at..],
        format!("Z {lines} {}\n", hex(&Sha256::digest(&full[..z_at]))).as_bytes()
    );
    assert!(digest.ends_with(&full[z_at..]));

    let stored = DigestTrace::read(&mut TraceReader::new(&digest[..]).unwrap()).unwrap();
    let derived = DigestTrace::read(&mut TraceReader::new(&full[..]).unwrap()).unwrap();
    assert_eq!(stored, derived);
    let mut offset = 0;
    let mut line = 0;
    for checkpoint in &stored.checkpoints {
        while line < checkpoint.records {
            offset += full[offset..].iter().position(|&b| b == b'\n').unwrap() + 1;
            line += 1;
        }
        assert_eq!(
            hex(&checkpoint.sha256),
            hex(&Sha256::digest(&full[..offset]))
        );
    }
    assert_eq!(stored.checkpoints.len(), 4);
}

#[test]
fn stdout_lines() {
    let lines = |chunks: &[&[u8]]| {
        let mut t = TraceWriter::new(Vec::new(), Mode::Full);
        let mut stdout = StdoutLines::new();
        for chunk in chunks {
            stdout.feed(&mut t, chunk);
        }
        stdout.finish(&mut t);
        stdout.finish(&mut t);
        t.close().unwrap();
        let mut parsed = records(&t.into_inner()).unwrap();
        parsed.pop();
        parsed
            .into_iter()
            .map(|r| match r {
                Record::Stdout(text) => String::from_utf8_lossy(&text).into_owned(),
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&[b"a\nb\n"]), ["a", "b"]);
    assert_eq!(lines(&[b"a\nb"]), ["a", "b"]);
    assert_eq!(
        lines(&[b"a", b"", b"b\n\n", b"\nc d ", b" e"]),
        ["ab", "", "", "c d  e"]
    );
    assert_eq!(lines(&[b"x\r\n"]), ["x\r"]);
    assert_eq!(lines(&[]), [""; 0]);
    assert_eq!(lines(&["h\u{e9}\n".as_bytes()]), ["h\u{e9}"]);
    assert_eq!(lines(&[b"\xff\n"]), ["\u{fffd}"]);
}

#[test]
fn null_tracer_and_dyn() {
    let mut null = NullTracer;
    assert!(!null.enabled());
    write_sample(&mut null);
    null.close().unwrap();

    let mut writer = TraceWriter::new(Vec::new(), Mode::Full);
    {
        let dynamic: &mut dyn Tracer = &mut writer;
        dynamic.draw(31, 5);
        StdoutLines::new().feed(dynamic, b"x\n");
        dynamic.close().unwrap();
    }
    assert_eq!(
        writer.into_inner(),
        seal("H peersim-trace 1\nR 31 5\nO x\n")
    );
}

#[test]
fn io_errors_surface_at_close() {
    struct Failing;
    impl std::io::Write for Failing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut t = TraceWriter::new(Failing, Mode::Full);
    for _ in 0..100_000 {
        t.draw(32, 1);
    }
    assert_eq!(t.close().unwrap_err().to_string(), "disk full");
}

#[test]
fn reader_rejects_malformed_full_traces() {
    let h = "H peersim-trace 1\n";
    let sealed = |rest: &str| seal(&format!("{h}{rest}"));
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (b"".to_vec(), "line 1: missing header"),
        (
            b"H peersim-trace 2\nZ 1 00\n".to_vec(),
            "line 1: missing header",
        ),
        (
            format!("{h}R 31 5\n").into_bytes(),
            "line 3: trace ends without a Z record",
        ),
        (
            format!("{h}R 31 5").into_bytes(),
            "line 2: line does not end in a newline",
        ),
        (
            format!("{h}Z 2 {SHA_HEADER}\n").into_bytes(),
            "line 2: Z says 2 records, counted 1",
        ),
        (
            format!("{h}Z 1 {}\n", SHA_16).into_bytes(),
            "line 2: Z sha256 does not match",
        ),
        (
            format!("{h}Z 1 {}\n", SHA_HEADER.to_uppercase()).into_bytes(),
            "lowercase hex",
        ),
        (
            format!("{h}Z 1 {SHA_HEADER}\nQ\n").into_bytes(),
            "line 3: data after the Z record",
        ),
        (sealed("R 31 05\n"), "line 2: bad value '05'"),
        (sealed("R 31 -0\n"), "bad value '-0'"),
        (sealed("R 31 +5\n"), "bad value '+5'"),
        (sealed("R 31 2147483648\n"), "bad value"),
        (sealed("R 33 5\n"), "bits 33 out of range"),
        (sealed("R 31  5\n"), "want 2 fields"),
        (sealed("R 31 5 \n"), "want 2 fields"),
        (sealed("Q \n"), "Q record takes no fields"),
        (sealed("O\n"), "unparseable record"),
        (sealed("\n"), "unparseable record"),
        (sealed("X 1\n"), "unknown record kind 'X'"),
        (sealed("H peersim-trace 1\n"), "header after line 1"),
        (sealed("A 1 x 0 a.B\n"), "bad node id 'x'"),
        (sealed("A 1 - 0\n"), "want 4 fields"),
        (sealed("N 0 0 0\n"), "N record outside a state dump"),
        (sealed("C 1 0 0\n"), "checkpoint seq 1, expected 0"),
        (sealed("C 0 0 1\nP 0 -\n"), "P record without a preceding N"),
        (
            sealed("C 0 0 2\nN 0 0 0\nQ\n"),
            "line 3: state dump of checkpoint 0 ends after 1 of 2 nodes",
        ),
        (
            sealed("C 0 0 1\nN 0 0 0\nN 1 1 0\n"),
            "node index 1, expected 1 of 1",
        ),
        (
            sealed("C 0 0 2\nN 1 0 0\n"),
            "node index 1, expected 0 of 2",
        ),
        (sealed("C 0 0 1\nN 0 0 3\n"), "bad failstate '3'"),
        (
            sealed("C 0 0 1\nN 0 0 0\nP 1 -\nP 0 -\n"),
            "pid 0 is not in pid order",
        ),
        (sealed("C 0 0 1\nN 0 0 0\nP 0 \n"), "bad protocol state"),
        (sealed("C 0 0 1\nN 0 0 0\nP 0 L[1,]\n"), "bad neighbour id"),
        (sealed("C 0 0 1\nN 0 0 0\nP 0 L[1\n"), "bad protocol state"),
        (
            sealed("C 0 0 1\nN 0 0 0\nP 0 V3FF0000000000000\n"),
            "bad value bits",
        ),
        (sealed("C 0 0 1\nN 0 0 0\nP 0 V3ff\n"), "bad value bits"),
        (
            sealed("C 0 0 1\nN 0 0 0\nP 0 V3ff0000000000000L[]\n"),
            "bad value bits",
        ),
        (sealed("C 0 0 1\nN 0 0 0\nP 0 L[]-\n"), "bad protocol state"),
        (
            sealed(&format!("C 0 0 0\nD 0 0 2 {SHA_16}\n")),
            "D record in a full trace",
        ),
    ];
    for (bytes, expected) in cases {
        let message = error(&bytes);
        assert!(
            message.contains(expected),
            "got '{message}', expected '{expected}'"
        );
    }
}

#[test]
fn reader_rejects_malformed_digest_traces() {
    let h = "H peersim-digest 1\n";
    let cases = [
        (
            format!("{h}D 1 0 5 {SHA_16}\nZ 5 {SHA_16}\n"),
            "checkpoint seq 1, expected 0",
        ),
        (
            format!("{h}D 0 0 1 {SHA_16}\nZ 5 {SHA_16}\n"),
            "record count 1 does not grow past 1",
        ),
        (
            format!("{h}D 0 0 5 {SHA_16}\nD 1 0 5 {SHA_21}\nZ 5 {SHA_21}\n"),
            "line 3: record count 5 does not grow past 5",
        ),
        (
            format!("{h}D 0 0 5 {SHA_16}\nZ 4 {SHA_16}\n"),
            "Z says 4 records, last D covers 5",
        ),
        (
            format!("{h}D 0 0 5 {SHA_16}\nZ 5 {SHA_21}\n"),
            "different hashes",
        ),
        (
            format!("{h}D 0 0 5 {SHA_16}\nR 31 5\nZ 6 {SHA_21}\n"),
            "R record in a digest trace",
        ),
        (
            format!("{h}D 0 0 5 {SHA_16}\n"),
            "line 3: trace ends without a Z record",
        ),
        (format!("{h}D 0 0 5 abc\nZ 5 {SHA_16}\n"), "bad sha256"),
    ];
    for (text, expected) in cases {
        let message = error(text.as_bytes());
        assert!(
            message.contains(expected),
            "got '{message}', expected '{expected}'"
        );
    }
    let ok = format!("{h}D 0 0 5 {SHA_16}\nZ 7 {SHA_21}\n");
    assert_eq!(records(ok.as_bytes()).unwrap().len(), 2);
}

fn digest_of(variant: Variant) -> DigestTrace {
    DigestTrace::read(&mut TraceReader::new(&build(Mode::Digest, variant)[..]).unwrap()).unwrap()
}

#[test]
fn digest_diff_outcomes() {
    let base = digest_of(Variant::Base);
    let seqs = |variant| match diff_digests(&base, &digest_of(variant)) {
        DigestDiff::Equal => None,
        DigestDiff::Differ { last_match, a, b } => Some((
            last_match.map(|c: Checkpoint| c.seq),
            a.map(|c| c.seq),
            b.map(|c| c.seq),
        )),
    };
    assert_eq!(seqs(Variant::Base), None);
    assert_eq!(seqs(Variant::EarlyDraw), Some((None, Some(0), Some(0))));
    assert_eq!(seqs(Variant::MidDraw), Some((Some(0), Some(1), Some(1))));
    assert_eq!(seqs(Variant::DumpValue), Some((Some(0), Some(1), Some(1))));
    assert_eq!(seqs(Variant::Tail), Some((Some(2), None, None)));
    assert_eq!(seqs(Variant::Short), Some((Some(1), Some(2), None)));
}

#[test]
fn full_diff_outcomes() {
    let base = build(Mode::Full, Variant::Base);
    let diff = |variant| {
        let other = build(Mode::Full, variant);
        let mut a = TraceReader::new(&base[..]).unwrap();
        let mut b = TraceReader::new(&other[..]).unwrap();
        diff_full(&mut a, &mut b, 2).unwrap()
    };
    assert_eq!(diff(Variant::Base), None);

    let early = diff(Variant::EarlyDraw).unwrap();
    assert_eq!(
        (early.line, early.checkpoint, early.in_dump),
        (3, None, false)
    );
    assert_eq!(
        (&early.a[..], &early.b[..]),
        (&b"R 32 0"[..], &b"R 32 1"[..])
    );
    assert_eq!(early.before, [b"S 42".to_vec()]);
    assert_eq!(early.a_after, [b"C 0 0 2".to_vec(), b"N 0 0 0".to_vec()]);

    let mid = diff(Variant::MidDraw).unwrap();
    assert_eq!(
        (mid.line, mid.checkpoint, mid.in_dump),
        (10, Some((0, 0)), false)
    );
    assert_eq!(
        mid.before,
        [
            b"P 0 V4000000000000000".to_vec(),
            b"E 10 1 0 example.Event".to_vec()
        ]
    );

    let dump = diff(Variant::DumpValue).unwrap();
    assert_eq!(
        (dump.line, dump.checkpoint, dump.in_dump),
        (15, Some((1, 10)), true)
    );
    assert_eq!(dump.b_after[0], b"O done");

    let tail = diff(Variant::Tail).unwrap();
    assert_eq!(
        (tail.line, tail.checkpoint, tail.in_dump),
        (22, Some((2, 20)), false)
    );
    assert_eq!((tail.a[0], &tail.b[..]), (b'Z', &b"O tail"[..]));
    assert!(tail.a_after.is_empty());
    assert_eq!(tail.b_after.len(), 1);

    let short = diff(Variant::Short).unwrap();
    assert_eq!((short.line, short.checkpoint), (17, Some((1, 10))));
    assert_eq!((short.a[0], short.b[0]), (b'C', b'Z'));
}

#[test]
fn full_diff_reports_the_malformed_side() {
    let good = build(Mode::Full, Variant::Base);
    let mut bad = good.clone();
    let end = bad.len();
    bad.truncate(end - 2);
    bad.extend_from_slice(if good[end - 2] == b'0' {
        b"1\n"
    } else {
        b"0\n"
    });
    let mut a = TraceReader::new(&good[..]).unwrap();
    let mut b = TraceReader::new(&bad[..]).unwrap();
    let error = diff_full(&mut a, &mut b, 3).unwrap_err();
    assert_eq!(error.side, peersim_trace::Side::B);
    assert!(error
        .error
        .to_string()
        .contains("line 22: Z sha256 does not match"));
}
