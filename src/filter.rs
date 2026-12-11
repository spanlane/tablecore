//! TanStack v9 built-in column and global filtering engine with single-pass
//! filter-value pre-normalization and a per-row pass matrix for self-excluding faceting.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::column::{ColumnDef, CustomFilterFn, FilterStrategy, TableOptions};
use crate::state::{ColumnFiltersState, FilterValue};
use crate::value::{CellValue, canonical_f64};

/// Pre-normalized filter value computed once per active filter before scanning rows.
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedFilterValue {
    /// Lowercased string needle for case-insensitive text filters.
    TextLower(String),
    /// Exact string needle for case-sensitive text filters.
    TextExact(String),
    /// Single numeric target for relational filters.
    Number(f64),
    /// Inclusive numeric range `(min, max)` with open endpoints mapped to `(-inf, +inf)`
    /// and reversed endpoints swapped.
    NumberRange(f64, f64),
    /// Open-ended numeric range `(Option<min>, Option<max>)` for `Between`/`BetweenInclusive`.
    OptionalNumberRange(Option<f64>, Option<f64>),
    /// Inclusive millisecond timestamp range `(min_ms, max_ms)` with open endpoints mapped
    /// to `(i64::MIN, i64::MAX)` and reversed endpoints swapped.
    DateRange(i64, i64),
    /// Boolean flag (e.g. `Empty` / `NotEmpty`).
    Bool(bool),
    /// List of target cell values for array filters.
    List(Vec<CellValue>),
    /// Unmodified raw filter value.
    Raw(FilterValue),
}

/// Per-row boolean pass outcomes for each active column filter (`0..K`) and optional
/// global filter (`__global__`), enabling `O(N)` self-excluding faceting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterPassMatrix {
    row_count: usize,
    column_ids: Vec<String>,
    /// Row-major flat buffer of length `row_count * column_ids.len()`.
    column_passes: Vec<bool>,
    /// Per-row global filter pass outcomes when a global filter is active.
    global_passes: Option<Vec<bool>>,
}

impl FilterPassMatrix {
    /// Creates an empty pass matrix where all `row_count` rows pass (no active filters).
    #[inline]
    pub fn all_pass(row_count: usize) -> Self {
        Self {
            row_count,
            column_ids: Vec::new(),
            column_passes: Vec::new(),
            global_passes: None,
        }
    }

    /// Total number of rows represented by this matrix.
    #[inline]
    pub fn row_count(&self) -> usize {
        self.row_count
    }

    /// Active column filter IDs in slot order (`0..K`).
    #[inline]
    pub fn active_column_ids(&self) -> &[String] {
        &self.column_ids
    }

    /// Returns `true` if a global filter was active when this matrix was computed.
    #[inline]
    pub fn has_global_filter(&self) -> bool {
        self.global_passes.is_some()
    }

    /// Returns `true` if `row_idx` passes all active filters except the optionally excluded
    /// column filter and/or global filter.
    pub fn passes_excluding(
        &self,
        row_idx: usize,
        excluded_column_id: Option<&str>,
        exclude_global: bool,
    ) -> bool {
        if row_idx >= self.row_count {
            return false;
        }

        if !exclude_global
            && let Some(global) = &self.global_passes
            && !global[row_idx]
        {
            return false;
        }

        let k = self.column_ids.len();
        if k == 0 {
            return true;
        }

        let row_offset = row_idx * k;
        for (slot, col_id) in self.column_ids.iter().enumerate() {
            if excluded_column_id == Some(col_id.as_str()) {
                continue;
            }
            if !self.column_passes[row_offset + slot] {
                return false;
            }
        }

        true
    }

    /// Returns `true` if `row_idx` passes every active filter.
    #[inline]
    pub fn passes_all(&self, row_idx: usize) -> bool {
        self.passes_excluding(row_idx, None, false)
    }

    /// Returns whether `row_idx` passed the filter for `column_id`, or `None` if no filter
    /// was active for that column.
    pub fn column_pass(&self, row_idx: usize, column_id: &str) -> Option<bool> {
        if row_idx >= self.row_count {
            return None;
        }
        let slot = self.column_ids.iter().position(|id| id == column_id)?;
        Some(self.column_passes[row_idx * self.column_ids.len() + slot])
    }

