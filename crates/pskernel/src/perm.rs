//! `peersim.util.{IndexIterator, LinearIterator, RandPermutation, WeightedRandPerm}`.
//!
//! The Java classes hold a reference to the shared generator; here every drawing method
//! takes it as an argument. `None` from `next` stands for `NoSuchElementException`.

use std::fmt;

use crate::RandomSource;

pub trait IndexIterator {
    /// # Panics
    /// Where the Java class throws.
    fn reset(&mut self, k: usize);
    fn next(&mut self, rng: &mut dyn RandomSource) -> Option<usize>;
    fn has_next(&self) -> bool;
}

#[derive(Debug, Clone, Default)]
pub struct LinearIterator {
    reverse: bool,
    len: isize,
    pointer: isize,
}

impl LinearIterator {
    pub fn new(reverse: bool) -> Self {
        LinearIterator {
            reverse,
            len: 0,
            pointer: 0,
        }
    }

    pub fn reset(&mut self, k: usize) {
        self.len = k as isize;
        self.pointer = if self.reverse { self.len - 1 } else { 0 };
    }

    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<usize> {
        if !self.has_next() {
            return None;
        }
        let ret = self.pointer;
        self.pointer += if self.reverse { -1 } else { 1 };
        Some(ret as usize)
    }

    pub fn has_next(&self) -> bool {
        if self.reverse {
            self.pointer >= 0
        } else {
            self.pointer < self.len
        }
    }
}

impl IndexIterator for LinearIterator {
    fn reset(&mut self, k: usize) {
        LinearIterator::reset(self, k)
    }

    fn next(&mut self, _rng: &mut dyn RandomSource) -> Option<usize> {
        LinearIterator::next(self)
    }

    fn has_next(&self) -> bool {
        LinearIterator::has_next(self)
    }
}

#[derive(Debug, Clone, Default)]
pub struct RandPermutation {
    buffer: Vec<usize>,
    len: usize,
    pointer: usize,
}

impl RandPermutation {
    pub fn new() -> Self {
        Self::default()
    }

    /// The Java constructor `RandPermutation(k, r)`.
    pub fn with_permutation<R: RandomSource + ?Sized>(k: usize, rng: &mut R) -> Self {
        let mut rp = Self::new();
        rp.set_permutation(k, rng);
        rp
    }

    /// Draws `k - 1` times. A permutation of the same length as the previous one starts from
    /// the previous buffer contents, not from the identity.
    pub fn set_permutation<R: RandomSource + ?Sized>(&mut self, k: usize, rng: &mut R) {
        self.reset(k);
        for i in (2..=self.len).rev() {
            let j = rng.next_int(i as i32) as usize;
            self.buffer.swap(j, i - 1);
        }
    }

    /// `None` where Java throws `IndexOutOfBoundsException`.
    pub fn get(&self, i: usize) -> Option<usize> {
        (i < self.len).then(|| self.buffer[i])
    }

    pub fn reset(&mut self, k: usize) {
        self.pointer = k;
        if self.len == k {
            return;
        }
        if self.buffer.len() < k {
            self.buffer.resize(k, 0);
        }
        self.len = k;
        for (i, slot) in self.buffer[..k].iter_mut().enumerate() {
            *slot = i;
        }
    }

    /// Draws once unless exhausted.
    pub fn next<R: RandomSource + ?Sized>(&mut self, rng: &mut R) -> Option<usize> {
        if self.pointer < 1 {
            return None;
        }
        let j = rng.next_int(self.pointer as i32) as usize;
        self.buffer.swap(j, self.pointer - 1);
        self.pointer -= 1;
        Some(self.buffer[self.pointer])
    }

    pub fn has_next(&self) -> bool {
        self.pointer > 0
    }
}

impl IndexIterator for RandPermutation {
    fn reset(&mut self, k: usize) {
        RandPermutation::reset(self, k)
    }

