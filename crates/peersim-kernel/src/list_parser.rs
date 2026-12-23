//! `peersim.util.StringListParser`.
//!
//! Expression evaluation (GroupJep in the original) and Java number formatting are the
//! caller's: atoms go through an evaluator, and generated values come back unformatted.

use std::fmt;

/// What the original needs from the `Number` an expression evaluates to.
pub trait JepNumber {
    fn is_null(&self) -> bool {
        false
    }
    /// Whether the Java value is a `BigInteger`.
    fn is_integer(&self) -> bool;
    /// Java `longValue()`.
    fn long_value(&self) -> i64;
    /// Java `doubleValue()`.
    fn double_value(&self) -> f64;
}

/// A ready-made [`JepNumber`] for integers that fit a `long`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Int(i64),
    Double(f64),
}

impl JepNumber for Number {
    fn is_integer(&self) -> bool {
        matches!(self, Number::Int(_))
    }

    fn long_value(&self) -> i64 {
        match *self {
            Number::Int(i) => i,
            Number::Double(d) => d as i64,
        }
    }

    fn double_value(&self) -> f64 {
        match *self {
            Number::Int(i) => i as f64,
            Number::Double(d) => d,
        }
    }
}

/// One element of the result; Java returns `"" + value` for the generated ones.
#[derive(Debug, Clone, PartialEq)]
pub enum ListItem {
    Literal(String),
    Long(i64),
    Double(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ListError<E> {
    /// Java: `IllegalArgumentException`, see `Display`.
    Format(String),
    /// An error raised while evaluating an expression.
    Eval(E),
    /// An expression returned null; Java dereferences it after evaluating the full range.
    NullExpression,
    /// More than [`MAX_ITEMS`] values. The original has no limit and never returns from
    /// ranges that do not terminate (zero step, factor 1, wrap-around).
    TooLong,
}

impl<E: fmt::Display> fmt::Display for ListError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ListError::Format(item) => write!(
                f,
                "Element {item}should be formatted as <start>:<stop> or <value>"
            ),
            ListError::Eval(e) => e.fmt(f),
            ListError::NullExpression => write!(f, "java.lang.NullPointerException"),
            ListError::TooLong => write!(f, "range list longer than {MAX_ITEMS} elements"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for ListError<E> {}

pub const MAX_ITEMS: usize = 1 << 20;

/// `String.split` for a single-character separator.
fn java_split(s: &str, sep: char) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split(sep).collect();
    if parts.len() > 1 {
        while parts.last() == Some(&"") {
            parts.pop();
        }
    }
    parts
}

pub fn parse_list<N: JepNumber, E>(
    s: &str,
    compat_1_0_5: bool,
    mut eval: impl FnMut(&str) -> Result<N, E>,
) -> Result<Vec<ListItem>, ListError<E>> {
    let mut list = Vec::new();
    for item in java_split(s, ',') {
        match java_split(item, ':')[..] {
            [_] => list.push(ListItem::Literal(item.to_owned())),
            [start, stop] => parse_range(&mut list, start, stop, compat_1_0_5, &mut eval)?,
            _ => return Err(ListError::Format(item.to_owned())),
        }
    }
    Ok(list)
}

/// The `|` before a step. The original takes the first half of a `||` for one.
fn step_separator(stop: &str, compat_1_0_5: bool) -> Option<usize> {
    if compat_1_0_5 {
        return stop.find('|');
    }
    let bytes = stop.as_bytes();
    (0..bytes.len()).find(|&i| {
        bytes[i] == b'|' && bytes.get(i + 1) != Some(&b'|') && (i == 0 || bytes[i - 1] != b'|')
    })
}

/// The relative error that floating-point arithmetic may leave in a range. It is less than
/// the distance between two decimals of 15 digits.
const ROUNDING: f64 = 4.0 * f64::EPSILON;

/// The number of digits after the point in the shortest decimal form.
fn decimals(x: f64) -> usize {
    x.to_string().split_once('.').map_or(0, |(_, digits)| digits.len())
}

/// Removes the error of a result that has at most this many decimals. No `f64` needs more
/// than 340 of them. Adding 0 turns -0 into 0.
fn round_to(x: f64, decimals: usize) -> f64 {
    format!("{x:.*}", decimals.min(340)).parse::<f64>().unwrap() + 0.0
}

fn parse_range<N: JepNumber, E>(
    list: &mut Vec<ListItem>,
    start: &str,
    stop: &str,
    compat_1_0_5: bool,
    eval: &mut impl FnMut(&str) -> Result<N, E>,
) -> Result<(), ListError<E>> {
    let mut eval = |s| eval(s).map_err(ListError::Eval);
    let vstart = eval(start)?;
    let (vstop, vinc, sum) = if let Some(pos) = stop.find("|*") {
        (eval(&stop[..pos])?, Some(eval(&stop[pos + 2..])?), false)
    } else if let Some(pos) = step_separator(stop, compat_1_0_5) {
        (eval(&stop[..pos])?, Some(eval(&stop[pos + 1..])?), true)
    } else {
        (eval(stop)?, None, true)
    };
    if vstart.is_null() || vstop.is_null() || vinc.as_ref().is_some_and(JepNumber::is_null) {
        return Err(ListError::NullExpression);
    }
    let mut push = |item| {
        list.push(item);
        if list.len() > MAX_ITEMS {
            Err(ListError::TooLong)
        } else {
            Ok(())
        }
    };
    if vstart.is_integer() && vinc.as_ref().is_none_or(N::is_integer) {
        // The original truncates a fractional stop, so -3:-1.5 runs past it to -1, and
        // 1:4.35*100, which is 434.99999999999994, misses 435.
        let stop = if compat_1_0_5 || vstop.is_integer() {
            vstop.long_value()
        } else {
            let (stop, nearest) = (vstop.double_value(), vstop.double_value().round());
            if (stop - nearest).abs() <= (ROUNDING * stop.abs()).min(0.25) {
                nearest as i64
            } else {
                stop.floor() as i64
            }
        };
        let inc = vinc.map_or(1, |v| v.long_value());
        let mut i = vstart.long_value();
        while i <= stop {
            push(ListItem::Long(i))?;
            i = if sum {
                i.wrapping_add(inc)
            } else {
                i.wrapping_mul(inc)
            };
        }
    } else {
        let (stop, inc) = (vstop.double_value(), vinc.map_or(1.0, |v| v.double_value()));
        let start = vstart.double_value();
        let mut i = start;
        if compat_1_0_5 {
            while i <= stop {
                push(ListItem::Double(i))?;
                i = if sum { i + inc } else { i * inc };
            }
            return Ok(());
        }
        let (start_decimals, inc_decimals) = (decimals(start), decimals(inc));
        for k in 1.. {
            let next = if sum {
                round_to(inc.mul_add(k as f64, start), start_decimals.max(inc_decimals))
            } else {
                round_to(i * inc, start_decimals + k * inc_decimals)
            };
            // the error of a repeated product grows with every factor
            let rounding = if sum { ROUNDING } else { ROUNDING.max(k as f64 * f64::EPSILON) };
            let slack = rounding * start.abs().max(stop.abs());
            if (i - stop).abs() <= slack.min((next - i).abs() / 4.0) {
                i = stop;
            }
            if i > stop || stop.is_nan() {
                break;
            }
            push(ListItem::Double(i))?;
            i = next;
        }
    }
    Ok(())
}