    /// Returns whether `row_idx` passed the global filter, or `None` if no global filter
    /// was active.
    #[inline]
    pub fn global_pass(&self, row_idx: usize) -> Option<bool> {
        self.global_passes.as_ref()?.get(row_idx).copied()
    }
}

/// Output of [`evaluate_filters`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilteredResult {
    /// Original row indices that passed all active column and global filters.
    pub indices: Vec<usize>,
    /// Per-row filter pass matrix for `O(N)` self-excluding faceting.
    pub pass_matrix: FilterPassMatrix,
}

/// Returns `true` if `value` should be automatically treated as inactive/removed for `strategy`.
///
/// Auto-removes:
/// - Blank text (`""`)
/// - Empty `List`
/// - Open-both-ends `NumberRange(None, None)` (or `NaN` endpoints) and `DateRange(None, None)`
/// - `Bool(false)` for `Empty` / `NotEmpty`
/// - `Number(NaN)`
/// - Empty `Custom("")`
pub fn auto_remove_filter_value<T>(strategy: &FilterStrategy<T>, value: &FilterValue) -> bool {
    match value {
        FilterValue::Text(s) => s.is_empty(),
        FilterValue::List(items) => items.is_empty(),
        FilterValue::NumberRange(min, max) => {
            min.is_none_or(f64::is_nan) && max.is_none_or(f64::is_nan)
        }
        FilterValue::DateRange(min, max) => min.is_none() && max.is_none(),
        FilterValue::Bool(false) => {
            matches!(strategy, FilterStrategy::Empty | FilterStrategy::NotEmpty)
        }
        FilterValue::Bool(true) => false,
        FilterValue::Number(n) => n.is_nan(),
        FilterValue::Custom(s) => s.is_empty(),
    }
}

