//! Cost of one `next_int_bound` draw: untraced, with a counting observer, and with an
//! observer that formats the trace's `R <bits> <value>` record into a buffer.

use peersim_javarand::{JavaRandom, Observer, RandomSource};
use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

const DRAWS: u32 = 50_000_000;

struct Counter(u64);

impl Observer for Counter {
    fn next(&mut self, _bits: u32, _value: i32) {
        self.0 += 1;
    }
}

struct Records(Vec<u8>);

impl Observer for Records {
    fn next(&mut self, bits: u32, value: i32) {
        if self.0.len() > 1 << 16 {
            self.0.clear();
        }
        writeln!(self.0, "R {bits} {value}").unwrap();
    }
}

fn bench(name: &str, bound: i32, rng: &mut dyn FnMut(i32) -> i32) {
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        let mut sum = 0i64;
        for _ in 0..DRAWS {
            sum += rng(black_box(bound)) as i64;
        }
        black_box(sum);
        best = best.min(start.elapsed().as_nanos() as f64 / DRAWS as f64);
    }
    println!("{name:<28} bound {bound:<11} {best:6.2} ns/draw");
}

fn main() {
    for bound in [1000, 1 << 10, 1_500_000_000] {
        let mut plain = JavaRandom::new(42);
        bench("untraced", bound, &mut |n| plain.next_int_bound(n));
        let mut boxed: Box<dyn RandomSource> = black_box(Box::new(JavaRandom::new(42)));
        bench("untraced, dyn RandomSource", bound, &mut |n| boxed.next_int_bound(n));
        let mut counted = JavaRandom::with_observer(42, Counter(0));
        bench("counting observer", bound, &mut |n| counted.next_int_bound(n));
        let mut traced = JavaRandom::with_observer(42, Records(Vec::new()));
        bench("observer formatting R lines", bound, &mut |n| traced.next_int_bound(n));
    }
}
