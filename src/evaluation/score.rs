//! Fixed-point Score representation bypassing IEEE 754 floating-point inaccuracies.
//!
//! Represents examination scores as signed 64-bit millimarks ($10^{-3}$ resolution).

use crate::evaluation::error::{ScoreError, ScoreParseError};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// Fixed-point score representation stored as signed 64-bit millimarks ($1\text{ point} = 1000\text{ millimarks}$).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Score(i64);

impl Score {
    /// Zero score ($0.000$ points).
    pub const ZERO: Score = Score(0);

    /// Scaling factor relating decimal points to integer millimarks.
    pub const SCALE: i64 = 1000;

    /// Lower bound on supported millimarks ($-100$ million points).
    pub const MIN_MILLIMARKS: i64 = -100_000_000_000;

    /// Upper bound on supported millimarks ($+100$ million points).
    pub const MAX_MILLIMARKS: i64 = 100_000_000_000;

    /// Maximum number of supported fractional decimal digits in configuration inputs.
    pub const MAX_DECIMAL_PLACES: usize = 3;

    /// Constructs a `Score` directly from raw millimarks, enforcing range bounds.
    pub fn try_from_millimarks(millimarks: i64) -> Result<Self, ScoreError> {
        if !(Self::MIN_MILLIMARKS..=Self::MAX_MILLIMARKS).contains(&millimarks) {
            return Err(ScoreError::OutOfRange {
                millimarks,
                min: Self::MIN_MILLIMARKS,
                max: Self::MAX_MILLIMARKS,
            });
        }
        Ok(Score(millimarks))
    }

    /// Internal/crate-only unchecked constructor for verified constants and internal arithmetic.
    pub(crate) const fn from_millimarks_unchecked(millimarks: i64) -> Self {
        Score(millimarks)
    }

    /// Returns the underlying raw millimarks as an `i64`.
    pub const fn millimarks(self) -> i64 {
        self.0
    }

