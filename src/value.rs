//! Typed cell values and canonical facet keys with strict total ordering.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Canonicalizes an `f64` for total ordering and facet key deduplication:
/// - `-0.0` is normalized to `+0.0`.
/// - All `NaN` bit patterns are normalized to canonical `f64::NAN`.
#[inline]
pub(crate) fn canonical_f64(value: f64) -> f64 {
    if value.is_nan() {
        f64::NAN
    } else if value == 0.0 {
        0.0_f64
    } else {
        value
    }
}

/// Compares an `i64` and an `f64` by their exact mathematical value,
/// ordering canonical `NaN` strictly greater than all finite numbers and `+inf`.
#[inline]
fn cmp_i64_f64(i: i64, f: f64) -> Ordering {
    if f.is_nan() {
        return Ordering::Less;
    }
    let f = canonical_f64(f);
    // `-2^63` is exact in IEEE-754 f64.
    const MIN_I64_F64: f64 = -9_223_372_036_854_775_808.0_f64;
    // `2^63` is exact in IEEE-754 f64 (strictly greater than i64::MAX).
    const MAX_I64_PLUS_ONE_F64: f64 = 9_223_372_036_854_775_808.0_f64;

    if f < MIN_I64_F64 {
        return Ordering::Greater;
    }
    if f >= MAX_I64_PLUS_ONE_F64 {
        return Ordering::Less;
    }

    let trunc = f as i64;
    match i.cmp(&trunc) {
        Ordering::Equal => (trunc as f64).total_cmp(&f),
        ord => ord,
    }
}

/// Typed cell value produced by column accessors for sorting, filtering, and faceting.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CellValue {
    /// Missing or null value.
    Null,
    /// Boolean value.
    Bool(bool),
    /// Signed 64-bit integer value.
    Int(i64),
    /// 64-bit floating-point value.
    Float(f64),
    /// UTF-8 text value.
    Text(String),
    /// Unix timestamp in milliseconds.
    TimestampMs(i64),
    /// List of nested cell values.
    List(Vec<CellValue>),
}

impl CellValue {
    /// Converts the value into a human-readable display string.
    pub fn to_display_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => {
                if *b {
                    String::from("true")
                } else {
                    String::from("false")
                }
            }
            Self::Int(i) => i.to_string(),
            Self::Float(f) => canonical_f64(*f).to_string(),
            Self::Text(s) => s.clone(),
            Self::TimestampMs(ms) => ms.to_string(),
            Self::List(items) => {
                let mut out = String::new();
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&item.to_display_string());
                }
                out
            }
        }
    }

    /// Returns the numeric representation if this value is `Int`, `Float`, or `TimestampMs`.
    #[inline]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Float(f) => Some(*f),
            Self::TimestampMs(ms) => Some(*ms as f64),
            Self::Null | Self::Bool(_) | Self::Text(_) | Self::List(_) => None,
        }
    }

    /// Returns the millisecond timestamp if this value is `TimestampMs`, `Int`, or finite `Float`.
    #[inline]
    pub fn as_timestamp_ms(&self) -> Option<i64> {
        match self {
            Self::TimestampMs(ms) => Some(*ms),
            Self::Int(i) => Some(*i),
            Self::Float(f) if f.is_finite() => Some(*f as i64),
            _ => None,
        }
    }

    /// Returns `true` if this value is [`CellValue::Null`].
    #[inline]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Returns `true` if this value is `Null`, whitespace-only `Text`, or an empty `List`.
    #[inline]
    pub fn is_empty_value(&self) -> bool {
        match self {
            Self::Null => true,
            Self::Text(s) => s.trim().is_empty(),
            Self::List(items) => items.is_empty(),
            Self::Bool(_) | Self::Int(_) | Self::Float(_) | Self::TimestampMs(_) => false,
        }
    }

    #[inline]
    fn type_rank(&self) -> u8 {
        match self {
            Self::Null => 0,
            Self::Bool(_) => 1,
            Self::Int(_) | Self::Float(_) => 2,
            Self::TimestampMs(_) => 3,
            Self::Text(_) => 4,
            Self::List(_) => 5,
        }
    }

    /// Strict total ordering across all `CellValue` variants.
    ///
    /// - Normalizes `-0.0` to `+0.0` and orders canonical `NaN` consistently via `f64::total_cmp`.
    /// - Compares `Int` and `Float` by exact mathematical value so reflexivity, antisymmetry,
    ///   and transitivity hold across all mixed numeric inputs.
    pub fn cmp_basic(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Null, Self::Null) => Ordering::Equal,
            (Self::Bool(a), Self::Bool(b)) => a.cmp(b),
            (Self::Int(a), Self::Int(b)) => a.cmp(b),
            (Self::Float(a), Self::Float(b)) => canonical_f64(*a).total_cmp(&canonical_f64(*b)),
            (Self::Int(a), Self::Float(b)) => cmp_i64_f64(*a, *b),
            (Self::Float(a), Self::Int(b)) => cmp_i64_f64(*b, *a).reverse(),
            (Self::TimestampMs(a), Self::TimestampMs(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::List(a), Self::List(b)) => {
                for (x, y) in a.iter().zip(b.iter()) {
                    let ord = x.cmp_basic(y);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                a.len().cmp(&b.len())
            }
            _ => self.type_rank().cmp(&other.type_rank()),
        }
    }
}

