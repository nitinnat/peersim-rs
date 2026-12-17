//! `peersim.core.Scheduler`.

use std::fmt;

/// The component's parameters as found in the configuration; `None` means not defined.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SchedulerParams {
    pub at: Option<i64>,
    pub step: Option<i64>,
    pub from: Option<i64>,
    pub until: Option<i64>,
    /// Whether `FINAL` is defined.
    pub fin: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerError {
    /// Java throws `IllegalParameterException(prefix, <this message>)`.
    AtWithRange,
    /// Java throws `IllegalParameterException(prefix, <this message>)`.
    StepTooSmall,
    /// Java throws `MissingParameterException(prefix + ".step")`.
    MissingStep,
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SchedulerError::AtWithRange => {
                r#"Cannot use "at" together with "from", "until", or "step""#
            }
            SchedulerError::StepTooSmall => r#""step" must be >= 1"#,
            SchedulerError::MissingStep => r#""step" not found"#,
        })
    }
}

impl std::error::Error for SchedulerError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheduler {
    pub step: i64,
    pub from: i64,
    pub until: i64,
    pub fin: bool,
    next: i64,
}

impl Scheduler {
    /// With `use_default` false, `step` must be defined unless `at` is.
    pub fn new(params: SchedulerParams, use_default: bool) -> Result<Self, SchedulerError> {
        let (step, from, until) = if let Some(at) = params.at {
            if params.from.is_some() || params.until.is_some() || params.step.is_some() {
                return Err(SchedulerError::AtWithRange);
            }
            (1, at, at.wrapping_add(1))
        } else {
            let step = match params.step {
                Some(step) => step,
                None if use_default => 1,
                None => return Err(SchedulerError::MissingStep),
            };
            if step < 1 {
                return Err(SchedulerError::StepTooSmall);
            }
            (
                step,
                params.from.unwrap_or(0),
                params.until.unwrap_or(i64::MAX),
            )
        };
        Ok(Scheduler {
            step,
            from,
            until,
            fin: params.fin,
            next: if from < until { from } else { -1 },
        })
    }

    pub fn active(&self, time: i64) -> bool {
        if time < self.from || time >= self.until {
            return false;
        }
        time.wrapping_sub(self.from) % self.step == 0
    }

    /// Returns the next time point, negative if there is none, and advances.
    pub fn get_next(&mut self) -> i64 {
        let ret = self.next;
        if self.until.wrapping_sub(self.next) > self.step {
            self.next = self.next.wrapping_add(self.step);
        } else {
            self.next = -1;
        }
        ret
    }
}