/// Pre-normalizes `value` once for `strategy` before scanning rows.
///
/// - Lowercases string needles once for case-insensitive text strategies.
/// - Normalizes open endpoints and swaps reversed `[max, min]` numeric/date ranges once.
pub fn resolve_filter_value<T>(
    strategy: &FilterStrategy<T>,
    value: &FilterValue,
) -> ResolvedFilterValue {
    match strategy {
        FilterStrategy::IncludesString
        | FilterStrategy::EqualsString
        | FilterStrategy::StartsWith
        | FilterStrategy::EndsWith => {
            ResolvedFilterValue::TextLower(filter_value_to_string(value).to_lowercase())
        }
        FilterStrategy::IncludesStringSensitive | FilterStrategy::EqualsStringSensitive => {
            ResolvedFilterValue::TextExact(filter_value_to_string(value))
        }
        FilterStrategy::InNumberRange => {
            let (raw_min, raw_max) = match value {
                FilterValue::NumberRange(min, max) => (*min, *max),
                FilterValue::Number(n) => (Some(*n), Some(*n)),
                _ => (None, None),
            };
            let mut min = match raw_min {
                Some(v) if !v.is_nan() => v,
                _ => f64::NEG_INFINITY,
            };
            let mut max = match raw_max {
                Some(v) if !v.is_nan() => v,
                _ => f64::INFINITY,
            };
            if min > max {
                core::mem::swap(&mut min, &mut max);
            }
            ResolvedFilterValue::NumberRange(min, max)
        }
        FilterStrategy::InDateRange => {
            let (raw_min, raw_max) = match value {
                FilterValue::DateRange(min, max) => (*min, *max),
                FilterValue::NumberRange(min, max) => (
                    min.filter(|v| v.is_finite()).map(|v| v as i64),
                    max.filter(|v| v.is_finite()).map(|v| v as i64),
                ),
                FilterValue::Number(n) if n.is_finite() => (Some(*n as i64), Some(*n as i64)),
                _ => (None, None),
            };
            let mut min = raw_min.unwrap_or(i64::MIN);
            let mut max = raw_max.unwrap_or(i64::MAX);
            if min > max {
                core::mem::swap(&mut min, &mut max);
            }
            ResolvedFilterValue::DateRange(min, max)
        }
        FilterStrategy::Between | FilterStrategy::BetweenInclusive => {
            let (raw_min, raw_max) = match value {
                FilterValue::NumberRange(min, max) => (
                    min.filter(|v| !v.is_nan()),
                    max.filter(|v| !v.is_nan()),
                ),
                FilterValue::Number(n) if !n.is_nan() => (Some(*n), Some(*n)),
                _ => (None, None),
            };
            ResolvedFilterValue::OptionalNumberRange(raw_min, raw_max)
        }
        FilterStrategy::GreaterThan
        | FilterStrategy::GreaterThanOrEqual
        | FilterStrategy::LessThan
        | FilterStrategy::LessThanOrEqual => match value {
            FilterValue::Number(n) => ResolvedFilterValue::Number(*n),
            FilterValue::Text(s) => {
                let trimmed = s.trim();
                if let Ok(n) = trimmed.parse::<f64>()
                    && !n.is_nan()
                {
                    ResolvedFilterValue::Number(n)
                } else {
                    ResolvedFilterValue::TextLower(trimmed.to_lowercase())
                }
            }
            _ => ResolvedFilterValue::Raw(value.clone()),
        },
        FilterStrategy::Empty | FilterStrategy::NotEmpty => match value {
            FilterValue::Bool(b) => ResolvedFilterValue::Bool(*b),
            _ => ResolvedFilterValue::Bool(true),
        },
        FilterStrategy::ArrHas
        | FilterStrategy::ArrIncludes
        | FilterStrategy::ArrIncludesSome
        | FilterStrategy::ArrIncludesAll => match value {
            FilterValue::List(items) => ResolvedFilterValue::List(items.clone()),
            _ => ResolvedFilterValue::Raw(value.clone()),
        },
        FilterStrategy::Auto
        | FilterStrategy::Equals
        | FilterStrategy::WeakEquals
        | FilterStrategy::Custom(_) => ResolvedFilterValue::Raw(value.clone()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuiltInFilterKind {
    IncludesString,
    IncludesStringSensitive,
    EqualsString,
    EqualsStringSensitive,
    StartsWith,
    EndsWith,
    Equals,
    WeakEquals,
    Empty,
    NotEmpty,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
    Between,
    BetweenInclusive,
    InNumberRange,
    InDateRange,
    ArrHas,
    ArrIncludes,
    ArrIncludesSome,
    ArrIncludesAll,
}

impl BuiltInFilterKind {
    fn to_strategy<T>(self) -> FilterStrategy<T> {
        match self {
            Self::IncludesString => FilterStrategy::IncludesString,
            Self::IncludesStringSensitive => FilterStrategy::IncludesStringSensitive,
            Self::EqualsString => FilterStrategy::EqualsString,
            Self::EqualsStringSensitive => FilterStrategy::EqualsStringSensitive,
            Self::StartsWith => FilterStrategy::StartsWith,
            Self::EndsWith => FilterStrategy::EndsWith,
            Self::Equals => FilterStrategy::Equals,
            Self::WeakEquals => FilterStrategy::WeakEquals,
            Self::Empty => FilterStrategy::Empty,
            Self::NotEmpty => FilterStrategy::NotEmpty,
            Self::GreaterThan => FilterStrategy::GreaterThan,
            Self::GreaterThanOrEqual => FilterStrategy::GreaterThanOrEqual,
            Self::LessThan => FilterStrategy::LessThan,
            Self::LessThanOrEqual => FilterStrategy::LessThanOrEqual,
            Self::Between => FilterStrategy::Between,
            Self::BetweenInclusive => FilterStrategy::BetweenInclusive,
            Self::InNumberRange => FilterStrategy::InNumberRange,
            Self::InDateRange => FilterStrategy::InDateRange,
            Self::ArrHas => FilterStrategy::ArrHas,
            Self::ArrIncludes => FilterStrategy::ArrIncludes,
            Self::ArrIncludesSome => FilterStrategy::ArrIncludesSome,
            Self::ArrIncludesAll => FilterStrategy::ArrIncludesAll,
        }
    }
}

fn resolve_auto_filter_kind<T>(
    col: &ColumnDef<T>,
    data: &[T],
    value: &FilterValue,
) -> BuiltInFilterKind {
    match value {
        FilterValue::NumberRange(_, _) => BuiltInFilterKind::InNumberRange,
        FilterValue::DateRange(_, _) => BuiltInFilterKind::InDateRange,
        FilterValue::Bool(_) => BuiltInFilterKind::Equals,
        FilterValue::Number(_) => BuiltInFilterKind::Equals,
        FilterValue::Text(_) => BuiltInFilterKind::IncludesString,
        FilterValue::List(_) => {
            if let Some(acc) = &col.accessor {
                for row in data {
                    let v = acc(row);
                    if !v.is_null() {
                        return if matches!(v, CellValue::List(_)) {
                            BuiltInFilterKind::ArrIncludes
                        } else {
                            BuiltInFilterKind::ArrHas
                        };
                    }
                }
            }
            BuiltInFilterKind::ArrHas
        }
        FilterValue::Custom(_) => BuiltInFilterKind::WeakEquals,
    }
}

fn strategy_to_builtin<T>(
    strategy: &FilterStrategy<T>,
    col: Option<&ColumnDef<T>>,
    data: &[T],
    value: &FilterValue,
) -> Option<BuiltInFilterKind> {
    Some(match strategy {
        FilterStrategy::Auto => match col {
            Some(c) => resolve_auto_filter_kind(c, data, value),
            None => match value {
                FilterValue::NumberRange(_, _) => BuiltInFilterKind::InNumberRange,
                FilterValue::DateRange(_, _) => BuiltInFilterKind::InDateRange,
                FilterValue::Bool(_) | FilterValue::Number(_) => BuiltInFilterKind::Equals,
                FilterValue::List(_) => BuiltInFilterKind::ArrHas,
                FilterValue::Text(_) => BuiltInFilterKind::IncludesString,
                FilterValue::Custom(_) => BuiltInFilterKind::WeakEquals,
            },
        },
        FilterStrategy::IncludesString => BuiltInFilterKind::IncludesString,
        FilterStrategy::IncludesStringSensitive => BuiltInFilterKind::IncludesStringSensitive,
        FilterStrategy::EqualsString => BuiltInFilterKind::EqualsString,
        FilterStrategy::EqualsStringSensitive => BuiltInFilterKind::EqualsStringSensitive,
        FilterStrategy::StartsWith => BuiltInFilterKind::StartsWith,
        FilterStrategy::EndsWith => BuiltInFilterKind::EndsWith,
        FilterStrategy::Equals => BuiltInFilterKind::Equals,
        FilterStrategy::WeakEquals => BuiltInFilterKind::WeakEquals,
        FilterStrategy::Empty => BuiltInFilterKind::Empty,
        FilterStrategy::NotEmpty => BuiltInFilterKind::NotEmpty,
        FilterStrategy::GreaterThan => BuiltInFilterKind::GreaterThan,
        FilterStrategy::GreaterThanOrEqual => BuiltInFilterKind::GreaterThanOrEqual,
        FilterStrategy::LessThan => BuiltInFilterKind::LessThan,
        FilterStrategy::LessThanOrEqual => BuiltInFilterKind::LessThanOrEqual,
        FilterStrategy::Between => BuiltInFilterKind::Between,
        FilterStrategy::BetweenInclusive => BuiltInFilterKind::BetweenInclusive,
        FilterStrategy::InNumberRange => BuiltInFilterKind::InNumberRange,
        FilterStrategy::InDateRange => BuiltInFilterKind::InDateRange,
        FilterStrategy::ArrHas => BuiltInFilterKind::ArrHas,
        FilterStrategy::ArrIncludes => BuiltInFilterKind::ArrIncludes,
        FilterStrategy::ArrIncludesSome => BuiltInFilterKind::ArrIncludesSome,
        FilterStrategy::ArrIncludesAll => BuiltInFilterKind::ArrIncludesAll,
        FilterStrategy::Custom(_) => return None,
    })
}

fn filter_value_to_string(value: &FilterValue) -> String {
    match value {
        FilterValue::Text(s) | FilterValue::Custom(s) => s.clone(),
        FilterValue::Bool(b) => {
            if *b {
                String::from("true")
            } else {
                String::from("false")
            }
        }
        FilterValue::Number(n) => canonical_f64(*n).to_string(),
        FilterValue::NumberRange(min, max) => {
            let mut out = String::new();
            if let Some(a) = min {
                out.push_str(&canonical_f64(*a).to_string());
            }
            out.push(',');
            if let Some(b) = max {
                out.push_str(&canonical_f64(*b).to_string());
            }
            out
        }
        FilterValue::DateRange(min, max) => {
            let mut out = String::new();
            if let Some(a) = min {
                out.push_str(&a.to_string());
            }
            out.push(',');
            if let Some(b) = max {
                out.push_str(&b.to_string());
            }
            out
        }
        FilterValue::List(items) => CellValue::List(items.clone()).to_display_string(),
    }
}

fn cell_equals(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Null, CellValue::Null) => true,
        (CellValue::Bool(x), CellValue::Bool(y)) => x == y,
        (CellValue::Int(x), CellValue::Int(y)) => x == y,
        (CellValue::Float(x), CellValue::Float(y)) => {
            !x.is_nan() && !y.is_nan() && canonical_f64(*x) == canonical_f64(*y)
        }
        (CellValue::Int(_), CellValue::Float(y)) => {
            !y.is_nan() && a.cmp_basic(b) == Ordering::Equal
        }
        (CellValue::Float(x), CellValue::Int(_)) => {
            !x.is_nan() && a.cmp_basic(b) == Ordering::Equal
        }
        (CellValue::TimestampMs(x), CellValue::TimestampMs(y)) => x == y,
        (CellValue::Text(x), CellValue::Text(y)) => x == y,
        (CellValue::List(x), CellValue::List(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(l, r)| cell_equals(l, r))
        }
        _ => false,
    }
}

fn cell_strict_equals_filter(cell: &CellValue, filter: &FilterValue) -> bool {
    match (cell, filter) {
        (CellValue::Text(s), FilterValue::Text(t)) => s == t,
        (CellValue::Bool(a), FilterValue::Bool(b)) => a == b,
        (CellValue::Int(_), FilterValue::Number(n)) => {
            !n.is_nan() && cell.cmp_basic(&CellValue::Float(*n)) == Ordering::Equal
        }
        (CellValue::Float(f), FilterValue::Number(n)) => {
            !f.is_nan() && !n.is_nan() && canonical_f64(*f) == canonical_f64(*n)
        }
        (CellValue::TimestampMs(ms), FilterValue::Number(n)) => {
            !n.is_nan() && CellValue::Int(*ms).cmp_basic(&CellValue::Float(*n)) == Ordering::Equal
        }
        (CellValue::List(items), FilterValue::List(target)) => {
            items.len() == target.len()
                && items
                    .iter()
                    .zip(target.iter())
                    .all(|(l, r)| cell_equals(l, r))
        }
        _ => false,
    }
}

fn cell_weak_equals_filter(cell: &CellValue, filter: &FilterValue) -> bool {
    if cell_strict_equals_filter(cell, filter) {
        return true;
    }
    if cell.is_null() {
        return false;
    }

    // Attempt numeric equivalence (e.g. Int(42) == Text("42") or Text("42") == Number(42.0)).
    let cell_num = match cell {
        CellValue::Text(s) => s.trim().parse::<f64>().ok().filter(|v| !v.is_nan()),
        _ => cell.as_f64().filter(|v| !v.is_nan()),
    };
    let filter_num = match filter {
        FilterValue::Number(n) if !n.is_nan() => Some(*n),
        FilterValue::Text(s) | FilterValue::Custom(s) => {
            s.trim().parse::<f64>().ok().filter(|v| !v.is_nan())
        }
        _ => None,
    };
    if let (Some(a), Some(b)) = (cell_num, filter_num) {
        return canonical_f64(a) == canonical_f64(b);
    }

    cell.to_display_string() == filter_value_to_string(filter)
}

fn cell_to_numeric_for_order(cell: &CellValue) -> Option<f64> {
    match cell {
        CellValue::Text(s) => s.trim().parse::<f64>().ok().filter(|v| !v.is_nan()),
        _ => cell.as_f64().filter(|v| !v.is_nan()),
    }
}

fn compare_relational(cell: &CellValue, resolved: &ResolvedFilterValue) -> Option<Ordering> {
    if cell.is_null() {
        return None;
    }
    match resolved {
        ResolvedFilterValue::Number(target) => {
            if target.is_nan() {
                return None;
            }
            let cell_num = cell_to_numeric_for_order(cell)?;
            canonical_f64(cell_num).partial_cmp(&canonical_f64(*target))
        }
        ResolvedFilterValue::TextLower(target) => {
            let cell_str = cell.to_display_string().trim().to_lowercase();
            Some(cell_str.cmp(target))
        }
        _ => None,
    }
}

/// Evaluates a single built-in filter strategy against `cell` using a pre-resolved filter value.
fn match_builtin(kind: BuiltInFilterKind, cell: &CellValue, resolved: &ResolvedFilterValue) -> bool {
    match kind {
        BuiltInFilterKind::IncludesString => {
            if cell.is_null() {
                return false;
            }
            let ResolvedFilterValue::TextLower(needle) = resolved else {
                return false;
            };
            cell.to_display_string().to_lowercase().contains(needle.as_str())
        }
        BuiltInFilterKind::IncludesStringSensitive => {
            if cell.is_null() {
                return false;
            }
            let ResolvedFilterValue::TextExact(needle) = resolved else {
                return false;
            };
            cell.to_display_string().contains(needle.as_str())
        }
        BuiltInFilterKind::EqualsString => {
            if cell.is_null() {
                return false;
            }
            let ResolvedFilterValue::TextLower(needle) = resolved else {
                return false;
            };
            cell.to_display_string().to_lowercase() == *needle
        }
        BuiltInFilterKind::EqualsStringSensitive => {
            if cell.is_null() {
                return false;
            }
            let ResolvedFilterValue::TextExact(needle) = resolved else {
                return false;
            };
            cell.to_display_string() == *needle
        }
        BuiltInFilterKind::StartsWith => {
            if cell.is_null() {
                return false;
            }
            let ResolvedFilterValue::TextLower(needle) = resolved else {
                return false;
            };
            cell.to_display_string()
                .to_lowercase()
                .starts_with(needle.as_str())
        }
        BuiltInFilterKind::EndsWith => {
            if cell.is_null() {
                return false;
            }
            let ResolvedFilterValue::TextLower(needle) = resolved else {
                return false;
            };
            cell.to_display_string()
                .to_lowercase()
                .ends_with(needle.as_str())
        }
        BuiltInFilterKind::Equals => match resolved {
            ResolvedFilterValue::Raw(val) => cell_strict_equals_filter(cell, val),
            _ => false,
        },
        BuiltInFilterKind::WeakEquals => match resolved {
            ResolvedFilterValue::Raw(val) => cell_weak_equals_filter(cell, val),
            _ => false,
        },
        BuiltInFilterKind::Empty => {
            if matches!(resolved, ResolvedFilterValue::Bool(false)) {
                return true;
            }
            cell.is_empty_value()
        }
        BuiltInFilterKind::NotEmpty => {
            if matches!(resolved, ResolvedFilterValue::Bool(false)) {
                return true;
            }
            !cell.is_empty_value()
        }
        BuiltInFilterKind::GreaterThan => {
            compare_relational(cell, resolved) == Some(Ordering::Greater)
        }
        BuiltInFilterKind::GreaterThanOrEqual => matches!(
            compare_relational(cell, resolved),
            Some(Ordering::Greater | Ordering::Equal)
        ),
        BuiltInFilterKind::LessThan => compare_relational(cell, resolved) == Some(Ordering::Less),
        BuiltInFilterKind::LessThanOrEqual => matches!(
            compare_relational(cell, resolved),
            Some(Ordering::Less | Ordering::Equal)
        ),
        BuiltInFilterKind::Between | BuiltInFilterKind::BetweenInclusive => {
            let inclusive = kind == BuiltInFilterKind::BetweenInclusive;
            let ResolvedFilterValue::OptionalNumberRange(min, max) = resolved else {
                return false;
            };
            let Some(val) = cell.as_f64().filter(|v| !v.is_nan()) else {
                return false;
            };
            if let Some(lo) = *min {
                let passes_min = if inclusive { val >= lo } else { val > lo };
                if !passes_min {
                    return false;
                }
            }
            let Some(hi) = *max else {
                return true;
            };
            if let Some(lo) = *min
                && lo > hi
            {
                return true;
            }
            if inclusive { val <= hi } else { val < hi }
        }
        BuiltInFilterKind::InNumberRange => {
            let ResolvedFilterValue::NumberRange(min, max) = resolved else {
                return false;
            };
            let Some(val) = cell.as_f64().filter(|v| !v.is_nan()) else {
                return false;
            };
            val >= *min && val <= *max
        }
        BuiltInFilterKind::InDateRange => {
            let ResolvedFilterValue::DateRange(min, max) = resolved else {
                return false;
            };
            let ts = match cell {
                CellValue::TimestampMs(ms) => *ms,
                CellValue::Int(i) => *i,
                _ => return false,
            };
            ts >= *min && ts <= *max
        }
        BuiltInFilterKind::ArrHas => match resolved {
            ResolvedFilterValue::List(items) => items.iter().any(|item| cell_equals(cell, item)),
            ResolvedFilterValue::Raw(val) => cell_strict_equals_filter(cell, val),
            _ => false,
        },
        BuiltInFilterKind::ArrIncludes => match cell {
            CellValue::List(arr) => match resolved {
                ResolvedFilterValue::List(items) => items
                    .iter()
                    .any(|item| arr.iter().any(|el| cell_equals(el, item))),
                ResolvedFilterValue::Raw(val) => {
                    arr.iter().any(|el| cell_strict_equals_filter(el, val))
                }
                _ => false,
            },
            CellValue::Text(s) => match resolved {
                ResolvedFilterValue::List(items) => items
                    .iter()
                    .any(|item| s.contains(&item.to_display_string())),
                ResolvedFilterValue::Raw(FilterValue::Text(needle)) => s.contains(needle.as_str()),
                _ => false,
            },
            _ => false,
        },
        BuiltInFilterKind::ArrIncludesSome => {
            let CellValue::List(arr) = cell else {
                return false;
            };
            match resolved {
                ResolvedFilterValue::List(items) => items
                    .iter()
                    .any(|item| arr.iter().any(|el| cell_equals(el, item))),
                _ => false,
            }
        }
        BuiltInFilterKind::ArrIncludesAll => {
            let CellValue::List(arr) = cell else {
                return false;
            };
            match resolved {
                ResolvedFilterValue::List(items) => items
                    .iter()
                    .all(|item| arr.iter().any(|el| cell_equals(el, item))),
                _ => false,
            }
        }
    }
}

enum PreparedColumnFilter<'a, T> {
    BuiltIn {
        column: &'a ColumnDef<T>,
        kind: BuiltInFilterKind,
        resolved: ResolvedFilterValue,
    },
    Custom {
        func: &'a CustomFilterFn<T>,
        raw_value: FilterValue,
    },
}

