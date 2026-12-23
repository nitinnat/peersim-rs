//! Bit-exact `java.util.Random` (JDK 21) and PeerSim's `ExtendedRandom`.

/// `StrictMath.log` and `StrictMath.exp`, now provided by `peersim-javamath`.
pub mod fdlibm {
    pub use peersim_javamath::strict::{exp, log};
}

/// The draws a simulation needs, so another generator can replace [`JavaRandom`].
pub trait RandomSource {
    fn set_seed(&mut self, seed: i64);
    /// The seed last set explicitly, at construction or through `set_seed`.
    fn last_seed(&self) -> i64;
    fn next_int(&mut self) -> i32;
    /// Uniform in `0..n`. Panics if `n <= 0`.
    fn next_int_bound(&mut self, n: i32) -> i32;
    fn next_long(&mut self) -> i64;
    /// Uniform in `0..n`. Panics if `n <= 0`.
    fn next_long_bound(&mut self, n: i64) -> i64;
    fn next_boolean(&mut self) -> bool;
    fn next_float(&mut self) -> f32;
    fn next_double(&mut self) -> f64;
    fn next_gaussian(&mut self) -> f64;

    /// `ExtendedRandom.nextPoisson`. Like the original it never returns once
    /// `exp(-mean)` underflows to zero (`mean` above about 745).
    fn next_poisson(&mut self, mean: f64) -> i32 {
        let emean = peersim_javamath::exp(-1.0 * mean);
        let mut product = 1.0;
        let mut count = 0;
        let mut result = 0;
        while product >= emean {
            product *= self.next_double();
            result = count;
            count += 1;
        }
        result
    }
}

/// Sees every `next(bits)` call of a [`JavaRandom`], which is what a trace records.
pub trait Observer {
    fn next(&mut self, bits: u32, value: i32);
    /// Called by `set_seed`, not by construction.
    fn set_seed(&mut self, _seed: i64) {}
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoTrace;

impl Observer for NoTrace {
    #[inline(always)]
    fn next(&mut self, _bits: u32, _value: i32) {}
}

impl<F: FnMut(u32, i32)> Observer for F {
    #[inline]
    fn next(&mut self, bits: u32, value: i32) {
        self(bits, value)
    }
}

const MULTIPLIER: u64 = 0x5DEECE66D;
const MASK: u64 = (1 << 48) - 1;

#[derive(Clone, Debug)]
pub struct JavaRandom<O = NoTrace> {
    seed: u64,
    last_seed: i64,
    next_next_gaussian: Option<f64>,
    observer: O,
}

impl JavaRandom {
    pub fn new(seed: i64) -> Self {
        Self::with_observer(seed, NoTrace)
    }
}

impl<O: Observer> JavaRandom<O> {
    pub fn with_observer(seed: i64, observer: O) -> Self {
        Self { seed: scramble(seed), last_seed: seed, next_next_gaussian: None, observer }
    }

    pub fn observer(&self) -> &O {
        &self.observer
    }

    pub fn observer_mut(&mut self) -> &mut O {
        &mut self.observer
    }

    pub fn into_observer(self) -> O {
        self.observer
    }

    /// `java.util.Random.next`: the top `bits` (1 to 32) bits of the next state.
    #[inline]
    pub fn next(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(MULTIPLIER).wrapping_add(0xB) & MASK;
        let value = (self.seed >> (48 - bits)) as i32;
        self.observer.next(bits, value);
        value
    }
}

fn scramble(seed: i64) -> u64 {
    (seed as u64 ^ MULTIPLIER) & MASK
}

impl<O: Observer> RandomSource for JavaRandom<O> {
    fn set_seed(&mut self, seed: i64) {
        self.seed = scramble(seed);
        self.last_seed = seed;
        self.next_next_gaussian = None;
        self.observer.set_seed(seed);
    }

    fn last_seed(&self) -> i64 {
        self.last_seed
    }

    #[inline]
    fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    #[inline]
    fn next_int_bound(&mut self, n: i32) -> i32 {
        assert!(n > 0, "bound must be positive");
        let mut r = self.next(31);
        let m = n - 1;
        if n & m == 0 {
            return ((n as i64 * r as i64) >> 31) as i32;
        }
        let mut u = r;
        loop {
            r = u % n;
            if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                return r;
            }
            u = self.next(31);
        }
    }

    #[inline]
    fn next_long(&mut self) -> i64 {
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i64)
    }

    #[inline]
    fn next_long_bound(&mut self, n: i64) -> i64 {
        assert!(n > 0, "n must be positive");
        if n & n.wrapping_neg() == n {
            return self.next_long() & (n - 1);
        }
        loop {
            let bits = (self.next_long() as u64 >> 1) as i64;
            let val = bits % n;
            if bits.wrapping_sub(val).wrapping_add(n - 1) >= 0 {
                return val;
            }
        }
    }

    #[inline]
    fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    #[inline]
    fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    #[inline]
    fn next_double(&mut self) -> f64 {
        (((self.next(26) as i64) << 27) + self.next(27) as i64) as f64 / (1u64 << 53) as f64
    }

    fn next_gaussian(&mut self) -> f64 {
        if let Some(cached) = self.next_next_gaussian.take() {
            return cached;
        }
        loop {
            let v1 = 2.0 * self.next_double() - 1.0;
            let v2 = 2.0 * self.next_double() - 1.0;
            let s = v1 * v1 + v2 * v2;
            if s < 1.0 && s != 0.0 {
                let multiplier = (-2.0 * peersim_javamath::strict::log(s) / s).sqrt();
                self.next_next_gaussian = Some(v2 * multiplier);
                return v1 * multiplier;
            }
        }
    }
}
