//! Exact decimal numbers.
//!
//! LDraw files are text, and reviewers care about the exact digits. Every number
//! is therefore stored as an integer mantissa and a decimal scale, never as a
//! float. Rounding is done on the decimal digits (half away from zero), so
//! `0.0005` rounded to 3 places is always `0.001`, never `0` because of binary
//! representation error.

use std::fmt;
use std::str::FromStr;

/// Largest scale kept. Anything finer is rounded when parsed.
const MAX_SCALE: u32 = 30;

/// An exact decimal number: `mantissa / 10^scale`, always normalised
/// (no trailing zeros in the mantissa, and zero has scale 0), so derived
/// equality and hashing compare values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Dec {
    m: i128,
    s: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecError;

impl fmt::Display for DecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a valid number")
    }
}

impl std::error::Error for DecError {}

fn pow10(e: u32) -> Option<i128> {
    10i128.checked_pow(e)
}

/// Divide by 10^e, rounding half away from zero.
fn div_round(m: i128, e: u32) -> i128 {
    if e == 0 {
        return m;
    }
    let Some(d) = pow10(e) else { return 0 };
    let q = m / d;
    let r = (m % d).abs();
    if r >= d - r { q + m.signum() } else { q }
}

impl Dec {
    pub const ZERO: Dec = Dec { m: 0, s: 0 };
    pub const ONE: Dec = Dec { m: 1, s: 0 };

    fn new(mut m: i128, mut s: u32) -> Dec {
        if m == 0 {
            return Dec::ZERO;
        }
        while s > 0 && m % 10 == 0 {
            m /= 10;
            s -= 1;
        }
        Dec { m, s }
    }

    pub fn from_int(v: i64) -> Dec {
        Dec::new(v as i128, 0)
    }

    /// Nearest decimal with at most `places` decimals. Returns `None` for
    /// non-finite or absurdly large values.
    pub fn from_f64(v: f64, places: u32) -> Option<Dec> {
        if !v.is_finite() || v.abs() > 1e30 {
            return None;
        }
        format!("{:.*}", places.min(MAX_SCALE) as usize, v).parse().ok()
    }

    /// Number of digits after the decimal point (trailing zeros not counted).
    pub fn decimals(&self) -> u32 {
        self.s
    }

    pub fn is_zero(&self) -> bool {
        self.m == 0
    }

    pub fn is_negative(&self) -> bool {
        self.m < 0
    }

    /// The value times 10^`places` as a whole number, when that is exact and
    /// fits (a quick key for comparing numbers to that many decimals).
    pub fn to_fixed(&self, places: u32) -> Option<i64> {
        if self.s > places {
            return None;
        }
        let m = self.m.checked_mul(10i128.checked_pow(places - self.s)?)?;
        i64::try_from(m).ok()
    }

    pub fn to_f64(&self) -> f64 {
        // Both operands exact in f64 -> a single correctly rounded division.
        if self.m.unsigned_abs() < (1u128 << 53) && self.s <= 22 {
            self.m as f64 / 10f64.powi(self.s as i32)
        } else {
            self.to_string().parse().unwrap_or(f64::NAN)
        }
    }

    /// Round to at most `places` decimals, half away from zero.
    pub fn round(&self, places: u32) -> Dec {
        if self.s <= places { *self } else { Dec::new(div_round(self.m, self.s - places), places) }
    }

    pub fn neg(&self) -> Dec {
        Dec { m: -self.m, s: self.s }
    }

    /// Floating-point noise cut off, as LDPE does: in a number with six or
    /// more decimals, a run of four `0`s or four `9`s with more digits after
    /// it ends the number there (`1.20000004` -> `1.2`, `0.99999996` -> `1`).
    /// Anything else is left alone.
    pub fn denoise(&self) -> Dec {
        let s = self.s as usize;
        if s < 6 {
            return *self;
        }
        let digits = self.m.unsigned_abs().to_string();
        let frac = if digits.len() < s { format!("{}{digits}", "0".repeat(s - digits.len())) } else { digits[digits.len() - s..].to_string() };
        let b = frac.as_bytes();
        for k in 0..s - 4 {
            let run = &b[k..k + 4];
            if run.iter().all(|&c| c == b'0') || run.iter().all(|&c| c == b'9') {
                return self.round(k as u32);
            }
        }
        *self
    }
}

impl FromStr for Dec {
    type Err = DecError;