impl<T> PreparedColumnFilter<'_, T> {
    #[inline]
    fn matches(&self, row: &T) -> bool {
        match self {
            Self::BuiltIn {
                column,
                kind,
                resolved,
            } => {
                let cell = match &column.accessor {
                    Some(acc) => acc(row),
                    None => CellValue::Null,
                };
                match_builtin(*kind, &cell, resolved)
            }
            Self::Custom { func, raw_value } => func(row, raw_value),
        }
    }
}

enum PreparedGlobalFilter<'a, T> {
    BuiltIn {
        columns: Vec<&'a ColumnDef<T>>,
        kind: BuiltInFilterKind,
        resolved: ResolvedFilterValue,
    },
    Custom {
        func: &'a CustomFilterFn<T>,
        raw_value: FilterValue,
    },
}

impl<T> PreparedGlobalFilter<'_, T> {
    #[inline]
    fn matches(&self, row: &T) -> bool {
        match self {
            Self::BuiltIn {
                columns,
                kind,
                resolved,
            } => columns.iter().any(|col| {
                let cell = match &col.accessor {
                    Some(acc) => acc(row),
                    None => CellValue::Null,
                };
                match_builtin(*kind, &cell, resolved)
            }),
            Self::Custom { func, raw_value } => func(row, raw_value),
        }
    }
}

