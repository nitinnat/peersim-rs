/*
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunSoft, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 */

//! `Math.sin` and `Math.cos` of JDK 21 on aarch64: Netlib's algorithm, with rounding choices
//! found by comparing outputs with the JDK. See docs/LICENSING.md.

use crate::bits::pow2;
use std::f64::consts::FRAC_PI_2;

const SIN: [f64; 6] = [
    -1.66666666666666324348e-01,
    8.33333333332248946124e-03,
    -1.98412698298579493134e-04,
    2.75573137070700676789e-06,
    -2.50507602534068634195e-08,
    1.58969099521155010221e-10,
];
const COS: [f64; 6] = [
    4.16666666666666019037e-02,
    -1.38888888888741095749e-03,
    2.48015872894767294178e-05,
    -2.75573143513906633035e-07,
    2.08757232129817482790e-09,
    -1.13596475577881948265e-11,
];

const TWO_OVER_PI_BITS: f64 = 6.36619772367581382433e-01;
const PIO2_1: f64 = 1.57079632673412561417e+00;
const PIO2_1_TAIL: f64 = 6.07710050650619224932e-11;
/// (next 33 bits of pi/2, remainder, exponent loss above which the stage is needed)
const PIO2_STAGES: [(f64, f64, i32); 2] = [
    (6.07710050630396597660e-11, 2.02226624879595063154e-21, 16),
    (2.02226624871116645580e-21, 8.47842766036889956997e-32, 49),
];

const PIO2_CHUNKS: [f64; 5] = [
    1.57079625129699707031e+00,
    7.54978941586159635335e-08,
    5.39030252995776476554e-15,
    3.28200341580791294123e-22,
    1.27065575308067607349e-29,
];
const TWO_OVER_PI: [i64; 66] = [
    0xa2f983, 0x6e4e44, 0x1529fc, 0x2757d1, 0xf534dd, 0xc0db62, 0x95993c, 0x439041,
    0xfe5163, 0xabdebb, 0xc561b7, 0x246e3a, 0x424dd2, 0xe00649, 0x2eea09, 0xd1921c,
    0xfe1deb, 0x1cb129, 0xa73ee8, 0x8235f5, 0x2ebb44, 0x84e99c, 0x7026b4, 0x5f7e41,
    0x3991d6, 0x398353, 0x39f49c, 0x845f8b, 0xbdf928, 0x3b1ff8, 0x97ffde, 0x05980f,
    0xef2f11, 0x8b5a0a, 0x6d1f6d, 0x367ecf, 0x27cb09, 0xb74f46, 0x3f669e, 0x5fea2d,
    0x7527ba, 0xc7ebe5, 0xf17b3d, 0x0739f7, 0x8a5292, 0xea6bfb, 0x5fb11f, 0x8d5d08,
    0x560330, 0x46fc7b, 0x6babf0, 0xcfbc20, 0x9af436, 0x1da9e3, 0x91615e, 0xe61b08,
    0x659985, 0x5f14a0, 0x68408d, 0xffd880, 0x4d7327, 0x310606, 0x1556ca, 0x73a8c9,
    0x60e27b, 0xc08c6b,
];

const CHUNK: i64 = (1 << 24) - 1;
const HIGH_WORD_PIO4: u32 = 0x3fe921fb;
const HIGH_WORD_MEDIUM_MAX: u32 = 0x413921fb;
const TINY: f64 = 1.0 / (1u64 << 27) as f64;

pub fn sin(x: f64) -> f64 {
    if high_word(x) <= HIGH_WORD_PIO4 {
        return sin_small(x);
    }
    if !x.is_finite() {
        return non_finite();
    }
    let (quadrant, r, tail) = reduce(x.abs());
    let y = quadrant_sin(quadrant, r, tail);
    if x < 0.0 { -y } else { y }
}

pub fn cos(x: f64) -> f64 {
    if high_word(x) <= HIGH_WORD_PIO4 {
        return cos_small(x);
    }
    if !x.is_finite() {
        return non_finite();
    }
    let (quadrant, r, tail) = reduce(x.abs());
    quadrant_sin(quadrant + 1, r, tail)
}

/// The JDK returns this signalling NaN for infinities and for every NaN payload.
fn non_finite() -> f64 {
    f64::from_bits(0x7ff0000000000001)
}

fn high_word(x: f64) -> u32 {
    (x.abs().to_bits() >> 32) as u32
}

fn exponent(x: f64) -> i32 {
    (high_word(x) >> 20) as i32 - 1023
}

fn horner(coefficients: &[f64], z: f64) -> f64 {
    coefficients.iter().rev().copied().reduce(|p, c| z.mul_add(p, c)).unwrap()
}

fn sin_small(x: f64) -> f64 {
    if x.abs() < TINY {
        return x;
    }
    let z = x * x;
    (z * x).mul_add(horner(&SIN, z), x)
}

fn cos_small(x: f64) -> f64 {
    if x.abs() < TINY {
        return 1.0;
    }
    let q = match high_word(x) {
        ..=0x3fd33333 => 0.0,
        hi @ ..=0x3fe90000 => f64::from_bits(u64::from(hi - 0x00200000) << 32),
        _ => 0.28125,
    };
    cos_kernel(x, 0.0, q)
}