impl From<bool> for CellValue {
    #[inline]
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i8> for CellValue {
    #[inline]
    fn from(value: i8) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<i16> for CellValue {
    #[inline]
    fn from(value: i16) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<i32> for CellValue {
    #[inline]
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<i64> for CellValue {
    #[inline]
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<isize> for CellValue {
    #[inline]
    fn from(value: isize) -> Self {
        Self::Int(value as i64)
    }
}

impl From<u8> for CellValue {
    #[inline]
    fn from(value: u8) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<u16> for CellValue {
    #[inline]
    fn from(value: u16) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<u32> for CellValue {
    #[inline]
    fn from(value: u32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<f32> for CellValue {
    #[inline]
    fn from(value: f32) -> Self {
        Self::Float(f64::from(value))
    }
}

impl From<f64> for CellValue {
    #[inline]
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<String> for CellValue {
    #[inline]
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for CellValue {
    #[inline]
    fn from(value: &str) -> Self {
        Self::Text(String::from(value))
    }
}

impl From<Vec<CellValue>> for CellValue {
    #[inline]
    fn from(value: Vec<CellValue>) -> Self {
        Self::List(value)
    }
}

impl<T: Into<CellValue>> From<Option<T>> for CellValue {
    #[inline]
    fn from(value: Option<T>) -> Self {
        match value {
            Some(v) => v.into(),
            None => Self::Null,
        }
    }
}

/// Canonical, hashable, totally ordered key derived from [`CellValue`] for faceting.
///
/// Floating-point values are normalized so `-0.0` collapses to `+0.0` and all `NaN`
/// bit patterns collapse to canonical `f64::NAN.to_bits()`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FacetKey {
    /// Missing or null value.
    Null,
    /// Boolean value.
    Bool(bool),
    /// Signed 64-bit integer value.
    Int(i64),
    /// Canonical IEEE-754 `f64` bit pattern (`-0.0 -> +0.0`, all `NaN -> f64::NAN`).
    FloatBits(u64),
    /// UTF-8 text value.
    Text(String),
    /// Unix timestamp in milliseconds.
    TimestampMs(i64),
    /// List of nested facet keys.
    List(Vec<FacetKey>),
}

impl FacetKey {
    /// Creates a [`FacetKey::FloatBits`] with `-0.0` and `NaN` canonicalized.
    #[inline]
    pub fn from_f64(value: f64) -> Self {
        Self::FloatBits(canonical_f64(value).to_bits())
    }

    /// Converts the facet key into a human-readable display string.
    pub fn to_display_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => {
                if *b {
                    String::from("true")
                } else {
                    String::from("false")
                }
            }
            Self::Int(i) => i.to_string(),
            Self::FloatBits(bits) => canonical_f64(f64::from_bits(*bits)).to_string(),
            Self::Text(s) => s.clone(),
            Self::TimestampMs(ms) => ms.to_string(),
            Self::List(items) => {
                let mut out = String::new();
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&item.to_display_string());
                }
                out
            }
        }
    }

    #[inline]
    fn type_rank(&self) -> u8 {
        match self {
            Self::Null => 0,
            Self::Bool(_) => 1,
            Self::Int(_) => 2,
            Self::FloatBits(_) => 3,
            Self::TimestampMs(_) => 4,
            Self::Text(_) => 5,
            Self::List(_) => 6,
        }
    }
}

impl From<&CellValue> for FacetKey {
    fn from(value: &CellValue) -> Self {
        match value {
            CellValue::Null => Self::Null,
            CellValue::Bool(b) => Self::Bool(*b),
            CellValue::Int(i) => Self::Int(*i),
            CellValue::Float(f) => Self::from_f64(*f),
            CellValue::Text(s) => Self::Text(s.clone()),
            CellValue::TimestampMs(ms) => Self::TimestampMs(*ms),
            CellValue::List(items) => Self::List(items.iter().map(Self::from).collect()),
        }
    }
}

impl From<CellValue> for FacetKey {
    fn from(value: CellValue) -> Self {
        match value {
            CellValue::Null => Self::Null,
            CellValue::Bool(b) => Self::Bool(b),
            CellValue::Int(i) => Self::Int(i),
            CellValue::Float(f) => Self::from_f64(f),
            CellValue::Text(s) => Self::Text(s),
            CellValue::TimestampMs(ms) => Self::TimestampMs(ms),
            CellValue::List(items) => Self::List(items.into_iter().map(Self::from).collect()),
        }
    }
}

impl Ord for FacetKey {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Null, Self::Null) => Ordering::Equal,
            (Self::Bool(a), Self::Bool(b)) => a.cmp(b),
            (Self::Int(a), Self::Int(b)) => a.cmp(b),
            (Self::FloatBits(a), Self::FloatBits(b)) => {
                canonical_f64(f64::from_bits(*a)).total_cmp(&canonical_f64(f64::from_bits(*b)))
            }
            (Self::TimestampMs(a), Self::TimestampMs(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::List(a), Self::List(b)) => a.cmp(b),
            _ => self.type_rank().cmp(&other.type_rank()),
        }
    }
}

impl PartialOrd for FacetKey {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