    /// Returns `true` if the score is exactly zero.
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if the score is strictly positive (> 0).
    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    /// Returns `true` if the score is strictly negative (< 0).
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// Parses a decimal string using pure integer arithmetic, bypassing `f64`.
    ///
    /// # Rejection Rules
    /// - Rejects empty or whitespace-only strings with `ScoreParseError::Empty`.
    /// - Rejects inputs with more than 3 fractional decimal places with `ScoreParseError::ExcessPrecision`.
    /// - Rejects non-digit characters (other than an optional leading sign and a single decimal point).
    /// - Rejects values exceeding supported millimark bounds with `ScoreParseError::Overflow`.
    pub fn parse_ascii_decimal(s: &str) -> Result<Self, ScoreParseError> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(ScoreParseError::Empty);
        }

        let bytes = trimmed.as_bytes();
        let (is_negative, rest_idx) = match bytes[0] {
            b'-' => (true, 1),
            b'+' => (false, 1),
            _ => (false, 0),
        };

        if rest_idx >= bytes.len() {
            return Err(ScoreParseError::InvalidDigit {
                value: s.to_string(),
                character: bytes[0] as char,
                position: 0,
            });
        }

        let remaining = &trimmed[rest_idx..];
        let mut parts = remaining.split('.');
        let whole_str = parts.next().unwrap();
        let frac_str_opt = parts.next();

        // More than one decimal point is invalid
        if parts.next().is_some() {
            return Err(ScoreParseError::InvalidDigit {
                value: s.to_string(),
                character: '.',
                position: rest_idx + whole_str.len() + 1 + frac_str_opt.unwrap_or("").len(),
            });
        }

        if whole_str.is_empty() {
            return Err(ScoreParseError::InvalidDigit {
                value: s.to_string(),
                character: '.',
                position: rest_idx,
            });
        }

        // Parse whole portion using pure integer arithmetic
        let mut whole_accum: i64 = 0;
        for (i, &b) in whole_str.as_bytes().iter().enumerate() {
            if !b.is_ascii_digit() {
                return Err(ScoreParseError::InvalidDigit {
                    value: s.to_string(),
                    character: b as char,
                    position: rest_idx + i,
                });
            }
            let digit = (b - b'0') as i64;
            whole_accum = whole_accum
                .checked_mul(10)
                .and_then(|v| v.checked_add(digit))
                .ok_or_else(|| ScoreParseError::Overflow {
                    value: s.to_string(),
                })?;
        }

        // Parse fractional portion if present
        let mut frac_millimarks: i64 = 0;
        if let Some(frac_str) = frac_str_opt {
            if frac_str.is_empty() {
                // Trailing dot with no digits (e.g. "4.") is malformed
                return Err(ScoreParseError::InvalidDigit {
                    value: s.to_string(),
                    character: '.',
                    position: rest_idx + whole_str.len(),
                });
            }

            if frac_str.len() > Self::MAX_DECIMAL_PLACES {
                return Err(ScoreParseError::ExcessPrecision {
                    value: s.to_string(),
                    max_decimals: Self::MAX_DECIMAL_PLACES,
                });
            }

            let frac_bytes = frac_str.as_bytes();
            let mut frac_raw: i64 = 0;
            for (i, &b) in frac_bytes.iter().enumerate() {
                if !b.is_ascii_digit() {
                    return Err(ScoreParseError::InvalidDigit {
                        value: s.to_string(),
                        character: b as char,
                        position: rest_idx + whole_str.len() + 1 + i,
                    });
                }
                let digit = (b - b'0') as i64;
                frac_raw = frac_raw * 10 + digit;
            }

            // Scale to millimarks
            frac_millimarks = match frac_bytes.len() {
                1 => frac_raw * 100,
                2 => frac_raw * 10,
                3 => frac_raw,
                _ => unreachable!(),
            };
        }

        let whole_millimarks =
            whole_accum
                .checked_mul(Self::SCALE)
                .ok_or_else(|| ScoreParseError::Overflow {
                    value: s.to_string(),
                })?;

        let total_millimarks = whole_millimarks
            .checked_add(frac_millimarks)
            .ok_or_else(|| ScoreParseError::Overflow {
                value: s.to_string(),
            })?;

        let signed_millimarks = if is_negative {
            total_millimarks
                .checked_neg()
                .ok_or_else(|| ScoreParseError::Overflow {
                    value: s.to_string(),
                })?
        } else {
            total_millimarks
        };

        if !(Self::MIN_MILLIMARKS..=Self::MAX_MILLIMARKS).contains(&signed_millimarks) {
            return Err(ScoreParseError::Overflow {
                value: s.to_string(),
            });
        }

        Ok(Score(signed_millimarks))
    }

    /// Formats the score as a canonical 3-decimal string (e.g. `"4.000"`, `"-1.000"`, `"0.250"`).
    ///
    /// Uses `unsigned_abs()` to eliminate potential overflow on `i64::MIN` and guarantees that
    /// negative zero is always formatted cleanly as `"0.000"`.
    pub fn to_decimal_string(self) -> String {
        let sign = if self.0 < 0 { "-" } else { "" };
        let magnitude = self.0.unsigned_abs();
        let scale = Self::SCALE as u64;
        let whole = magnitude / scale;
        let frac = magnitude % scale;
        format!("{sign}{whole}.{frac:03}")
    }

    /// Checked score addition enforcing range bounds.
    pub fn checked_add(self, rhs: Self) -> Option<Self> {
        let sum = self.0.checked_add(rhs.0)?;
        if !(Self::MIN_MILLIMARKS..=Self::MAX_MILLIMARKS).contains(&sum) {
            None
        } else {
            Some(Score(sum))
        }
    }

    /// Checked score subtraction enforcing range bounds.
    pub fn checked_sub(self, rhs: Self) -> Option<Self> {
        let diff = self.0.checked_sub(rhs.0)?;
        if !(Self::MIN_MILLIMARKS..=Self::MAX_MILLIMARKS).contains(&diff) {
            None
        } else {
            Some(Score(diff))
        }
    }

    /// Checked score negation enforcing range bounds.
    pub fn checked_neg(self) -> Option<Self> {
        let neg = self.0.checked_neg()?;
        if !(Self::MIN_MILLIMARKS..=Self::MAX_MILLIMARKS).contains(&neg) {
            None
        } else {
            Some(Score(neg))
        }
    }
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_decimal_string())
    }
}

impl FromStr for Score {
    type Err = ScoreParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_ascii_decimal(s)
    }
}

impl Serialize for Score {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_decimal_string())
    }
}

impl<'de> Deserialize<'de> for Score {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ScoreVisitor;

        impl<'de> Visitor<'de> for ScoreVisitor {
            type Value = Score;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a decimal string with up to 3 decimal places (e.g. \"4.000\")")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Score::parse_ascii_decimal(v).map_err(|err| E::custom(err.to_string()))
            }
        }

        deserializer.deserialize_str(ScoreVisitor)
    }
}
