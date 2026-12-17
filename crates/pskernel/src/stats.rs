//! `peersim.util.{IncrementalStats, MomentStats, MedianStats}`.
//!
//! The floating-point operations are in the original's order; do not rearrange them.

use std::cmp::Ordering;
use std::ops::Deref;

use crate::jmath::pow;

/// One field of a Java `toString`, to be formatted Java-style and joined by single spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StatField {
    Double(f64),
    Int(i32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct IncrementalStats {
    min: f64,
    max: f64,
    sum: f64,
    sqrsum: f64,
    n: i32,
    countmin: i32,
    countmax: i32,
}

impl Default for IncrementalStats {
    fn default() -> Self {
        IncrementalStats {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            sum: 0.0,
            sqrsum: 0.0,
            n: 0,
            countmin: 0,
            countmax: 0,
        }
    }
}

impl IncrementalStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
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
            self.countmin = self.countmin.wrapping_add(k);
        }
        if item > self.max {
            self.max = item;
            self.countmax = 0;
        }
        if item == self.max {
            self.countmax = self.countmax.wrapping_add(k);
        }
        self.n = self.n.wrapping_add(k);
        if k == 1 {
            self.sum += item;
            self.sqrsum += item * item;
        } else {
            self.sum += item * f64::from(k);
            self.sqrsum += item * item * f64::from(k);
        }
    }

    pub fn n(&self) -> i32 {
        self.n
    }

    pub fn max(&self) -> f64 {
        self.max
    }

    pub fn min(&self) -> f64 {
        self.min
    }

    pub fn max_count(&self) -> i32 {
        self.countmax
    }

    pub fn min_count(&self) -> i32 {
        self.countmin
    }

    pub fn sum(&self) -> f64 {
        self.sum
    }

    pub fn sqr_sum(&self) -> f64 {
        self.sqrsum
    }

    pub fn average(&self) -> f64 {
        self.sum / f64::from(self.n)
    }

    /// NaN (as for fewer than two items) comes out as 0.0, like in the original.
    pub fn var(&self) -> f64 {
        let n = f64::from(self.n);
        let var = (n / f64::from(self.n.wrapping_sub(1)))
            * (self.sqrsum / n - self.average() * self.average());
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

    pub fn reset(&mut self) {
        *self = Self::default();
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
        let n = self.base.n;
        let m3 = (f64::from(n) / f64::from(n.wrapping_sub(1)))
            * (self.cubicsum / f64::from(n) - pow(self.base.average(), 3.0));
        m3 / pow(self.base.std(), 3.0)
    }

    pub fn kurtosis(&self) -> f64 {
        let n = self.base.n;
        let m4 = (f64::from(n) / f64::from(n.wrapping_sub(1)))
            * (self.quadsum / f64::from(n) - pow(self.base.average(), 4.0));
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

    pub fn reset(&mut self) {
        *self = Self::default();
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
