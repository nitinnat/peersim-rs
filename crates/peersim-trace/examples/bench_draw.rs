//! Cost of one `draw` record per tracer design and mode:
//! `cargo run --release -p peersim-trace --example bench_draw [draws]`

use peersim_trace::{Mode, NullTracer, TraceWriter, Tracer};
use std::fs::File;
use std::hint::black_box;
use std::io::{self, Write};
use std::time::Instant;

fn next(state: &mut u64) -> i32 {
    *state = state.wrapping_mul(0x5DEECE66D).wrapping_add(0xB) & ((1 << 48) - 1);
    (*state >> 16) as i32
}

#[inline(never)]
fn untraced(n: u64) -> i32 {
    let (mut state, mut sum) = (42, 0i32);
    for _ in 0..n {
        sum = sum.wrapping_add(next(&mut state));
    }
    sum
}

#[inline(never)]
fn generic<T: Tracer>(tracer: &mut T, n: u64) -> i32 {
    let (mut state, mut sum) = (42, 0i32);
    for _ in 0..n {
        let value = next(&mut state);
        tracer.draw(32, value);
        sum = sum.wrapping_add(value);
    }
    sum
}

#[inline(never)]
fn dynamic(tracer: &mut dyn Tracer, n: u64) -> i32 {
    let (mut state, mut sum) = (42, 0i32);
    for _ in 0..n {
        let value = next(&mut state);
        tracer.draw(32, value);
        sum = sum.wrapping_add(value);
    }
    sum
}

#[inline(never)]
fn optional<W: Write>(tracer: &mut Option<TraceWriter<W>>, n: u64) -> i32 {
    let (mut state, mut sum) = (42, 0i32);
    for _ in 0..n {
        let value = next(&mut state);
        if let Some(tracer) = tracer {
            tracer.draw(32, value);
        }
        sum = sum.wrapping_add(value);
    }
    sum
}

fn time(label: &str, n: u64, run: &mut dyn FnMut(u64) -> i32) {
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let start = Instant::now();
        black_box(run(black_box(n)));
        best = best.min(start.elapsed().as_secs_f64());
    }
    println!("{label:<44} {:>7.2} ns/draw", best * 1e9 / n as f64);
}

fn main() {
    let n = std::env::args()
        .nth(1)
        .map_or(50_000_000, |arg| arg.parse().expect("draw count"));
    let writer = |mode| TraceWriter::new(io::sink(), mode);
    println!("{n} draws per run, best of 5");
    time("no tracer (LCG step only)", n, &mut untraced);
    time("disabled: generic NullTracer", n, &mut |n| {
        generic(&mut NullTracer, n)
    });
    time("disabled: dyn NullTracer", n, &mut |n| {
        dynamic(black_box(&mut NullTracer), n)
    });
    time("disabled: Option<TraceWriter> = None", n, &mut |n| {
        optional(black_box(&mut None::<TraceWriter<io::Sink>>), n)
    });
    time("digest: generic TraceWriter", n, &mut |n| {
        generic(&mut writer(Mode::Digest), n)
    });
    time("digest: dyn TraceWriter", n, &mut |n| {
        dynamic(&mut writer(Mode::Digest), n)
    });
    time("digest: Option<TraceWriter> = Some", n, &mut |n| {
        optional(black_box(&mut Some(writer(Mode::Digest))), n)
    });
    time("full to io::sink: generic TraceWriter", n, &mut |n| {
        generic(&mut writer(Mode::Full), n)
    });
    time("full to io::sink: dyn TraceWriter", n, &mut |n| {
        dynamic(&mut writer(Mode::Full), n)
    });
    let path = std::env::temp_dir().join("peersim_trace_bench_draw.trace");
    time("full to a file: generic TraceWriter", n, &mut |n| {
        let mut tracer = TraceWriter::new(File::create(&path).unwrap(), Mode::Full);
        let sum = generic(&mut tracer, n);
        tracer.close().unwrap();
        sum
    });
    let size = std::fs::metadata(&path).unwrap().len();
    std::fs::remove_file(&path).unwrap();
    println!("full trace size: {:.1} bytes/draw", size as f64 / n as f64);
}
