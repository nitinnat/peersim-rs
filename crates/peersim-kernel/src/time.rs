//! The time bookkeeping of `peersim.core.CommonState`.

use std::fmt;

/// The shift that makes the end time fit an `int`. PeerSim 1.0.5 shifts one bit too few.
pub fn end_time_shift(end_time: i64, compat_1_0_5: bool) -> i32 {
    let excess = if compat_1_0_5 { 32 } else { 33 };
    (excess - end_time.leading_zeros() as i32).max(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockError {
    EndTimeAlreadySet,
    NegativeEndTime,
}

impl fmt::Display for ClockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ClockError::EndTimeAlreadySet => "You can set endtime only once",
            ClockError::NegativeEndTime => "No negative values are allowed",
        })
    }
}

impl std::error::Error for ClockError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    time: i64,
    end_time: i64,
    to_shift: i32,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            time: 0,
            end_time: -1,
            to_shift: -1,
        }
    }
}

impl Clock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn time(&self) -> i64 {
        self.time
    }

    pub fn set_time(&mut self, time: i64) {
        self.time = time;
    }

    /// Negative while unknown.
    pub fn end_time(&self) -> i64 {
        self.end_time
    }

    pub fn set_end_time(&mut self, end_time: i64, compat_1_0_5: bool) -> Result<(), ClockError> {
        if self.end_time >= 0 {
            return Err(ClockError::EndTimeAlreadySet);
        }
        if end_time < 0 {
            return Err(ClockError::NegativeEndTime);
        }
        self.end_time = end_time;
        self.to_shift = end_time_shift(end_time, compat_1_0_5);
        Ok(())
    }

    /// `getIntTime`. Before `set_end_time` the shift is -1, which Java masks to 63.
    pub fn int_time(&self) -> i32 {
        self.time.wrapping_shr(self.to_shift as u32) as i32
    }
}
