//! `peersim.util.{IncrementalStats, MomentStats, MedianStats}`.
//!
//! The floating-point operations are in the original's order; do not rearrange them.
//!
//! `new` gives statistics without the original's wrapping counters and cancelling variance.
//! `with_compat(true)` keeps both; pass `Properties::compat_1_0_5`.

use std::cmp::Ordering;
use std::ops::Deref;

use crate::jmath::pow;

/// One field of a Java `toString`, to be formatted Java-style and joined by single spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StatField {
    Double(f64),
    Int(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct IncrementalStats {
    min: f64,
    max: f64,
    sum: f64,
    sqrsum: f64,
    n: i64,
    countmin: i64,
    countmax: i64,
    /// The first item, and the sums of the differences from it and of their squares. Close to
    /// the mean, it leaves little to cancel. Not kept in compatibility mode.
    origin: Option<f64>,
    shifted_sum: f64,
    shifted_sqrsum: f64,
    compat_1_0_5: bool,
}

impl Default for IncrementalStats {
    fn default() -> Self {
        Self::with_compat(false)
    }
}

impl IncrementalStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_compat(compat_1_0_5: bool) -> Self {
        IncrementalStats {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            sum: 0.0,
            sqrsum: 0.0,
            n: 0,
            countmin: 0,
            countmax: 0,
            origin: None,
            shifted_sum: 0.0,
            shifted_sqrsum: 0.0,
            compat_1_0_5,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::with_compat(self.compat_1_0_5);
    }

    /// Java counts in `int`.
    fn count(&self, count: i64) -> i64 {
        if self.compat_1_0_5 {
            i64::from(count as i32)
        } else {
            count
        }
    }

    pub fn add(&mut self, item: f64) {
        self.add_n(item, 1);
    }

    /// Java `add(item, k)`.
    pub fn add_n(&mut self, item: f64, k: i32) {
        if item < self.min {
            self.min = item;
            self.countmin = 0;
        }
        if item == self.min {
            self.countmin = self.count(self.countmin + i64::from(k));
        }
        if item > self.max {
            self.max = item;
            self.countmax = 0;
        }
        if item == self.max {
            self.countmax = self.count(self.countmax + i64::from(k));
        }
        self.n = self.count(self.n + i64::from(k));
        if k == 1 {
            self.sum += item;
            self.sqrsum += item * item;
        } else {
            self.sum += item * f64::from(k);
            self.sqrsum += item * item * f64::from(k);
        }
        if !self.compat_1_0_5 {
            let shifted = item - *self.origin.get_or_insert(item);
            self.shifted_sum += shifted * f64::from(k);
            self.shifted_sqrsum += shifted * shifted * f64::from(k);
        }
    }

    pub fn n(&self) -> i64 {
        self.n
    }

    pub fn max(&self) -> f64 {
        self.max
    }

    pub fn min(&self) -> f64 {
        self.min
    }

    pub fn max_count(&self) -> i64 {
        self.countmax
    }

    pub fn min_count(&self) -> i64 {
        self.countmin
    }

    pub fn sum(&self) -> f64 {
        self.sum
    }

    pub fn sqr_sum(&self) -> f64 {
        self.sqrsum
    }

    pub fn average(&self) -> f64 {
        self.sum / self.n as f64
    }

    /// `n / (n - 1)`.
    fn bessel(&self) -> f64 {
        self.n as f64 / self.count(self.n - 1) as f64
    }

    /// NaN (as for fewer than two items) comes out as 0.0, like in the original.
    ///
    /// The original's formula subtracts two nearly equal numbers when the values are close
    /// together. Its result, and so its last digits, stay in use while it is accurate.
    pub fn var(&self) -> f64 {
        let mut var =
            self.bessel() * (self.sqrsum / self.n as f64 - self.average() * self.average());
        if !self.compat_1_0_5 {
            let mean = self.shifted_sum / self.n as f64;
            let shifted = self.bessel() * (self.shifted_sqrsum / self.n as f64 - mean * mean);
            if (var - shifted).abs() > 1e-6 * shifted || !var.is_finite() {
                var = shifted;
            }
        }
        if var >= 0.0 {
            var
        } else {
            0.0
        }
    }

    pub fn std(&self) -> f64 {
        self.var().sqrt()
    }

    /// Java `toString`: min, max, n, average, variance, count of min, count of max.
    pub fn to_fields(&self) -> [StatField; 7] {
        [
            StatField::Double(self.min),
            StatField::Double(self.max),
            StatField::Int(self.n),
            StatField::Double(self.average()),
            StatField::Double(self.var()),
            StatField::Int(self.countmin),
            StatField::Int(self.countmax),
        ]
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MomentStats {
    base: IncrementalStats,
    cubicsum: f64,
    quadsum: f64,
}

impl Deref for MomentStats {
    type Target = IncrementalStats;

    fn deref(&self) -> &IncrementalStats {
        &self.base
    }
}

impl MomentStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_compat(compat_1_0_5: bool) -> Self {
        MomentStats {
            base: IncrementalStats::with_compat(compat_1_0_5),
            ..Self::default()
        }
    }

    pub fn reset(&mut self) {
        *self = Self::with_compat(self.base.compat_1_0_5);
    }

    pub fn add(&mut self, item: f64) {
        self.add_n(item, 1);
    }

    pub fn add_n(&mut self, item: f64, k: i32) {
        for _ in 0..k {
            self.base.add_n(item, 1);
            self.cubicsum += item * item * item;
            // The original accumulates item * cubicsum here, not item^4.
            self.quadsum += item * self.cubicsum;
        }
    }

    pub fn skewness(&self) -> f64 {
        let m3 = self.base.bessel()
            * (self.cubicsum / self.base.n as f64 - pow(self.base.average(), 3.0));
        m3 / pow(self.base.std(), 3.0)
    }

    pub fn kurtosis(&self) -> f64 {
        let m4 = self.base.bessel()
            * (self.quadsum / self.base.n as f64 - pow(self.base.average(), 4.0));
        (m4 / pow(self.base.std(), 4.0)) - 3.0
    }

    /// Java `toString`: the base fields, then skewness and kurtosis.
    pub fn to_fields(&self) -> [StatField; 9] {
        let b = self.base.to_fields();
        [
            b[0],
            b[1],
            b[2],
            b[3],
            b[4],
            b[5],
            b[6],
            StatField::Double(self.skewness()),
            StatField::Double(self.kurtosis()),
        ]
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MedianStats {
    base: IncrementalStats,
    data: Vec<f64>,
}

impl Deref for MedianStats {
    type Target = IncrementalStats;

    fn deref(&self) -> &IncrementalStats {
        &self.base
    }
}

/// `Double.compareTo`: -0.0 below 0.0, every NaN equal and above everything.
fn java_double_cmp(a: &f64, b: &f64) -> Ordering {
    let bits = |d: &f64| {
        if d.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            d.to_bits() as i64
        }
    };
    if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else {
        bits(a).cmp(&bits(b))
    }
}

impl MedianStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_compat(compat_1_0_5: bool) -> Self {
        MedianStats {
            base: IncrementalStats::with_compat(compat_1_0_5),
            ..Self::default()
        }
    }

    pub fn reset(&mut self) {
        *self = Self::with_compat(self.base.compat_1_0_5);
    }

    pub fn add(&mut self, item: f64) {
        self.add_n(item, 1);
    }

    pub fn add_n(&mut self, item: f64, k: i32) {
        for _ in 0..k {
            self.base.add_n(item, 1);
            self.data.push(item);
        }
    }

    /// `None` where Java throws `IllegalStateException("Data vector is empty!")`.
    pub fn median(&mut self) -> Option<f64> {
        if self.data.is_empty() {
            return None;
        }
        self.data.sort_by(java_double_cmp);
        let mid = self.data.len() / 2;
        Some(if !self.data.len().is_multiple_of(2) {
            self.data[mid]
        } else {
            (self.data[mid] + self.data[mid - 1]) / 2.0
        })
    }
}