    fn next(&mut self, rng: &mut dyn RandomSource) -> Option<usize> {
        RandPermutation::next(self, rng)
    }

    fn has_next(&self) -> bool {
        RandPermutation::has_next(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WeightedError {
    /// Java: `IllegalArgumentException("weights should be positive: w[i]=<weight>")`.
    NonPositiveWeight { index: usize, weight: f64 },
    /// Java: `IllegalArgumentException("k should be non-negative and <= <max>")`.
    KOutOfRange { max: usize },
    /// Java passes the range check and then dies with `ArrayIndexOutOfBoundsException`.
    ZeroK,
}

impl fmt::Display for WeightedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WeightedError::NonPositiveWeight { index, .. } => {
                write!(f, "weights should be positive: w[{index}]")
            }
            WeightedError::KOutOfRange { max } => {
                write!(f, "k should be non-negative and <= {max}")
            }
            WeightedError::ZeroK => f.write_str("Index -1 out of bounds for length 0"),
        }
    }
}

impl std::error::Error for WeightedError {}

#[derive(Debug, Clone)]
pub struct WeightedRandPerm {
    w: Vec<f64>,
    wsum: Vec<f64>,
    buffer: Vec<usize>,
    weights: Vec<f64>,
    len: usize,
    pointer: usize,
    sum: f64,
}

impl WeightedRandPerm {
    pub fn new(weights: &[f64]) -> Result<Self, WeightedError> {
        if let Some(index) = weights.iter().position(|&w| w <= 0.0) {
            return Err(WeightedError::NonPositiveWeight {
                index,
                weight: weights[index],
            });
        }
        let mut wsum = weights.to_vec();
        for i in 1..wsum.len() {
            wsum[i] += wsum[i - 1];
        }
        Ok(WeightedRandPerm {
            w: weights.to_vec(),
            wsum,
            buffer: vec![0; weights.len()],
            weights: vec![0.0; weights.len()],
            len: 0,
            pointer: 0,
            sum: 0.0,
        })
    }

    /// As in the original, a reset to the same `k` as before keeps the previous order of the
    /// working arrays.
    pub fn try_reset(&mut self, k: usize) -> Result<(), WeightedError> {
        if k > self.w.len() {
            return Err(WeightedError::KOutOfRange { max: self.w.len() });
        }
        self.pointer = k;
        if k == 0 {
            return Err(WeightedError::ZeroK);
        }
        self.sum = self.wsum[k - 1];
        if k != self.len {
            self.weights[..k].copy_from_slice(&self.w[..k]);
            for (i, slot) in self.buffer[..k].iter_mut().enumerate() {
                *slot = i;
            }
            self.len = k;
        }
        Ok(())
    }

    /// Draws one `next_double` unless exhausted.
    pub fn next<R: RandomSource + ?Sized>(&mut self, rng: &mut R) -> Option<usize> {
        if self.pointer < 1 {
            return None;
        }
        let d = self.sum * rng.next_double();
        let mut i = self.pointer;
        let mut tmp = self.weights[i - 1];
        while tmp < d && i > 1 {
            i -= 1;
            tmp += self.weights[i - 1];
        }
        self.buffer.swap(i - 1, self.pointer - 1);
        self.weights.swap(i - 1, self.pointer - 1);
        self.sum -= self.weights[self.pointer - 1];
        self.pointer -= 1;
        Some(self.buffer[self.pointer])
    }

    pub fn has_next(&self) -> bool {
        self.pointer > 0
    }
}

impl IndexIterator for WeightedRandPerm {
    fn reset(&mut self, k: usize) {
        if let Err(e) = self.try_reset(k) {
            panic!("{e}");
        }
    }

    fn next(&mut self, rng: &mut dyn RandomSource) -> Option<usize> {
        WeightedRandPerm::next(self, rng)
    }

    fn has_next(&self) -> bool {
        WeightedRandPerm::has_next(self)
    }
}