    fn from_str(t: &str) -> Result<Dec, DecError> {
        let b = t.as_bytes();
        let mut i = 0;
        let mut neg = false;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            neg = b[i] == b'-';
            i += 1;
        }
        let mut m: i128 = 0;
        let mut scale: i64 = 0;
        let mut digits = 0;
        let mut point = false;
        // Digits beyond what i128 holds are dropped (and rounded) instead of failing.
        let mut dropped_first: Option<u8> = None;
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_digit() {
                digits += 1;
                if dropped_first.is_none() && m < i128::MAX / 100 {
                    m = m * 10 + (c - b'0') as i128;
                    if point {
                        scale += 1;
                    }
                } else {
                    if dropped_first.is_none() {
                        dropped_first = Some(c - b'0');
                    }
                    if !point {
                        scale -= 1;
                    }
                }
            } else if c == b'.' && !point {
                point = true;
            } else {
                break;
            }
            i += 1;
        }
        if digits == 0 {
            return Err(DecError);
        }
        if dropped_first.is_some_and(|d| d >= 5) {
            m += 1;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            i += 1;
            let mut eneg = false;
            if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                eneg = b[i] == b'-';
                i += 1;
            }
            let start = i;
            let mut e: i64 = 0;
            while i < b.len() && b[i].is_ascii_digit() {
                e = (e * 10 + (b[i] - b'0') as i64).min(1000);
                i += 1;
            }
            if i == start {
                return Err(DecError);
            }
            scale -= if eneg { -e } else { e };
        }
        if i != b.len() {
            return Err(DecError);
        }
        if neg {
            m = -m;
        }
        if scale < 0 {
            let p = pow10((-scale) as u32).ok_or(DecError)?;
            m = m.checked_mul(p).ok_or(DecError)?;
            scale = 0;
        }
        let mut s = scale as u64;
        if s > MAX_SCALE as u64 {
            let extra = (s - MAX_SCALE as u64).min(100) as u32;
            m = div_round(m, extra);
            s = MAX_SCALE as u64;
        }
        Ok(Dec::new(m, s as u32))
    }
}

impl fmt::Display for Dec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.s == 0 {
            return write!(f, "{}", self.m);
        }
        let digits = self.m.unsigned_abs().to_string();
        let s = self.s as usize;
        let padded = if digits.len() <= s { format!("{}{}", "0".repeat(s + 1 - digits.len()), digits) } else { digits };
        let (int, frac) = padded.split_at(padded.len() - s);
        if self.m < 0 {
            f.write_str("-")?;
        }
        write!(f, "{int}.{frac}")
    }
}

impl serde::Serialize for Dec {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Dec {
        s.parse().unwrap()
    }

    #[test]
    fn parses_and_prints_canonically() {
        for (input, out) in [
            ("0", "0"),
            ("-0", "0"),
            ("-0.000", "0"),
            ("+1", "1"),
            ("1.500", "1.5"),
            (".5", "0.5"),
            ("-.25", "-0.25"),
            ("5.", "5"),
            ("0.0001", "0.0001"),
            ("-12.340", "-12.34"),
            ("1e3", "1000"),
            ("1.5E-3", "0.0015"),
            ("1e-005", "0.00001"),
        ] {
            assert_eq!(d(input).to_string(), out, "{input}");
        }
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "-", ".", "1.2.3", "abc", "1e", "1x", "0x10", "--1"] {
            assert!(bad.parse::<Dec>().is_err(), "{bad}");
        }
    }

    #[test]
    fn rounds_half_away_from_zero_exactly() {
        assert_eq!(d("0.0005").round(3), d("0.001"));
        assert_eq!(d("-0.0005").round(3), d("-0.001"));
        assert_eq!(d("0.00049999").round(3), Dec::ZERO);
        // Float noise.
        assert_eq!(d("1.20000004").denoise(), d("1.2"));
        assert_eq!(d("0.99999996").denoise(), d("1"));
        assert_eq!(d("-0.12399996").denoise(), d("-0.124"));
        assert_eq!(d("0.70710678").denoise(), d("0.70710678"));
        assert_eq!(d("10.00005").denoise(), d("10.00005"), "too few decimals to be noise");
        assert_eq!(d("2.5000001").denoise(), d("2.5"));
        assert_eq!(d("2.675").round(2), d("2.68")); // 2.675 is 2.67499.. as f64
        assert_eq!(d("1.23").round(5), d("1.23"));
        assert_eq!(d("9.9996").round(3), d("10"));
    }

    #[test]
    fn equality_ignores_trailing_zeros() {
        assert_eq!(d("1.10"), d("1.1"));
        assert_eq!(d("1.10").decimals(), 1);
    }

    #[test]
    fn converts_to_f64() {
        assert_eq!(d("0.1").to_f64(), 0.1);
        assert_eq!(d("-123.456").to_f64(), -123.456);
        assert_eq!(Dec::from_f64(0.1 + 0.2, 4).unwrap(), d("0.3"));
    }

    #[test]
    fn long_inputs_do_not_fail() {
        let x = d("0.12345678901234567890123456789012345678901234567890");
        // Rounded to 30 places; the 30th digit is 0, so 29 remain.
        assert_eq!(x.to_string(), "0.12345678901234567890123456789");
        // Integers beyond i128 are not LDraw data; they are rejected, not wrapped.
        assert!("123456789012345678901234567890123456789012".parse::<Dec>().is_err());
    }
}
