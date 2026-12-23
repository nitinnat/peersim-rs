//! Replays the vectors generated from the JDK and PeerSim by oracle/vectors/peersim-javarand/GenVectors.java.

use peersim_javarand::{fdlibm, JavaRandom, Observer, RandomSource};
use std::fs;

fn vectors(name: &str) -> String {
    let path = format!("{}/../../oracle/vectors/peersim-javarand/{name}", env!("CARGO_MANIFEST_DIR"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

const FNV_OFFSET: u64 = 0xcbf29ce484222325;

fn fnv(mut h: u64, v: i64) -> u64 {
    for b in v.to_le_bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

fn canon(d: f64) -> i64 {
    if d.is_nan() { 0x7ff8000000000000 } else { d.to_bits() as i64 }
}

fn double(hex: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(hex, 16).unwrap())
}

#[derive(Default)]
struct Recorder {
    calls: Vec<(u32, i32)>,
    seeds: Vec<i64>,
}

impl Observer for Recorder {
    fn next(&mut self, bits: u32, value: i32) {
        self.calls.push((bits, value));
    }

    fn set_seed(&mut self, seed: i64) {
        self.seeds.push(seed);
    }
}

/// Returns the number of records checked.
fn replay(name: &str) -> usize {
    let text = vectors(name);
    let mut rng = JavaRandom::with_observer(0, Recorder::default());
    let mut plain = JavaRandom::new(0);
    let mut expected_calls = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let at = format!("{name}:{}: {line}", index + 1);
        let fields: Vec<&str> = line.split(' ').collect();
        let int = |i: usize| fields[i].parse::<i64>().unwrap();
        if fields[0] == "r" {
            expected_calls.push((int(1) as u32, int(2) as i32));
            continue;
        }
        if fields[0] == "S" {
            rng = JavaRandom::with_observer(int(1), Recorder::default());
            plain = JavaRandom::new(int(1));
            continue;
        }
        // The untraced generator makes every draw too and must agree with the traced one.
        let (got, got_plain) = match fields[0] {
            "s" => {
                rng.set_seed(int(1));
                plain.set_seed(int(1));
                assert_eq!(rng.observer_mut().seeds.pop(), Some(int(1)), "{at}");
                continue;
            }
            "n" => (rng.next(int(1) as u32) as i64, plain.next(int(1) as u32) as i64),
            "i" => (rng.next_int() as i64, plain.next_int() as i64),
            "b" => (rng.next_int_bound(int(1) as i32) as i64, plain.next_int_bound(int(1) as i32) as i64),
            "l" => (rng.next_long(), plain.next_long()),
            "L" => (rng.next_long_bound(int(1)), plain.next_long_bound(int(1))),
            "z" => (rng.next_boolean() as i64, plain.next_boolean() as i64),
            "f" => (rng.next_float().to_bits() as i64, plain.next_float().to_bits() as i64),
            "d" => (canon(rng.next_double()), canon(plain.next_double())),
            "g" => (canon(rng.next_gaussian()), canon(plain.next_gaussian())),
            "p" => (rng.next_poisson(double(fields[1])) as i64, plain.next_poisson(double(fields[1])) as i64),
            "q" => (rng.last_seed(), plain.last_seed()),
            other => panic!("unknown record {other} at {at}"),
        };
        let want = match fields[0] {
            "f" | "d" | "g" => u64::from_str_radix(fields[1], 16).unwrap() as i64,
            _ => int(fields.len() - 1),
        };
        assert_eq!(got, want, "{at}");
        assert_eq!(got_plain, want, "untraced, {at}");
        assert_eq!(rng.observer().calls, expected_calls, "next() calls, {at}");
        rng.observer_mut().calls.clear();
        expected_calls.clear();
    }
    text.lines().count()
}

#[test]
fn mixed() {
    println!("mixed.txt: {} records", replay("mixed.txt"));
}

#[test]
fn bounds() {
    println!("bounds.txt: {} records", replay("bounds.txt"));
}

#[test]
fn special() {
    println!("special.txt: {} records", replay("special.txt"));
}

struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
}

fn int_bound(arg: u64) -> i32 {
    let a = (arg >> 33) as i32;
    match arg & 3 {
        0 => 1 << (a % 31),
        1 => a % 1000 + 1,
        2 => a.max(1),
        _ => i32::MAX - a % 1000,
    }
}

fn long_bound(arg: u64) -> i64 {
    let a = (arg >> 2) as i64;
    match arg & 3 {
        0 => 1 << (a % 63),
        1 => a % 1000000 + 1,
        2 => a + 1,
        _ => i64::MAX - a % 1000,
    }
}

struct Hasher {
    calls: u64,
    hash: u64,
}

impl Observer for Hasher {
    fn next(&mut self, bits: u32, value: i32) {
        self.calls += 1;
        self.hash = fnv(fnv(self.hash, bits as i64), value as i64);
    }
}

fn step(r: &mut JavaRandom<Hasher>, sm: &mut SplitMix) -> i64 {
    let x = sm.next();
    let arg = sm.next();
    match x >> 60 {
        0 | 1 => r.next_int() as i64,
        2..=4 => r.next_int_bound(int_bound(arg)) as i64,
        5 => r.next_long(),
        6 | 7 => r.next_long_bound(long_bound(arg)),
        8 => r.next_boolean() as i64,
        9 => r.next_float().to_bits() as i64,
        10 | 11 => canon(r.next_double()),
        12 => canon(r.next_gaussian()),
        13 => r.next_poisson((arg >> 11) as f64 / (1u64 << 53) as f64 * 20.0) as i64,
        14 => r.next(1 + ((arg >> 1) % 32) as u32) as i64,
        _ if arg & 63 == 0 => {
            r.set_seed(arg as i64);
            r.last_seed()
        }
        _ => canon(r.next_double()),
    }
}

#[test]
fn digests() {
    let text = vectors("digests.txt");
    let mut draws = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let ops: u64 = f[2].parse().unwrap();
        let mut r = JavaRandom::with_observer(f[0].parse().unwrap(), Hasher { calls: 0, hash: FNV_OFFSET });
        let mut sm = SplitMix(f[1].parse().unwrap());
        let mut h = FNV_OFFSET;
        for _ in 0..ops {
            h = fnv(h, step(&mut r, &mut sm));
        }
        assert_eq!(format!("{h:x}"), f[3], "results, {line}");
        assert_eq!(r.observer().calls.to_string(), f[4], "next() count, {line}");
        assert_eq!(format!("{:x}", r.observer().hash), f[5], "next() calls, {line}");
        draws += ops;
    }
    println!("digests.txt: {} sequences, {draws} draws", text.lines().count());
}

