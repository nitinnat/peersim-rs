pub(crate) fn hi(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}

pub(crate) fn lo(x: f64) -> u32 {
    x.to_bits() as u32
}

pub(crate) fn with_hi(x: f64, hi: i32) -> f64 {
    f64::from_bits(u64::from(hi as u32) << 32 | u64::from(lo(x)))
}

pub(crate) fn clear_lo(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0xFFFF_FFFF_0000_0000)
}

/// 2^n for n in the normal exponent range.
pub(crate) fn pow2(n: i32) -> f64 {
    f64::from_bits(((n + 1023) as u64) << 52)
}

/// The result of an invalid operation as aarch64 computes it: a NaN operand is returned
/// quieted, anything else gives the positive default NaN. Written with bit operations
/// because the sign of a generated NaN differs between architectures.
pub(crate) fn invalid(x: f64) -> f64 {
    if x.is_nan() {
        f64::from_bits(x.to_bits() | 0x0008_0000_0000_0000)
    } else {
        f64::NAN
    }
}
