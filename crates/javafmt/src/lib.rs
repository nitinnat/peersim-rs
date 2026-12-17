//! Java's `double`/`float` text conversions as on JDK 21: `Double.toString`,
//! `Float.toString` and `Double.parseDouble`.

use std::fmt;
use std::str::FromStr;

/// Displays as `Double.toString` would.
#[derive(Clone, Copy, Debug)]
pub struct JavaDouble(pub f64);

/// Displays as `Float.toString` would.
#[derive(Clone, Copy, Debug)]
pub struct JavaFloat(pub f32);

pub fn double_to_string(v: f64) -> String {
    JavaDouble(v).to_string()
}

pub fn float_to_string(v: f32) -> String {
    JavaFloat(v).to_string()
}

impl fmt::Display for JavaDouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_java(f, self.0)
    }
}

impl fmt::Display for JavaFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_java(f, self.0)
    }
}

/// The decimal Java prints for a finite `v`, as `[-]d.ddde[-]x` with at least two digits.
///
/// Rust's `{:e}` gives the shortest decimal that rounds to `v`, and of those the closest to
/// `v`. That is Java's choice too, with two exceptions handled here.
fn java_decimal<T: fmt::LowerExp + FromStr + PartialEq>(v: T) -> String {
    let shortest = format!("{v:e}");
    let Some((_, frac)) = shortest.split_once('e').and_then(|(mantissa, _)| mantissa.split_once('.')) else {
        // Java never prints one digit: it takes the two-digit decimal closest to `v`. That is
        // the digit and a zero except for a few subnormals (4.9E-324, where Rust has 5e-324).
        return format!("{v:.1e}");
    };
    // When `v` is exactly halfway between two shortest decimals (2^-25 is
    // 2.98023223876953125E-8) Java takes the one with the even last digit and Rust the upper.
    // No value has more than 767 significant digits, so the last format below is exact.
    let one_more = format!("{v:.*e}", frac.len() + 1);
    let (mantissa, exp) = one_more.split_once('e').unwrap();
    if let Some(lower) = mantissa.strip_suffix('5') {
        let lower_is_even = (lower.as_bytes()[lower.len() - 1] - b'0') % 2 == 0;
        if lower_is_even && format!("{v:.766e}").split_once('e').unwrap().0.trim_end_matches('0') == mantissa {
            let lower = format!("{lower}e{exp}");
            if lower.parse().ok() == Some(v) {
                return lower;
            }
        }
    }
    shortest
}

/// Lays the decimal out by Java's rules: plain notation for 1e-3 <= |v| < 1e7, else
/// `d.dddE[-]x`, and always at least one digit on each side of the point.
fn write_java<T: fmt::LowerExp + FromStr + PartialEq>(out: &mut fmt::Formatter<'_>, v: T) -> fmt::Result {
    let decimal = java_decimal(v);
    let Some((mantissa, exp)) = decimal.split_once('e') else {
        return out.write_str(match decimal.as_str() {
            "inf" => "Infinity",
            "-inf" => "-Infinity",
            _ => "NaN",
        });
    };
    let exp: i32 = exp.parse().unwrap();
    let (int, frac) = mantissa.split_once('.').unwrap();
    let frac = if frac == "0" { "" } else { frac };
    if !(-3..7).contains(&exp) {
        return write!(out, "{int}.{}E{exp}", if frac.is_empty() { "0" } else { frac });
    }
    if exp < 0 {
        // `int` carries the sign, which has to come before the leading zeros.
        let (sign, int) = int.split_at(int.len() - 1);
        return write!(out, "{sign}0.{:0<1$}{int}{frac}", "", (-exp - 1) as usize);
    }
    let exp = exp as usize;
    if frac.len() > exp {
        write!(out, "{int}{}.{}", &frac[..exp], &frac[exp..])
    } else {
        write!(out, "{int}{frac:0<exp$}.0")
    }
}

/// `Double.parseDouble` threw `NumberFormatException`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseDoubleError;