fn quadrant_sin(quadrant: i32, r: f64, tail: f64) -> f64 {
    // The cosine offset follows the unreduced argument, so it is always the |x| > 0.78125 value.
    let y = if quadrant & 1 == 0 { sin_kernel(r, tail) } else { cos_kernel(r, tail, 0.28125) };
    if quadrant & 2 == 0 { y } else { -y }
}

/// Every multiply-add is fused. Unlike Netlib, tiny `x` gets no early return.
fn sin_kernel(x: f64, tail: f64) -> f64 {
    let z = x * x;
    let v = z * x;
    let correction = (-v).mul_add(horner(&SIN[1..], z), 0.5 * tail);
    x - (-v).mul_add(SIN[0], z.mul_add(correction, -tail))
}

/// Groups the polynomial as `(z * z) * p`, fused with a separately rounded `x * tail`.
fn cos_kernel(x: f64, tail: f64, q: f64) -> f64 {
    let z = x * x;
    let r = (z * z).mul_add(horner(&COS, z), -(x * tail));
    (1.0 - q) - ((0.5 * z - q) - r)
}

fn reduce(x: f64) -> (i32, f64, f64) {
    if high_word(x) <= HIGH_WORD_MEDIUM_MAX { reduce_medium(x) } else { reduce_large(x) }
}

/// Cody-Waite with separately rounded products.
fn reduce_medium(x: f64) -> (i32, f64, f64) {
    let n = (x * TWO_OVER_PI_BITS + 0.5).trunc();
    let mut r = x - n * PIO2_1;
    let mut w = n * PIO2_1_TAIL;
    // The no-cancellation shortcut includes n == 32, where Netlib stops at 31.
    if n > 32.0 || high_word(x) == high_word(n * FRAC_PI_2) {
        for (head, tail, max_loss) in PIO2_STAGES {
            if exponent(x) - exponent(r - w) <= max_loss {
                break;
            }
            let previous = r;
            let product = n * head;
            r = previous - product;
            w = n * tail - ((previous - r) - product);
        }
    }
    let y = r - w;
    (n as i32, y, (r - y) - w)
}

/// Payne-Hanek on 24-bit digits.
fn reduce_large(x: f64) -> (i32, f64, f64) {
    let e0 = exponent(x) - 23;
    let mantissa = (x.to_bits() & ((1 << 52) - 1) | 1 << 52) as i64;
    let chunks = [mantissa >> 29, mantissa >> 5 & CHUNK, mantissa << 19 & CHUNK];
    let skip = ((e0 - 3) / 24).max(0);
    let scale = e0 - 24 * (skip + 1);

    let mut len = 5;
    let (n, negate, digits) = loop {
        let (n, negate, digits) = nearest_multiple(product_digits(chunks, skip as usize, len), scale);
        let needed = 5 + leading_zeros(&digits).saturating_sub(1);
        if needed <= len {
            break (n, negate, digits);
        }
        len = needed;
    };

    let first = leading_zeros(&digits);
    let scaled: Vec<f64> = (first..digits.len())
        .map(|i| digits[i] as f64 * pow2(scale + 24 - 24 * i as i32))
        .collect();
    let (y, tail) = times_pio2(&scaled);
    if negate { (n, -y, -tail) } else { (n, y, tail) }
}

fn leading_zeros(digits: &[i64]) -> usize {
    digits.iter().take_while(|&&d| d == 0).count()
}

/// Most significant first; index 0 is left free for the overflow of the leading digit.
fn product_digits(chunks: [i64; 3], skip: usize, len: usize) -> Vec<i64> {
    let mut digits = vec![0; len + 1];
    for i in 0..len {
        digits[i + 1] = (0..=(skip + i).min(2)).map(|j| chunks[j] * TWO_OVER_PI[skip + i - j]).sum();
    }
    for i in (2..=len).rev() {
        digits[i - 1] += digits[i] >> 24;
        digits[i] &= CHUNK;
    }
    digits
}

/// Splits off the nearest integer (mod 8), leaving the magnitude of the signed remainder.
fn nearest_multiple(mut digits: Vec<i64>, scale: i32) -> (i32, bool, Vec<i64>) {
    let point = 24 - scale;
    let head = digits[1] << 24 | digits[2];
    let mut fraction = head & ((1 << point) - 1);
    let mut n = (head >> point & 7) as i32;
    let negate = fraction >> (point - 1) == 1;
    if negate {
        n += 1;
        let mut borrow = 0;
        for d in digits[3..].iter_mut().rev() {
            let v = borrow - *d;
            *d = v & CHUNK;
            borrow = v >> 24;
        }
        fraction = (1 << point) - fraction + borrow;
    }
    digits[0] = fraction >> 48;
    digits[1] = fraction >> 24 & CHUNK;
    digits[2] = fraction & CHUNK;
    (n, negate, digits)
}

fn times_pio2(digits: &[f64]) -> (f64, f64) {
    let terms: Vec<f64> = (0..digits.len())
        .map(|i| PIO2_CHUNKS.iter().zip(digits[..=i].iter().rev()).fold(0.0, |sum, (p, d)| sum + p * d))
        .collect();
    let y = terms.iter().rev().fold(0.0, |sum, t| sum + t);
    (y, terms[1..].iter().fold(terms[0] - y, |sum, t| sum + t))
}
