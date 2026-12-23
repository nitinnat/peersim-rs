//! Checks every vector generated from the JDK by oracle/vectors/peersim-javafmt/GenVectors.java.

use peersim_javafmt::{double_to_string, float_to_string, parse_double, JavaDouble, JavaFloat};
use std::fs;

fn vectors(name: &str) -> String {
    let path = format!("{}/../../oracle/vectors/peersim-javafmt/{name}", env!("CARGO_MANIFEST_DIR"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

const FNV_OFFSET: u64 = 0xcbf29ce484222325;

fn fnv(mut h: u64, s: &str) -> u64 {
    for b in s.bytes().chain([b'\n']) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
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

fn pow10(n: u64) -> u64 {
    10u64.pow(n as u32)
}

fn double_input(category: &str, x: u64) -> f64 {
    match category {
        "bits" => f64::from_bits(x),
        "unit" => (x >> 11) as f64 / (1u64 << 53) as f64,
        "mid" => f64::from_bits((983 + (x >> 52) % 101) << 52 | x & 0xfffffffffffff),
        "int" => (x as i64 >> (x & 63)) as f64,
        "dec" => ((x >> 8) % pow10(1 + (x & 15))) as f64 / pow10(x >> 4 & 15) as f64,
        other => panic!("unknown category {other}"),
    }
}

fn float_input(category: &str, x: u64) -> f32 {
    match category {
        "bits" => f32::from_bits(x as u32),
        "unit" => (x >> 40) as f32 / (1 << 24) as f32,
        "mid" => f32::from_bits(((97 + (x >> 32) % 61) << 23 | x & 0x7fffff) as u32),
        "int" => (((x as i64 >> 32) as i32) >> (x & 31)) as f32,
        "dec" => ((x >> 8) % pow10(1 + (x & 7))) as f32 / pow10(x >> 4 & 7) as f32,
        other => panic!("unknown category {other}"),
    }
}

/// Returns the number of values formatted.
fn check_digests(name: &str, format: fn(&str, u64) -> String) -> u64 {
    let text = vectors(name);
    let lines: Vec<&str> = text.lines().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        let workers: Vec<_> = lines
            .chunks(lines.len().div_ceil(threads))
            .map(|chunk| {
                scope.spawn(move || {
                    let mut total = 0;
                    for line in chunk {
                        let f: Vec<&str> = line.split(' ').collect();
                        let mut sm = SplitMix(f[1].parse().unwrap());
                        let count: u64 = f[2].parse().unwrap();
                        let mut h = FNV_OFFSET;
                        for _ in 0..count {
                            h = fnv(h, &format(f[0], sm.next()));
                        }
                        assert_eq!(format!("{h:x}"), f[3], "{name}: {line}");
                        total += count;
                    }
                    total
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).sum()
    })
}

fn format_double(category: &str, x: u64) -> String {
    double_to_string(double_input(category, x))
}

fn format_float(category: &str, x: u64) -> String {
    float_to_string(float_input(category, x))
}

#[test]
fn double_special() {
    let text = vectors("double_special.txt");
    for line in text.lines() {
        let (bits, want) = line.split_once(' ').unwrap();
        let v = f64::from_bits(u64::from_str_radix(bits, 16).unwrap());
        assert_eq!(double_to_string(v), want, "{line}");
        assert_eq!(format!("{}", JavaDouble(v)), want, "{line}");
        // Java reads back what it printed, so the parser must too.
        if !v.is_nan() {
            assert_eq!(parse_double(want).unwrap().to_bits(), v.to_bits(), "{line}");
        }
    }
    println!("double_special.txt: {} values", text.lines().count());
}

#[test]
fn float_special() {
    let text = vectors("float_special.txt");
    for line in text.lines() {
        let (bits, want) = line.split_once(' ').unwrap();
        let v = f32::from_bits(u32::from_str_radix(bits, 16).unwrap());
        assert_eq!(float_to_string(v), want, "{line}");
        assert_eq!(format!("{}", JavaFloat(v)), want, "{line}");
    }
    println!("float_special.txt: {} values", text.lines().count());
}

#[test]
fn double_random() {
    println!("double_random.txt: {} values", check_digests("double_random.txt", format_double));
}

#[test]
fn float_random() {
    println!("float_random.txt: {} values", check_digests("float_random.txt", format_float));
}

/// 500 million doubles. Run with `cargo test --release -p peersim-javafmt -- --ignored`.
#[test]
#[ignore]
fn double_bulk() {
    println!("double_bulk.txt: {} values", check_digests("double_bulk.txt", format_double));
}

/// Every one of the 2^32 floats. Run with `cargo test --release -p peersim-javafmt -- --ignored`.
#[test]
#[ignore]
fn float_exhaustive() {
    let text = vectors("float_exhaustive.txt");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 256);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for chunk in lines.chunks(lines.len().div_ceil(threads)) {
            scope.spawn(move || {
                for line in chunk {
                    let (top, want) = line.split_once(' ').unwrap();
                    let top = u32::from_str_radix(top, 16).unwrap();
                    let mut h = FNV_OFFSET;
                    for low in 0..1 << 24 {
                        h = fnv(h, &float_to_string(f32::from_bits(top << 24 | low)));
                    }
                    assert_eq!(format!("{h:x}"), want, "floats with top byte {top:02x}");
                }
            });
        }
    });
    println!("float_exhaustive.txt: {} values", 1u64 << 32);
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\u") {
        out.push_str(&rest[..i]);
        out.push(char::from_u32(u32::from_str_radix(&rest[i + 2..i + 6], 16).unwrap()).unwrap());
        rest = &rest[i + 6..];
    }
    out + rest
}

#[test]
fn parse() {
    let text = vectors("parse.txt");
    let (mut accepted, mut rejected) = (0, 0);
    for line in text.lines() {
        let (want, input) = line.split_once(' ').unwrap();
        let got = match parse_double(&unescape(input)) {
            Ok(v) if v.is_nan() => "7ff8000000000000".to_string(),
            Ok(v) => format!("{:016x}", v.to_bits()),
            Err(_) => "ERR".to_string(),
        };
        assert_eq!(got, want, "{line}");
        if want == "ERR" { rejected += 1 } else { accepted += 1 }
    }
    println!("parse.txt: {accepted} accepted, {rejected} rejected");
}

/// How `str::parse::<f64>` differs from `Double.parseDouble`, so callers know not to use it.
#[test]
fn rust_parser_differs_from_java() {
    let text = vectors("parse.txt");
    let (mut rust_only, mut java_only, mut different_value) = (0, 0, 0);
    for line in text.lines() {
        let (want, input) = line.split_once(' ').unwrap();
        let input = unescape(input);
        match (input.parse::<f64>(), want) {
            (Ok(_), "ERR") => rust_only += 1,
            (Err(_), "ERR") => {}
            (Err(_), _) => java_only += 1,
            (Ok(v), _) if !v.is_nan() && format!("{:016x}", v.to_bits()) != want => different_value += 1,
            _ => {}
        }
    }
    println!("str::parse vs Java over parse.txt: {rust_only} accepted only by Rust, {java_only} only by Java, {different_value} with a different value");
    assert_eq!(different_value, 0);
    assert!(rust_only > 0 && java_only > 0);
}
