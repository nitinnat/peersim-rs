//! Exact ports of the small, pure pieces of PeerSim 1.0.5 whose behaviour must match the
//! original operation for operation. Vectors generated from the original classes live in
//! `oracle/vectors/peersim-kernel`.

pub mod freq;
pub mod heap;
pub mod jmath;
pub mod list_parser;
pub mod perm;
pub mod prefetch;
pub mod scheduler;
pub mod stats;
pub mod time;

pub use freq::IncrementalFreq;
pub use heap::{Heap, HeapError};
pub use perm::{IndexIterator, LinearIterator, RandPermutation, WeightedError, WeightedRandPerm};
pub use scheduler::{Scheduler, SchedulerError, SchedulerParams};
pub use stats::{IncrementalStats, MedianStats, MomentStats, StatField};
pub use time::{end_time_shift, Clock, ClockError};

/// The draws this crate needs from PeerSim's global generator (`CommonState.r`).
pub trait RandomSource {
    /// `java.util.Random.nextInt(bound)`.
    fn next_int(&mut self, bound: i32) -> i32;
    /// `java.util.Random.nextDouble()`.
    fn next_double(&mut self) -> f64;
}

impl<R: RandomSource + ?Sized> RandomSource for &mut R {
    fn next_int(&mut self, bound: i32) -> i32 {
        (**self).next_int(bound)
    }

    fn next_double(&mut self) -> f64 {
        (**self).next_double()
    }
}
