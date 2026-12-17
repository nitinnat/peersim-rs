//! `StrictMath.log` and `StrictMath.exp`: ports of fdlibm's `e_log.c` and `e_exp.c`.
//! The platform libm is not used because it may differ from fdlibm in the last bit.

const LN2_HI: f64 = f64::from_bits(0x3fe62e42_fee00000);
const LN2_LO: f64 = f64::from_bits(0x3dea39ef_35793c76);
const TWO54: f64 = f64::from_bits(0x43500000_00000000);

fn hi(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}

fn lo(x: f64) -> u32 {
    x.to_bits() as u32
}

fn with_hi(x: f64, hi: i32) -> f64 {
    f64::from_bits((hi as u32 as u64) << 32 | lo(x) as u64)
}

pub fn log(mut x: f64) -> f64 {
    const LG1: f64 = f64::from_bits(0x3FE55555_55555593);
    const LG2: f64 = f64::from_bits(0x3FD99999_9997FA04);
    const LG3: f64 = f64::from_bits(0x3FD24924_94229359);
    const LG4: f64 = f64::from_bits(0x3FCC71C5_1D8E78AF);
    const LG5: f64 = f64::from_bits(0x3FC74664_96CB03DE);
    const LG6: f64 = f64::from_bits(0x3FC39A09_D078C69F);
    const LG7: f64 = f64::from_bits(0x3FC2F112_DF3E5244);

    let mut hx = hi(x);
    let mut k = 0;
    if hx < 0x00100000 {
        if (hx & 0x7fffffff) as u32 | lo(x) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= TWO54;
        hx = hi(x);
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000fffff;
    let i = (hx + 0x95f64) & 0x100000;
    x = with_hi(x, hx | (i ^ 0x3ff00000));
    k += i >> 20;
    let f = x - 1.0;
    let dk = k as f64;
    if (0x000fffff & (2 + hx)) < 3 {
        if f == 0.0 {
            return if k == 0 { 0.0 } else { dk * LN2_HI + dk * LN2_LO };
        }
        let r = f * f * (0.5 - 0.33333333333333333 * f);
        return if k == 0 { f - r } else { dk * LN2_HI - ((r - dk * LN2_LO) - f) };
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    if (hx - 0x6147a) | (0x6b851 - hx) > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

pub fn exp(mut x: f64) -> f64 {
    const TWOM1000: f64 = f64::from_bits(0x01700000_00000000);
    const O_THRESHOLD: f64 = f64::from_bits(0x40862E42_FEFA39EF);
    const U_THRESHOLD: f64 = f64::from_bits(0xc0874910_D52D3051);
    const INVLN2: f64 = f64::from_bits(0x3ff71547_652b82fe);
    const P1: f64 = f64::from_bits(0x3FC55555_5555553E);
    const P2: f64 = f64::from_bits(0xBF66C16C_16BEBD93);
    const P3: f64 = f64::from_bits(0x3F11566A_AF25DE2C);
    const P4: f64 = f64::from_bits(0xBEBBBD41_C5D26BF1);
    const P5: f64 = f64::from_bits(0x3E663769_72BEA4D0);

    let negative = hi(x) < 0;
    let hx = hi(x) & 0x7fffffff;
    if hx >= 0x40862E42 {
        if hx >= 0x7ff00000 {
            return if (hx & 0xfffff) as u32 | lo(x) != 0 {
                x + x
            } else if negative {
                0.0
            } else {
                x
            };
        }
        if x > O_THRESHOLD {
            return f64::INFINITY;
        }
        if x < U_THRESHOLD {
            return 0.0;
        }
    }

    let (mut hi_part, mut lo_part, mut k) = (0.0, 0.0, 0);
    if hx > 0x3fd62e42 {
        if hx < 0x3FF0A2B2 {
            (hi_part, lo_part, k) = if negative { (x + LN2_HI, -LN2_LO, -1) } else { (x - LN2_HI, LN2_LO, 1) };
        } else {
            k = (INVLN2 * x + if negative { -0.5 } else { 0.5 }) as i32;
            let t = k as f64;
            hi_part = x - t * LN2_HI;
            lo_part = t * LN2_LO;
        }
        x = hi_part - lo_part;
    } else if hx < 0x3e300000 {
        return 1.0 + x;
    }

    let t = x * x;
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0 {
        return 1.0 - ((x * c) / (c - 2.0) - x);
    }
    let y = 1.0 - ((lo_part - (x * c) / (2.0 - c)) - hi_part);
    if k >= -1021 {
        with_hi(y, hi(y).wrapping_add(k << 20))
    } else {
        with_hi(y, hi(y).wrapping_add((k + 1000) << 20)) * TWOM1000
    }
}