fn log_input(sm: &mut SplitMix) -> f64 {
    let x = sm.next();
    let y = sm.next();
    match x & 3 {
        0 => f64::from_bits(y),
        1 => 1.0 + ((y as i64 >> 11) as f64 / (1u64 << 52) as f64) / (1 << 18) as f64,
        _ => (y >> 11) as f64 / (1u64 << 53) as f64,
    }
}

fn exp_input(sm: &mut SplitMix) -> f64 {
    let x = sm.next();
    let y = sm.next();
    let u = (y >> 11) as f64 / (1u64 << 53) as f64;
    match x & 7 {
        0 => f64::from_bits(y),
        1 => u * 720.0,
        2 => (u - 0.5) * 4.0,
        3 => (u - 0.5) / (1 << 20) as f64,
        _ => -u * 760.0,
    }
}

#[test]
fn math() {
    let text = vectors("math.txt");
    let mut checked = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "log" => {
                assert_eq!(canon(fdlibm::log(double(f[1]))), canon(double(f[2])), "{line}");
                checked += 1;
            }
            "exp" => {
                assert_eq!(canon(fdlibm::exp(double(f[1]))), canon(double(f[2])), "{line}");
                assert_eq!(f[2], f[3], "Math.exp differed from StrictMath.exp when the vectors were generated: {line}");
                checked += 1;
            }
            "logdigest" | "expdigest" => {
                let mut sm = SplitMix(f[1].parse().unwrap());
                let count: u64 = f[2].parse().unwrap();
                let mut h = FNV_OFFSET;
                for _ in 0..count {
                    h = fnv(h, canon(if f[0] == "logdigest" { fdlibm::log(log_input(&mut sm)) } else { fdlibm::exp(exp_input(&mut sm)) }));
                }
                assert_eq!(format!("{h:x}"), f[3], "{line}");
                if f[0] == "expdigest" {
                    assert_eq!(f[3], f[4], "Math.exp differed from StrictMath.exp when the vectors were generated: {line}");
                }
                checked += count;
            }
            other => panic!("unknown record {other}"),
        }
    }
    println!("math.txt: {checked} values");
}

#[test]
#[should_panic(expected = "bound must be positive")]
fn int_bound_must_be_positive() {
    JavaRandom::new(0).next_int_bound(0);
}

#[test]
#[should_panic(expected = "n must be positive")]
fn long_bound_must_be_positive() {
    JavaRandom::new(0).next_long_bound(-5);
}
