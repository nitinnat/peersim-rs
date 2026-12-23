//! Checks every module against vectors recorded from PeerSim 1.0.5 on JDK 21
//! (`oracle/vectors/peersim-kernel/generate.sh`).

use peersim_kernel::list_parser::{parse_list, ListError, ListItem, Number};
use peersim_kernel::*;

fn data(name: &str) -> String {
    let path = format!(
        "{}/../../oracle/vectors/peersim-kernel/data/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}

/// Mirror of `SM.java`.
struct SplitMix {
    s: u64,
    draws: u64,
}

impl SplitMix {
    fn new(seed: u64) -> Self {
        SplitMix { s: seed, draws: 0 }
    }

    fn next(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

impl RandomSource for SplitMix {
    fn next_int(&mut self, bound: i32) -> i32 {
        self.draws += 1;
        self.below(bound as u64) as i32
    }

    fn next_double(&mut self) -> f64 {
        self.draws += 1;
        self.unit()
    }
}

/// Returns a recorded draw and checks the bound it is asked with.
struct Scripted {
    bound: i32,
    value: i32,
    draws: u32,
}

impl RandomSource for Scripted {
    fn next_int(&mut self, bound: i32) -> i32 {
        assert_eq!(bound, self.bound);
        self.draws += 1;
        self.value
    }

    fn next_double(&mut self) -> f64 {
        unreachable!()
    }
}

fn num<T: std::str::FromStr>(s: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    s.parse().unwrap()
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap()
}

fn same_double(actual: f64, expected: f64) -> bool {
    actual.to_bits() == expected.to_bits() || (actual.is_nan() && expected.is_nan())
}

#[track_caller]
fn assert_bits(actual: f64, expected_hex: &str, what: &str) {
    let expected = f64::from_bits(hex(expected_hex));
    assert!(
        same_double(actual, expected),
        "{what}: got {actual:e} ({:x}), want {expected:e} ({expected_hex})",
        actual.to_bits()
    );
}

/// Whether `text` is what Java prints for `value` (`Double.toString` round-trips).
fn java_double_text_matches(text: &str, value: f64) -> bool {
    match text {
        "NaN" => value.is_nan(),
        "Infinity" => value == f64::INFINITY,
        "-Infinity" => value == f64::NEG_INFINITY,
        _ => text.contains('.') && text.parse::<f64>().unwrap().to_bits() == value.to_bits(),
    }
}

#[test]
fn heap_explicit() {
    let mut heap: Option<Heap<u32>> = None;
    let (mut checked, mut pops) = (0, 0);
    for line in data("heap_explicit.txt").lines() {
        let t: Vec<&str> = line.splitn(5, ' ').collect();
        let h = heap.as_mut();
        match t[0] {
            "E" => {
                let err = Heap::<u32>::new(num(t[1]), num(t[2])).unwrap_err();
                assert_eq!(err, HeapError::IllegalPbits(num(t[1])));
                assert!(line.ends_with(&format!(".pbits\": {err}")), "{line}");
            }
            "D" => {
                let d = Heap::<u32>::default();
                assert_eq!((d.max_time(), d.max_priority()), (num(t[1]), num(t[2])));
            }
            "H" => heap = Some(Heap::new(num(t[1]), num(t[2])).unwrap()),
            "m" => {
                let h = h.unwrap();
                assert_eq!((h.max_time(), h.max_priority()), (num(t[1]), num(t[2])));
            }
            "a" => h
                .unwrap()
                .add_with_priority(num(t[1]), num(t[3]), num(t[2]))
                .unwrap(),
            "x" => {
                let err = h
                    .unwrap()
                    .add_with_priority(num(t[1]), num(t[3]), num(t[2]))
                    .unwrap_err();
                assert_eq!(err.to_string(), t[4]);
            }
            "A" | "X" => {
                let mut rng = Scripted {
                    bound: num(t[3]),
                    value: 0,
                    draws: 0,
                };
                let res = if t[0] == "A" {
                    rng.value = num(t[4]);
                    h.unwrap().add(num(t[1]), num(t[2]), &mut rng)
                } else {
                    let (value, message) = t[4].split_once(' ').unwrap();
                    rng.value = num(value);
                    let err = h.unwrap().add(num(t[1]), num(t[2]), &mut rng).unwrap_err();
                    assert_eq!(err.to_string(), message);
                    Ok(())
                };
                res.unwrap();
                assert_eq!(rng.draws, 1);
            }
            "r" => {
                let expected = (t[1] != "-").then(|| (num(t[1]), num(t[2])));
                assert_eq!(h.unwrap().remove_first(), expected, "pop {pops}");
                pops += 1;
            }
            "s" => assert_eq!(h.unwrap().size(), num::<usize>(t[1])),
            _ => panic!("{line}"),
        }
        checked += 1;
    }
    assert!(pops > 15000);
    println!("heap_explicit: {checked} operations, {pops} pops");
}

#[test]
fn heap_generated() {
    let mut total = 0u64;
    for line in data("heap_generated.txt").lines() {
        let t: Vec<&str> = line.split(' ').collect();
        let (seed, pbits, size, ops): (u64, i32, usize, usize) =
            (num(t[1]), num(t[2]), num(t[3]), num(t[4]));
        let (time_range, prio_range): (u64, u64) = (num(t[5]), num(t[6]));
        let mut h: Heap<u32> = Heap::new(pbits, size).unwrap();
        let mut sm = SplitMix::new(seed);
        let (mut now, mut d, mut pops, mut max_size) = (0i64, FNV0, 0u64, 0);
        let phase_len = ops / 9 + 1;
        for i in 0..ops {
            let pct = [70, 30, 50][(i / phase_len) % 3];
            if sm.below(100) < pct {
                let time = now + sm.below(time_range) as i64;
                let prio = if sm.below(8) == 0 {
                    sm.below(4)
                } else {
                    sm.below(prio_range)
                };
                h.add_with_priority(time, i as u32, prio as i64).unwrap();
                max_size = max_size.max(h.size());
            } else {
                match h.remove_first() {
                    None => d = mix(d, u64::MAX),
                    Some((time, id)) => {
                        d = mix(mix(d, time as u64), u64::from(id));
                        now = time;
                        pops += 1;
                    }
                }
            }
        }
        while let Some((time, id)) = h.remove_first() {
            d = mix(mix(d, time as u64), u64::from(id));
            pops += 1;
        }
        assert_eq!(
            (d, pops, max_size),
            (hex(t[7]), num(t[8]), num(t[9])),
            "{line}"
        );
        total += pops;
    }
    println!("heap_generated: {total} pops in digests");
}

#[test]
fn scheduler() {
    let text = data("scheduler.txt");
    let mut lines = text.lines();
    let times: Vec<i64> = lines.next().unwrap().split(' ').skip(1).map(num).collect();
    let opt = |s: &str| (s != "-").then(|| num::<i64>(s));
    let (mut ok, mut err) = (0, 0);
    for line in lines {
        let t: Vec<&str> = line.splitn(10, ' ').collect();
        let params = SchedulerParams {
            at: opt(t[1]),
            step: opt(t[2]),
            from: opt(t[3]),
            until: opt(t[4]),
            fin: t[5] == "1",
        };
        let result = Scheduler::new(params, t[6] == "1");
        if t[7] == "ERR" {
            let e = result.expect_err(line);
            match t[8] {
                "illegal" => assert_eq!(format!("Parameter \"{}\": {e}", t[0]), t[9], "{line}"),
                _ => {
                    assert_eq!(e, SchedulerError::MissingStep, "{line}");
                    assert!(t[9].starts_with(&format!("Parameter \"{}.step\" not found", t[0])));
                }
            }
            err += 1;
            continue;
        }
        let mut s = result.expect(line);
        let f: Vec<&str> = t[9].split(' ').collect();
        assert_eq!(
            (s.step, s.from, s.until, s.fin),
            (num(t[8]), num(f[0]), num(f[1]), f[2] == "1"),
            "{line}"
        );
        let active: String = times
            .iter()
            .map(|&x| if s.active(x) { '1' } else { '0' })
            .collect();
        assert_eq!(active, f[3], "{line}");
        let nexts: Vec<String> = (0..10).map(|_| s.get_next().to_string()).collect();
        assert_eq!(nexts.join(","), f[4], "{line}");
        ok += 1;
    }
    println!(
        "scheduler: {ok} valid and {err} invalid parameter sets, {} times each",
        times.len()
    );
}

#[test]
fn clock() {
    let mut clock = Clock::new();
    let mut checked = 0;
    for line in data("time.txt").lines() {
        let t: Vec<&str> = line.splitn(3, ' ').collect();
        match t[0] {
            "N" => {
                let mut fresh = Clock::new();
                fresh.set_time(num(t[1]));
                assert_eq!(fresh.int_time(), num::<i32>(t[2]), "{line}");
                assert_eq!(fresh.end_time(), -1);
            }
            "B" => assert_eq!(
                Clock::new()
                    .set_end_time(num(t[1]), true)
                    .unwrap_err()
                    .to_string(),
                t[2]
            ),
            "S" => {
                let (shift, end) = t[2].split_once(' ').unwrap();
                clock = Clock::new();
                clock.set_end_time(num(t[1]), true).unwrap();
                assert_eq!(
                    (end_time_shift(num(t[1]), true), clock.end_time()),
                    (num(shift), num(end)),
                    "{line}"
                );
            }
            "I" => {
                clock.set_time(num(t[1]));
                assert_eq!(
                    (clock.time(), clock.int_time()),
                    (num(t[1]), num(t[2])),
                    "{line}"
                );
            }
            "O" => {
                let message = line.split_once(' ').unwrap().1;
                assert_eq!(clock.set_end_time(5, true).unwrap_err().to_string(), message);
                assert_eq!(clock.set_end_time(-5, true).unwrap_err().to_string(), message);
            }
            _ => panic!("{line}"),
        }
        checked += 1;
    }
    println!("clock: {checked} lines");
}

enum Iter {
    None,
    Rand(RandPermutation),
    Weighted(WeightedRandPerm),
    Linear(LinearIterator),
}

impl Iter {
    fn as_dyn(&mut self) -> &mut dyn IndexIterator {
        match self {
            Iter::Rand(x) => x,
            Iter::Weighted(x) => x,
            Iter::Linear(x) => x,
            Iter::None => unreachable!(),
        }
    }
}

fn list(values: impl Iterator<Item = usize>) -> String {
    values.map(|v| v.to_string()).collect::<Vec<_>>().join(",")
}

#[test]
fn permutations() {
    let mut it = Iter::None;
    let mut rng = SplitMix::new(0);
    let (mut checked, mut objects) = (0, 0);
    for line in data("perm.txt").lines() {
        let t: Vec<&str> = line.splitn(4, ' ').collect();
        match t[0] {
            "RP" | "RPK" | "WP" | "LI" | "WPE" => objects += 1,
            _ => {}
        }
        match t[0] {
            "RP" => {
                rng = SplitMix::new(num(t[1]));
                it = Iter::Rand(RandPermutation::new());
            }
            "RPK" => {
                rng = SplitMix::new(num(t[1]));
                let k = num(t[2]);
                let rp = RandPermutation::with_permutation(k, &mut rng);
                assert_eq!(list((0..k).map(|i| rp.get(i).unwrap())), t[3], "{line}");
                it = Iter::Rand(rp);
            }
            "WP" | "WPE" => {
                let field = if t[0] == "WP" { t[2] } else { t[1] };
                let weights: Vec<f64> = field
                    .split(',')
                    .filter(|w| *w != "-")
                    .map(|w| f64::from_bits(hex(w)))
                    .collect();
                let result = WeightedRandPerm::new(&weights);
                if t[0] == "WP" {
                    rng = SplitMix::new(num(t[1]));
                    it = Iter::Weighted(result.unwrap());
                } else {
                    let err = result.unwrap_err();
                    assert!(matches!(err, WeightedError::NonPositiveWeight { .. }));
                    assert!(line.contains(&format!(" {err}=")), "{line}: {err}");
                }
            }
            "LI" => it = Iter::Linear(LinearIterator::new(t[1] == "1")),
            "p" => {
                let Iter::Rand(rp) = &mut it else { panic!() };
                let k = num(t[1]);
                rp.set_permutation(k, &mut rng);
                let expected = if k == 0 { "" } else { t[2] };
                assert_eq!(list((0..k).map(|i| rp.get(i).unwrap())), expected, "{line}");
                assert_eq!(rp.get(k), None);
            }
            "t" => {
                let k = num(t[1]);
                match (&mut it, t.get(2)) {
                    (Iter::Weighted(wp), Some(&"!")) => {
                        assert_eq!(wp.try_reset(k).unwrap_err().to_string(), t[3], "{line}");
                    }
                    (Iter::Weighted(wp), Some(_)) => {
                        assert_eq!(wp.try_reset(k), Err(WeightedError::ZeroK))
                    }
                    (it, None) => it.as_dyn().reset(k),
                    _ => panic!("{line}"),
                }
            }
            "n" => {
                let expected = (t[1] != "!").then(|| num(t[1]));
                assert_eq!(it.as_dyn().next(&mut rng), expected, "{line}");
            }
            "h" => assert_eq!(it.as_dyn().has_next(), t[1] == "1", "{line}"),
            "g" => {
                let Iter::Rand(rp) = &it else { panic!() };
                assert_eq!(
                    rp.get(num(t[1])),
                    (t[2] != "!").then(|| num(t[2])),
                    "{line}"
                );
            }
            "d" => assert_eq!(rng.draws, num::<u64>(t[1]), "{line}"),
            _ => panic!("{line}"),
        }
        checked += 1;
    }
    println!("permutations: {checked} lines over {objects} objects");
}

enum Stats {
    Plain(IncrementalStats),
    Moment(MomentStats),
    Median(MedianStats),
}

impl Stats {
    fn base(&self) -> &IncrementalStats {
        match self {
            Stats::Plain(s) => s,
            Stats::Moment(s) => s,
            Stats::Median(s) => s,
        }
    }
}

#[test]
fn stats() {
    let mut s = Stats::Plain(IncrementalStats::with_compat(true));
    let mut checked = 0;
    for line in data("stats.txt").lines() {
        let t: Vec<&str> = line.split(' ').collect();
        match t[0] {
            "IS" => s = Stats::Plain(IncrementalStats::with_compat(true)),
            "MS" => s = Stats::Moment(MomentStats::with_compat(true)),
            "DS" => s = Stats::Median(MedianStats::with_compat(true)),
            "z" => match &mut s {
                Stats::Plain(s) => s.reset(),
                Stats::Moment(s) => s.reset(),
                Stats::Median(s) => s.reset(),
            },
            "a" => {
                let (item, k) = (f64::from_bits(hex(t[1])), num::<i32>(t[2]));
                match &mut s {
                    Stats::Plain(s) if k == 1 => s.add(item),
                    Stats::Moment(s) if k == 1 => s.add(item),
                    Stats::Median(s) if k == 1 => s.add(item),
                    Stats::Plain(s) => s.add_n(item, k),
                    Stats::Moment(s) => s.add_n(item, k),
                    Stats::Median(s) => s.add_n(item, k),
                }
            }
            "g" => {
                let b = s.base();
                assert_bits(b.min(), t[1], "min");
                assert_bits(b.max(), t[2], "max");
                assert_eq!(b.n(), num::<i64>(t[3]));
                assert_bits(b.sum(), t[4], "sum");
                assert_bits(b.sqr_sum(), t[5], "sqrsum");
                assert_bits(b.average(), t[6], "average");
                assert_bits(b.var(), t[7], "var");
                assert_bits(b.std(), t[8], "std");
                assert_eq!((b.min_count(), b.max_count()), (num(t[9]), num(t[10])));
            }
            "k" => {
                let Stats::Moment(m) = &s else { panic!() };
                assert_bits(m.skewness(), t[1], "skewness");
                assert_bits(m.kurtosis(), t[2], "kurtosis");
            }
            "q" => {
                let Stats::Median(m) = &mut s else { panic!() };
                match m.median() {
                    None => assert_eq!(t[1], "!"),
                    Some(median) => assert_bits(median, t[1], "median"),
                }
            }
            "s" => {
                let fields = match &s {
                    Stats::Plain(s) => s.to_fields().to_vec(),
                    Stats::Moment(s) => s.to_fields().to_vec(),
                    Stats::Median(s) => s.to_fields().to_vec(),
                };
                assert_eq!(fields.len(), t.len() - 1, "{line}");
                for (field, text) in fields.iter().zip(&t[1..]) {
                    let ok = match *field {
                        StatField::Int(i) => i.to_string() == *text,
                        StatField::Double(d) => java_double_text_matches(text, d),
                    };
                    assert!(ok, "{line}: {field:?} vs {text}");
                }
            }
            _ => panic!("{line}"),
        }
        checked += 1;
    }
    println!("stats: {checked} lines");
}

#[test]
fn stats_outside_compatibility_mode() {
    let stats = |compat, items: &[(f64, i32)]| {
        let mut stats = IncrementalStats::with_compat(compat);
        for &(item, k) in items {
            stats.add_n(item, k);
        }
        stats
    };

    let many = [(1.0, i32::MAX), (2.0, i32::MAX), (2.0, 3)];
    let fixed = stats(false, &many);
    assert_eq!((fixed.n(), fixed.min_count(), fixed.max_count()), (4294967297, 2147483647, 2147483650));
    assert!((fixed.average() - 1.5).abs() < 1e-9 && (fixed.var() - 0.25).abs() < 1e-9);
    let compat = stats(true, &many);
    assert_eq!((compat.n(), compat.min_count(), compat.max_count()), (1, 2147483647, -2147483646));

    let close = [(1.7e9, 1), (1.7e9 + 1.0, 2), (1.7e9 + 2.0, 1)];
    assert!((stats(false, &close).var() - 2.0 / 3.0).abs() < 1e-6);
    assert!((stats(true, &close).var() - 2.0 / 3.0).abs() > 0.1);

    let adjacent = [(1e9, 1), (1e9 + 1e-7, 1)];
    assert_eq!(stats(false, &adjacent).var(), 2f64.powi(-47));
    assert_eq!(stats(false, &[adjacent[1], adjacent[0]]).var(), 2f64.powi(-47));

    for accurate in [
        &[][..],
        &[(10.0, 1), (0.0, -1), (2.0, 2)],
        &[(3.5, 1)],
        &[(0.1, 3), (7.3, 1), (-2.9, 2)],
        &[(1.0, 1), (f64::INFINITY, 1), (2.0, 1)],
        &[(1.0, 0), (2.0, 1), (5.0, 1)],
    ] {
        let (fixed, compat) = (stats(false, accurate), stats(true, accurate));
        assert_eq!(format!("{:?}", fixed.to_fields()), format!("{:?}", compat.to_fields()));
    }

    let mut reset = fixed;
    reset.reset();
    assert_eq!(reset, IncrementalStats::new());
}

fn pow2(e: i64) -> f64 {
    f64::from_bits(((1023 + e) as u64) << 52)
}

/// Mirror of `PowGen.sample`.
fn pow_sample(sm: &mut SplitMix, mode: u32) -> (f64, f64) {
    match mode {
        0 => (f64::from_bits(sm.next()), f64::from_bits(sm.next())),
        1 => (
            (sm.unit() * 2.0 - 1.0) * pow2(sm.below(80) as i64 - 40),
            3.0 + sm.below(2) as f64,
        ),
        2 => (0.5 + sm.unit() * 1.5, (sm.unit() * 2.0 - 1.0) * 2000.0),
        3 => (
            1.0 + (sm.unit() - 0.5) * pow2(-20),
            (sm.unit() * 2.0 - 1.0) * pow2(31 + sm.below(12) as i64),
        ),
        4 => (
            f64::from_bits(sm.next() & 0x000f_ffff_ffff_ffff),
            (sm.unit() * 2.0 - 1.0) * 3.0,
        ),
        5 => (
            1.9 + sm.unit() * 0.2,
            (1000.0 + sm.unit() * 100.0) * if sm.below(2) == 0 { 1.0 } else { -1.0 },
        ),
        6 => (-(sm.unit() * 10.0), sm.below(41) as f64 / 2.0 - 10.0),
        _ => (
            f64::from_bits(sm.next()),
            [0.5, 2.0, 1.0, -1.0, 3.0, 4.0, -0.5, pow2(40)][sm.below(8) as usize],
        ),
    }
}

fn canonical(d: f64) -> u64 {
    if d.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        d.to_bits()
    }
}

#[test]
fn pow() {
    let (mut explicit, mut digested) = (0, 0u64);
    for line in data("pow.txt").lines() {
        let t: Vec<&str> = line.split(' ').collect();
        match t[0] {
            "p" => {
                let (x, y) = (f64::from_bits(hex(t[1])), f64::from_bits(hex(t[2])));
                let r = jmath::pow(x, y);
                assert_eq!(
                    canonical(r),
                    hex(t[3]),
                    "pow({x:e}, {y:e}) = {r:e}, want {:e}",
                    f64::from_bits(hex(t[3]))
                );
                explicit += 1;
            }
            "G" => {
                let mut sm = SplitMix::new(num(t[1]));
                let count: u64 = num(t[3]);
                let mut d = FNV0;
                for _ in 0..count {
                    let (x, y) = pow_sample(&mut sm, num(t[2]));
                    d = mix(d, canonical(jmath::pow(x, y)));
                }
                assert_eq!(d, hex(t[4]), "{line}");
                digested += count;
            }
            "#" => {}
            _ => panic!("{line}"),
        }
    }
    println!("pow: {explicit} explicit, {digested} in digests");
}

#[test]
fn freq() {
    let mut f = [IncrementalFreq::default(), IncrementalFreq::default()];
    let mut checked = 0;
    for line in data("freq.txt").lines() {
        let t: Vec<&str> = line.split('\t').collect();
        match t[0] {
            "F" => {
                f[num::<usize>(t[1])] = t.get(2).map_or_else(IncrementalFreq::default, |max| {
                    IncrementalFreq::new(num(max))
                })
            }
            "a" => {
                let (i, k) = (num(t[2]), num(t[3]));
                if k == 1 {
                    f[num::<usize>(t[1])].add(i)
                } else {
                    f[num::<usize>(t[1])].add_n(i, k)
                }
            }
            "z" => f[num::<usize>(t[1])].reset(),
            "m" => {
                let s: usize = num(t[1]);
                let other = f[1 - s].clone();
                assert_eq!(
                    f[s].remove(&other, t[2] == "1").is_ok(),
                    t[3] == "ok",
                    "{line}"
                );
            }
            "c" => {
                let s: usize = num(t[1]);
                f[s] = f[1 - s].clone();
            }
            "e" => assert_eq!(
                (f[0] == f[1], f[1] == f[0]),
                (t[1] == "1", t[1] == "1"),
                "{line}"
            ),
            "d" => {
                let x = &f[num::<usize>(t[1])];
                assert_eq!((x.n(), x.hash_code()), (num(t[2]), num(t[3])), "{line}");
                assert_eq!(x.to_string(), t[4], "{line}");
                assert_eq!(x.to_arithmetic_expression(), t[5], "{line}");
                assert_eq!(
                    x.all()
                        .map(|(i, c)| format!("{i} {c};"))
                        .collect::<String>(),
                    t[6],
                    "{line}"
                );
                assert_eq!(
                    x.nonzero()
                        .map(|(i, c)| format!("{i} {c};"))
                        .collect::<String>(),
                    t[7],
                    "{line}"
                );
                let probes = [-1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 20, 31, 1000];
                assert_eq!(
                    probes
                        .iter()
                        .map(|&i| format!("{},", x.freq(i)))
                        .collect::<String>(),
                    t[8],
                    "{line}"
                );
            }
            _ => panic!("{line}"),
        }
        checked += 1;
    }
    println!("freq: {checked} lines");
}

#[test]
fn list_parser() {
    let eval = |s: &str| {
        s.parse()
            .map(Number::Int)
            .or_else(|_| s.parse().map(Number::Double))
            .map_err(|_| s.to_owned())
    };
    let mut checked = 0;
    for line in data("listparser.txt").lines() {
        let t: Vec<&str> = line.split('\t').collect();
        let result = parse_list(t[0], true, eval);
        if t[1] == "ERR" {
            match (result.expect_err(line), t[2]) {
                (ListError::Format(_), "IllegalArgumentException")
                | (ListError::Eval(_), "NullPointerException")
                | (ListError::TooLong, "OutOfMemoryError") => {}
                (e, _) => panic!("{line}: {e:?}"),
            }
        } else {
            let items = result.expect(line);
            assert_eq!(items.len(), num::<usize>(t[2]), "{line}");
            for (item, text) in items.iter().zip(&t[3..]) {
                let ok = match item {
                    ListItem::Literal(s) => s == text,
                    ListItem::Long(i) => i.to_string() == *text,
                    ListItem::Double(d) => java_double_text_matches(text, *d),
                };
                assert!(ok, "{line}: {item:?} vs {text}");
            }
        }
        checked += 1;
    }
    let err = parse_list("1:2:3", true, eval).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Element 1:2:3should be formatted as <start>:<stop> or <value>"
    );
    println!("list_parser: {checked} inputs");
}

#[test]
fn fixed_int_time_never_wraps() {
    for end in [i32::MAX as i64, 1 << 31, (1 << 32) - 1, 1 << 32, 1 << 40, i64::MAX] {
        let int_time = |compat| {
            let mut clock = Clock::new();
            clock.set_end_time(end, compat).unwrap();
            clock.set_time(end);
            clock.int_time()
        };
        assert!(int_time(false) >= 1 << 30, "{end}");
        assert_eq!(int_time(true) == int_time(false), end <= i32::MAX as i64, "{end}");
    }
}

#[test]
fn fixed_range_stops_before_a_fractional_end() {
    let list = |compat| {
        parse_list("-3:-1.5", compat, |s| {
            s.parse().map(Number::Int).or_else(|_| s.parse().map(Number::Double))
        })
        .unwrap()
        .len()
    };
    assert_eq!((list(false), list(true)), (2, 3));
}
