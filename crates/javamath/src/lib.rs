//! The `java.lang.Math` and `java.lang.StrictMath` functions PeerSim 1.0.5 uses, bit-exact
//! with JDK 21 HotSpot on aarch64, on every platform.
//!
//! Functions at the crate root are `Math`; [`strict`] is `StrictMath`. On aarch64 HotSpot has
//! no intrinsic for `exp`, `log` and `pow` and calls its C++ copy of fdlibm, and `acos` is
//! `StrictMath.acos`, so those four are the same function in both. `sin` and `cos` use a
//! generated stub that differs from fdlibm; see [`trig`]. The interpreter, C1 and C2 all call
//! the same code, which `oracle/vectors/javamath/generate.sh` checks.
//!
//! `sqrt`, `abs`, `floor`, `ceil`, `rint` and the integer `min`/`max` are identical to Rust's
//! and have no wrapper here. A Java `(int)` or `(long)` cast of a double is Rust's `as`.

mod acos;
mod bits;
mod explog;
mod pow;
pub mod trig;

pub use acos::acos;
pub use explog::{exp, log};
pub use pow::pow;
pub use trig::{hotspot_cos as cos, hotspot_sin as sin};

/// `java.lang.StrictMath`: fdlibm.
pub mod strict {
    pub use crate::acos::acos;
    pub use crate::explog::{exp, log};
    pub use crate::pow::pow;
    pub use crate::trig::{strict_cos as cos, strict_sin as sin};
}

/// `Math.round(double)`: `floor(a + 1/2)` computed exactly, saturating, 0 for NaN.
/// Rust's `f64::round` rounds halves away from zero instead (`-2.5` gives -3, Java gives -2).
pub fn round(a: f64) -> i64 {
    let bits = a.to_bits() as i64;
    let shift = 1074 - ((bits & 0x7FF0_0000_0000_0000) >> 52);
    if shift & -64 != 0 {
        return a as i64;
    }
    let r = (bits & 0x000F_FFFF_FFFF_FFFF) | 0x0010_0000_0000_0000;
    (((if bits < 0 { -r } else { r }) >> shift) + 1) >> 1
}

/// `Math.min(double, double)`: NaN if either is NaN, and `-0.0` is less than `0.0`.
/// Rust's `f64::min` ignores a NaN operand and does not order the zeros.
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && b.is_sign_negative() {
        b
    } else if a <= b {
        a
    } else {
        b
    }
}

/// `Math.max(double, double)`: NaN if either is NaN, and `0.0` is greater than `-0.0`.
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && a.is_sign_negative() {
        b
    } else if a >= b {
        a
    } else {
        b
    }
}
