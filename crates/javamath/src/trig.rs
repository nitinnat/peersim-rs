//! `sin` and `cos` in two variants.
//!
//! `strict_*` is fdlibm (`StrictMath`, `FdLibm.java`). `hotspot_*` is the stub HotSpot
//! generates on aarch64 for `Math.sin` and `Math.cos` (`macroAssembler_aarch64_trig.cpp`,
//! `generate_dsin_dcos`), which every execution mode calls. The stub is fdlibm with these
//! changes, all reproduced here:
//!
//! - fused multiply-add in the polynomial kernels and in the medium-range reduction;
//! - `__kernel_cos` computes `z*z*r` as `fma(z*z, r, ..)` and takes its branch on the high
//!   word of the original argument, not of the reduced one, so after a reduction it always
//!   uses `qx = 0.28125`;
//! - the `|x| < 2^-27` shortcut is taken on the original argument only;
//! - the reduction's quick path covers `n <= 32` where fdlibm has `n < 32`;
//! - infinity and NaN give the NaN `0x7ff0000000000001`.
//!
//! `__kernel_rem_pio2` is shared: the stub's fused operations there act on exact products.

use crate::bits::{hi, invalid, pow2, with_hi};

const fn f(bits: u64) -> f64 {
    f64::from_bits(bits)
}

const TWO_OVER_PI: [i32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163,
    0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C,
    0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292,
    0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA,
    0x73A8C9, 0x60E27B, 0xC08C6B,
];

const NPIO2_HW: [i32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB,
    0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB,
    0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C,
    0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
];

const PIO2: [f64; 8] = [
    f(0x3FF921FB40000000),
    f(0x3E74442D00000000),
    f(0x3CF8469880000000),
    f(0x3B78CC5160000000),
    f(0x39F01B8380000000),
    f(0x387A252040000000),
    f(0x36E3822280000000),
    f(0x3569F31D00000000),
];

const INVPIO2: f64 = f(0x3FE45F306DC9C883);
const PIO2_1: f64 = f(0x3FF921FB54400000);
const PIO2_1T: f64 = f(0x3DD0B4611A626331);
const PIO2_2: f64 = f(0x3DD0B4611A600000);
const PIO2_2T: f64 = f(0x3BA3198A2E037073);
const PIO2_3: f64 = f(0x3BA3198A2E000000);
const PIO2_3T: f64 = f(0x397B839A252049C1);
const TWO24: f64 = 16777216.0;
const TWON24: f64 = 1.0 / TWO24;

const S1: f64 = f(0xBFC5555555555549);
const S2: f64 = f(0x3F8111111110F8A6);
const S3: f64 = f(0xBF2A01A019C161D5);
const S4: f64 = f(0x3EC71DE357B1FE7D);
const S5: f64 = f(0xBE5AE5E68A2B9CEB);
const S6: f64 = f(0x3DE5D93A5ACFD57C);

const C1: f64 = f(0x3FA555555555554C);
const C2: f64 = f(0xBF56C16C16C15177);
const C3: f64 = f(0x3EFA01A019CB1590);
const C4: f64 = f(0xBE927E4F809C52AD);
const C5: f64 = f(0x3E21EE9EBDB4B1C4);
const C6: f64 = f(0xBDA8FAE9BE8838D4);

const TINY_HI: i32 = 0x3e40_0000;
const PIO4_HI: i32 = 0x3fe9_21fb;
const INF_HI: i32 = 0x7ff0_0000;