/// Evaluates all active column filters (AND-combined) and the optional global filter
/// (OR-matched across globally filterable leaf columns, AND-combined with column filters).
///
/// - Respects `col.can_column_filter(options)` and `col.can_global_filter(options)`.
/// - Auto-removes blank/empty filter values via [`auto_remove_filter_value`].
/// - Pre-normalizes each filter value once via [`resolve_filter_value`].
/// - Records per-row pass outcomes in [`FilterPassMatrix`] for `O(N)` self-excluding faceting.
pub fn evaluate_filters<T>(
    data: &[T],
    columns: &[ColumnDef<T>],
    column_filters: &ColumnFiltersState,
    global_filter: Option<&str>,
    options: &TableOptions<T>,
) -> FilteredResult {
    let row_count = data.len();

    // Prepare active column filters.
    let mut column_ids: Vec<String> = Vec::new();
    let mut prepared_columns: Vec<PreparedColumnFilter<'_, T>> = Vec::new();

    for filter in column_filters {
        let Some(col) = ColumnDef::find_column(columns, &filter.id) else {
            continue;
        };
        if !col.can_column_filter(options) {
            continue;
        }
        if auto_remove_filter_value(&col.filter_strategy, &filter.value) {
            continue;
        }

        match &col.filter_strategy {
            FilterStrategy::Custom(func) => {
                column_ids.push(filter.id.clone());
                prepared_columns.push(PreparedColumnFilter::Custom {
                    func,
                    raw_value: filter.value.clone(),
                });
            }
            strategy => {
                if let Some(kind) = strategy_to_builtin(strategy, Some(col), data, &filter.value) {
                    let resolved_strategy: FilterStrategy<T> = kind.to_strategy();
                    if auto_remove_filter_value(&resolved_strategy, &filter.value) {
                        continue;
                    }
                    let resolved = resolve_filter_value(&resolved_strategy, &filter.value);
                    column_ids.push(filter.id.clone());
                    prepared_columns.push(PreparedColumnFilter::BuiltIn {
                        column: col,
                        kind,
                        resolved,
                    });
                }
            }
        }
    }

    // Prepare optional global filter.
    let prepared_global: Option<PreparedGlobalFilter<'_, T>> =
        if options.enable_global_filter
            && let Some(query) = global_filter
            && !query.is_empty()
        {
            let filter_val = FilterValue::Text(String::from(query));
            if auto_remove_filter_value(&options.global_filter_strategy, &filter_val) {
                None
            } else {
                let leaf_cols: Vec<&ColumnDef<T>> = ColumnDef::leaf_columns(columns)
                    .into_iter()
                    .filter(|col| col.can_global_filter(options))
                    .collect();
                if leaf_cols.is_empty() {
                    None
                } else {
                    match &options.global_filter_strategy {
                        FilterStrategy::Custom(func) => Some(PreparedGlobalFilter::Custom {
                            func,
                            raw_value: filter_val,
                        }),
                        strategy => {
                            let kind = strategy_to_builtin(strategy, None, data, &filter_val)
                                .unwrap_or(BuiltInFilterKind::IncludesString);
                            let resolved_strategy: FilterStrategy<T> = kind.to_strategy();
                            let resolved = resolve_filter_value(&resolved_strategy, &filter_val);
                            Some(PreparedGlobalFilter::BuiltIn {
                                columns: leaf_cols,
                                kind,
                                resolved,
                            })
                        }
                    }
                }
            }
        } else {
            None
        };

    // Fast path: no active filters.
    if prepared_columns.is_empty() && prepared_global.is_none() {
        return FilteredResult {
            indices: (0..row_count).collect(),
            pass_matrix: FilterPassMatrix::all_pass(row_count),
        };
    }

    let k = prepared_columns.len();
    let mut column_passes = if k > 0 {
        vec![false; row_count * k]
    } else {
        Vec::new()
    };
    let mut global_passes = prepared_global.as_ref().map(|_| vec![false; row_count]);
    let mut indices = Vec::with_capacity(row_count);

    for (row_idx, row) in data.iter().enumerate() {
        let mut passes_all = true;

        if k > 0 {
            let row_offset = row_idx * k;
            for (slot, filter) in prepared_columns.iter().enumerate() {
                let passed = filter.matches(row);
                column_passes[row_offset + slot] = passed;
                if !passed {
                    passes_all = false;
                }
            }
        }

        if let (Some(global_filter), Some(global_vec)) =
            (prepared_global.as_ref(), global_passes.as_mut())
        {
            let passed = global_filter.matches(row);
            global_vec[row_idx] = passed;
            if !passed {
                passes_all = false;
            }
        }

        if passes_all {
            indices.push(row_idx);
        }
    }

    FilteredResult {
        indices,
        pass_matrix: FilterPassMatrix {
            row_count,
            column_ids,
            column_passes,
            global_passes,
        },
    }
}