impl fmt::Display for ParseDoubleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a Java double literal")
    }
}

impl std::error::Error for ParseDoubleError {}

/// `Double.parseDouble`: accepts exactly the strings Java accepts and returns the same value.
///
/// Unlike `str::parse::<f64>` this trims characters up to U+0020 from both ends, takes a
/// trailing `f`, `F`, `d` or `D` and hexadecimal literals (`0x1.8p3`), and knows only the
/// exact spellings `NaN` and `Infinity` (no `inf`, `nan` or other capitalisation).
pub fn parse_double(s: &str) -> Result<f64, ParseDoubleError> {
    let (negative, body) = split_sign(s.trim_matches(|c: char| c <= ' '));
    let magnitude = match body {
        "NaN" => return Ok(f64::NAN),
        "Infinity" => f64::INFINITY,
        _ => match body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            Some(hex) => parse_hex(hex)?,
            None => parse_decimal(body)?,
        },
    };
    Ok(if negative { -magnitude } else { magnitude })
}

const SUFFIXES: [char; 4] = ['f', 'F', 'd', 'D'];

fn split_sign(s: &str) -> (bool, &str) {
    match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    }
}

fn all_digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_decimal(s: &str) -> Result<f64, ParseDoubleError> {
    let s = s.strip_suffix(SUFFIXES).unwrap_or(s);
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(split_sign(exponent).1)),
        None => (s, None),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if !all_digits(int)
        || !all_digits(frac)
        || int.len() + frac.len() == 0
        || exponent.is_some_and(|e| e.is_empty() || !all_digits(e))
    {
        return Err(ParseDoubleError);
    }
    // Both languages round the decimal correctly, so only the grammar needed checking.
    s.parse().map_err(|_| ParseDoubleError)
}

/// The part of a hexadecimal literal after `0x`, rounded to nearest-even.
fn parse_hex(s: &str) -> Result<f64, ParseDoubleError> {
    let s = s.strip_suffix(SUFFIXES).unwrap_or(s);
    let (mantissa, exponent) = s.split_once(['p', 'P']).ok_or(ParseDoubleError)?;
    let (negative_exponent, exponent) = split_sign(exponent);
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(int) || !hex(frac) || int.len() + frac.len() == 0 || exponent.is_empty() || !all_digits(exponent) {
        return Err(ParseDoubleError);
    }

    // The value is (m + a fraction that `sticky` says is non-zero) * 2^e.
    const HUGE: i64 = 1 << 40;
    let exponent = exponent.parse().map_or(HUGE, |e: i64| e.min(HUGE));
    let mut e = if negative_exponent { -exponent } else { exponent } - 4 * frac.len() as i64;
    let mut m = 0u64;
    let mut sticky = false;
    for digit in int.chars().chain(frac.chars()).map(|c| c.to_digit(16).unwrap() as u64) {
        if m >> 60 == 0 {
            m = m << 4 | digit;
        } else {
            sticky |= digit != 0;
            e += 4;
        }
    }
    if m == 0 {
        return Ok(0.0);
    }
    e += 63 - m.leading_zeros() as i64;
    m <<= m.leading_zeros();
    // Now the value is in [2^e, 2^(e+1)) with its leading bit at the top of `m`.
    if e > 1023 {
        return Ok(f64::INFINITY);
    }
    let precision = if e >= -1022 { 53 } else { 53 - (-1022 - e) };
    if precision < 0 {
        return Ok(0.0);
    }
    let (kept, dropped) = if precision == 0 { (0, m) } else { (m >> (64 - precision), m << precision) };
    const HALF: u64 = 1 << 63;
    let round_up = dropped > HALF || dropped == HALF && (sticky || kept & 1 == 1);
    let significand = kept + round_up as u64;
    // A carry out of the significand lands in the exponent field, which is what it should do.
    Ok(f64::from_bits(if e >= -1022 { ((e + 1022) as u64) << 52 } else { 0 } + significand))
}