/// `a * b + c`, fused or with two roundings.
fn madd(fused: bool, a: f64, b: f64, c: f64) -> f64 {
    if fused {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// Returns the last three bits of N and `y` such that `x - N*pi/2 = y.0 + y.1`, for `x`
/// given as up to three 24-bit pieces scaled by `2^e0`.
fn kernel_rem_pio2(x: &[f64], e0: i32) -> (i32, f64, f64) {
    const JK: usize = 4;
    let jx = x.len() - 1;
    let jv = ((e0 - 3) / 24).max(0);
    let mut q0 = e0 - 24 * (jv + 1);
    let ipio2 = |j: i32| if j < 0 { 0.0 } else { f64::from(TWO_OVER_PI[j as usize]) };
    let mut f = [0.0; 20];
    let mut q = [0.0; 20];
    let mut iq = [0i32; 20];
    for (i, v) in f.iter_mut().enumerate().take(jx + JK + 1) {
        *v = ipio2(jv - jx as i32 + i as i32);
    }
    let term = |f: &[f64; 20], i: usize| (0..=jx).fold(0.0, |fw, j| fw + x[j] * f[jx + i - j]);
    for i in 0..=JK {
        q[i] = term(&f, i);
    }

    let mut jz = JK;
    let (mut n, mut z, mut ih);
    loop {
        z = q[jz];
        for (i, j) in (1..=jz).rev().enumerate() {
            let fw = f64::from((TWON24 * z) as i32);
            iq[i] = (z - TWO24 * fw) as i32;
            z = q[j - 1] + fw;
        }
        z *= pow2(q0);
        z -= 8.0 * (z * 0.125).floor();
        n = z as i32;
        z -= f64::from(n);
        ih = 0;
        if q0 > 0 {
            let i = iq[jz - 1] >> (24 - q0);
            n += i;
            iq[jz - 1] -= i << (24 - q0);
            ih = iq[jz - 1] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[jz - 1] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }
        if ih > 0 {
            n += 1;
            let mut carry = false;
            for v in &mut iq[..jz] {
                if carry {
                    *v = 0xff_ffff - *v;
                } else if *v != 0 {
                    carry = true;
                    *v = 0x100_0000 - *v;
                }
            }
            match q0 {
                1 => iq[jz - 1] &= 0x7f_ffff,
                2 => iq[jz - 1] &= 0x3f_ffff,
                _ => {}
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry {
                    z -= pow2(q0);
                }
            }
        }
        if z != 0.0 || iq[JK..jz].iter().any(|&v| v != 0) {
            break;
        }
        let k = 1 + iq[..JK].iter().rev().take_while(|&&v| v == 0).count();
        for i in jz + 1..=jz + k {
            f[jx + i] = ipio2(jv + i as i32);
            q[i] = term(&f, i);
        }
        jz += k;
    }

    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z *= pow2(-q0);
        if z >= TWO24 {
            let fw = f64::from((TWON24 * z) as i32);
            iq[jz] = (z - TWO24 * fw) as i32;
            jz += 1;
            q0 += 24;
            iq[jz] = fw as i32;
        } else {
            iq[jz] = z as i32;
        }
    }

    let mut fw = pow2(q0);
    for i in (0..=jz).rev() {
        q[i] = fw * f64::from(iq[i]);
        fw *= TWON24;
    }
    let mut fq = [0.0; 20];
    for i in (0..=jz).rev() {
        fq[jz - i] = (0..=JK.min(jz - i)).fold(0.0, |fw, k| fw + PIO2[k] * q[i + k]);
    }
    let sum = fq[..=jz].iter().rev().fold(0.0, |fw, v| fw + v);
    let tail = fq[1..=jz].iter().fold(fq[0] - sum, |fw, v| fw + v);
    if ih == 0 {
        (n & 7, sum, tail)
    } else {
        (n & 7, -sum, -tail)
    }
}

/// `__ieee754_rem_pio2` for finite `|x| > pi/4`: `(n, y0, y1)` with `x - n*pi/2 = y0 + y1`.
fn rem_pio2(x: f64, fused: bool) -> (i32, f64, f64) {
    let ix = hi(x) & 0x7fff_ffff;
    let negative = hi(x) < 0;
    if ix < 0x4002_d97c {
        let near_pio2 = ix == 0x3ff9_21fb;
        let t = if near_pio2 { PIO2_2T } else { PIO2_1T };
        return if negative {
            let mut z = x + PIO2_1;
            if near_pio2 {
                z += PIO2_2;
            }
            let y0 = z + t;
            (-1, y0, (z - y0) + t)
        } else {
            let mut z = x - PIO2_1;
            if near_pio2 {
                z -= PIO2_2;
            }
            let y0 = z - t;
            (1, y0, (z - y0) - t)
        };
    }

    let (n, y0, y1) = if ix <= 0x4139_21fb {
        let t = x.abs();
        let n = madd(fused, t, INVPIO2, 0.5) as i32;
        let fnn = f64::from(n);
        let mut r = madd(fused, -fnn, PIO2_1, t);
        let mut w = fnn * PIO2_1T;
        let mut y0 = r - w;
        let quick = if fused { n <= 32 } else { n < 32 };
        if !(quick && ix != NPIO2_HW[n as usize - 1]) {
            let lost_bits = |y0: f64| (ix >> 20) - ((hi(y0) >> 20) & 0x7ff);
            for (head, tail, limit) in [(PIO2_2, PIO2_2T, 16), (PIO2_3, PIO2_3T, 49)] {
                if lost_bits(y0) <= limit {
                    break;
                }
                let t = r;
                let head = fnn * head;
                r = t - head;
                w = madd(fused, fnn, tail, head - (t - r));
                y0 = r - w;
            }
        }
        (n, y0, (r - y0) - w)
    } else {
        let e0 = (ix >> 20) - 1046;
        let mut z = with_hi(x, ix - (e0 << 20));
        let mut tx = [0.0; 3];
        for t in &mut tx[..2] {
            *t = f64::from(z as i32);
            z = (z - *t) * TWO24;
        }
        tx[2] = z;
        let nx = 3 - tx.iter().rev().take_while(|&&t| t == 0.0).count();
        kernel_rem_pio2(&tx[..nx], e0)
    };
    if negative {
        (-n, -y0, -y1)
    } else {
        (n, y0, y1)
    }
}

/// `__kernel_sin` without its tiny-argument shortcut. `tail` is `Some(y)` where fdlibm has
/// `iy = 1`.
fn kernel_sin(x: f64, tail: Option<f64>, fused: bool) -> f64 {
    let m = |a, b, c| madd(fused, a, b, c);
    let z = x * x;
    let v = z * x;
    let r = m(z, m(z, m(z, m(z, S6, S5), S4), S3), S2);
    match tail {
        None => m(v, m(z, r, S1), x),
        Some(y) => x + m(v, S1, m(-z, m(-v, r, 0.5 * y), y)),
    }
}

fn strict_kernel_sin(x: f64, tail: Option<f64>) -> f64 {
    if (hi(x) & 0x7fff_ffff) < TINY_HI && x as i32 == 0 {
        return x;
    }
    kernel_sin(x, tail, false)
}

fn strict_kernel_cos(x: f64, y: f64) -> f64 {
    let ix = hi(x) & 0x7fff_ffff;
    if ix < TINY_HI && x as i32 == 0 {
        return 1.0;
    }
    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    if ix < 0x3FD3_3333 {
        return 1.0 - (0.5 * z - (z * r - x * y));
    }
    let qx = if ix > 0x3fe9_0000 { 0.28125 } else { with_hi(0.0, ix - 0x0020_0000) };
    (1.0 - qx) - ((0.5 * z - qx) - (z * r - x * y))
}

/// The stub's `__kernel_cos`; `ix` is the high word of the original argument.
fn hotspot_kernel_cos(x: f64, y: f64, ix: i32) -> f64 {
    let z = x * x;
    let r = [C5, C4, C3, C2, C1].into_iter().fold(C6, |r, c| z.mul_add(r, c));
    let xy = x * y;
    let zz = z * z;
    if ix <= 0x3FD3_3333 {
        return 1.0 - 0.5f64.mul_add(z, (-zz).mul_add(r, xy));
    }
    let qx = if ix > 0x3fe9_0000 { 0.28125 } else { with_hi(0.0, ix - 0x0020_0000) };
    (1.0 - qx) - (0.5f64.mul_add(z, -qx) - zz.mul_add(r, -xy))
}

// Netlib's polynomials with rounding choices derived from ARM64 JDK output vectors.
fn sin_small(x: f64) -> f64 {
    let z = x * x;
    let p = [S5, S4, S3, S2, S1].into_iter().fold(S6, |p, c| z.mul_add(p, c));
    (z * x).mul_add(p, x)
}

fn cos_small(x: f64, high_word: i32) -> f64 {
    let z = x * x;
    let p = [C5, C4, C3, C2, C1].into_iter().fold(C6, |p, c| z.mul_add(p, c));
    let q = match high_word {
        ..=0x3fd3_3333 => 0.0,
        0x3fe9_0001.. => 0.28125,
        _ => with_hi(0.0, high_word - 0x0020_0000),
    };
    (1.0 - q) - ((0.5 * z - q) - (z * z) * p)
}

pub fn strict_sin(x: f64) -> f64 {
    let ix = hi(x) & 0x7fff_ffff;
    if ix <= PIO4_HI {
        return strict_kernel_sin(x, None);
    }
    if ix >= INF_HI {
        return invalid(x);
    }
    let (n, y0, y1) = rem_pio2(x, false);
    match n & 3 {
        0 => strict_kernel_sin(y0, Some(y1)),
        1 => strict_kernel_cos(y0, y1),
        2 => -strict_kernel_sin(y0, Some(y1)),
        _ => -strict_kernel_cos(y0, y1),
    }
}

pub fn strict_cos(x: f64) -> f64 {
    let ix = hi(x) & 0x7fff_ffff;
    if ix <= PIO4_HI {
        return strict_kernel_cos(x, 0.0);
    }
    if ix >= INF_HI {
        return invalid(x);
    }
    let (n, y0, y1) = rem_pio2(x, false);
    match n & 3 {
        0 => strict_kernel_cos(y0, y1),
        1 => -strict_kernel_sin(y0, Some(y1)),
        2 => -strict_kernel_cos(y0, y1),
        _ => strict_kernel_sin(y0, Some(y1)),
    }
}

/// `quadrant_shift` is 0 for sin and 1 for cos: `cos(x) = sin(x + pi/2)`.
fn hotspot_sin_cos(x: f64, quadrant_shift: i32) -> f64 {
    let ix = hi(x) & 0x7fff_ffff;
    let is_cos = quadrant_shift == 1;
    if ix < TINY_HI {
        return if is_cos { 1.0 } else { x };
    }
    if ix <= PIO4_HI {
        return if is_cos { cos_small(x, ix) } else { sin_small(x) };
    }
    if ix >= INF_HI {
        return f64::from_bits(0x7ff0_0000_0000_0001);
    }
    let (n, y0, y1) = rem_pio2(x, true);
    let quadrant = n.wrapping_add(quadrant_shift);
    let r = if quadrant & 1 == 0 { kernel_sin(y0, Some(y1), true) } else { hotspot_kernel_cos(y0, y1, ix) };
    if quadrant & 2 == 0 {
        r
    } else {
        -r
    }
}

pub fn hotspot_sin(x: f64) -> f64 {
    hotspot_sin_cos(x, 0)
}

pub fn hotspot_cos(x: f64) -> f64 {
    hotspot_sin_cos(x, 1)
}
