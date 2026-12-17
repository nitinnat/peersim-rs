//! fdlibm's `e_acos.c`.

use crate::bits::{clear_lo, hi, invalid, lo};
use std::f64::consts::PI;

const fn f(bits: u64) -> f64 {
    f64::from_bits(bits)
}

const PIO2_HI: f64 = f(0x3FF921FB54442D18);
const PIO2_LO: f64 = f(0x3C91A62633145C07);
const PS0: f64 = f(0x3FC5555555555555);
const PS1: f64 = f(0xBFD4D61203EB6F7D);
const PS2: f64 = f(0x3FC9C1550E884455);
const PS3: f64 = f(0xBFA48228B5688F3B);
const PS4: f64 = f(0x3F49EFE07501B288);
const PS5: f64 = f(0x3F023DE10DFDF709);
const QS1: f64 = f(0xC0033A271C8A2D4B);
const QS2: f64 = f(0x40002AE59C598AC8);
const QS3: f64 = f(0xBFE6066C1B8D0159);
const QS4: f64 = f(0x3FB3B8C5B12E9282);

fn ratio(z: f64) -> f64 {
    let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
    let q = 1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
    p / q
}

pub fn acos(x: f64) -> f64 {
    let hx = hi(x);
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x3ff0_0000 {
        if (ix - 0x3ff0_0000) as u32 | lo(x) == 0 {
            return if hx > 0 { 0.0 } else { PI + 2.0 * PIO2_LO };
        }
        return invalid(x);
    }
    if ix < 0x3fe0_0000 {
        if ix <= 0x3c60_0000 {
            return PIO2_HI + PIO2_LO;
        }
        return PIO2_HI - (x - (PIO2_LO - x * ratio(x * x)));
    }
    if hx < 0 {
        let z = (1.0 + x) * 0.5;
        let s = z.sqrt();
        let w = ratio(z) * s - PIO2_LO;
        return PI - 2.0 * (s + w);
    }
    let z = (1.0 - x) * 0.5;
    let s = z.sqrt();
    let df = clear_lo(s);
    let c = (z - df * df) / (s + df);
    let w = ratio(z) * s + c;
    2.0 * (df + w)
}
