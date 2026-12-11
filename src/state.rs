//! Serializable table state slices (sorting, filtering, pagination, selection, visibility).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

use crate::value::CellValue;

/// Sort direction for a column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SortDirection {
    /// Column is not actively sorted.
    #[default]
    None,
    /// Column is sorted ascending.
    Asc,
    /// Column is sorted descending.
    Desc,
}

impl SortDirection {
    /// Advances the default sort cycle: `None -> Asc -> Desc -> None`.
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::None => Self::Asc,
            Self::Asc => Self::Desc,
            Self::Desc => Self::None,
        }
    }

    /// Returns the WAI-ARIA `aria-sort` attribute value for `<th scope="col">`.
    ///
    /// Follows the `omit_unsorted` policy: returns `None` when unsorted so the
    /// `aria-sort` attribute is omitted rather than emitting `"none"`.
    #[inline]
    pub const fn aria_sort_attr(&self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Asc => Some("ascending"),
            Self::Desc => Some("descending"),
        }
    }

    /// Returns the `data-sort` attribute value for interactive sort buttons.
    #[inline]
    pub const fn data_sort_attr(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Asc => "ascending",
            Self::Desc => "descending",
        }
    }
}

/// Active sort entry for a single column.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColumnSort {
    /// Target column ID.
    pub id: String,
    /// `true` for descending order, `false` for ascending order.
    pub desc: bool,
}

impl ColumnSort {
    /// Creates a new [`ColumnSort`].
    #[inline]
    pub fn new(id: impl Into<String>, desc: bool) -> Self {
        Self {
            id: id.into(),
            desc,
        }
    }

    /// Creates an ascending [`ColumnSort`].
    #[inline]
    pub fn asc(id: impl Into<String>) -> Self {
        Self::new(id, false)
    }

    /// Creates a descending [`ColumnSort`].
    #[inline]
    pub fn desc(id: impl Into<String>) -> Self {
        Self::new(id, true)
    }

    /// Returns the corresponding [`SortDirection`].
    #[inline]
    pub const fn direction(&self) -> SortDirection {
        if self.desc {
            SortDirection::Desc
        } else {
            SortDirection::Asc
        }
    }
}

/// Ordered list of active column sorts (highest priority first).
pub type SortingState = Vec<ColumnSort>;

/// Typed filter value passed to built-in or custom column filters.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FilterValue {
    /// Text query.
    Text(String),
    /// Boolean flag (e.g. `Empty` / `NotEmpty` or boolean equality).
    Bool(bool),
    /// Single numeric value.
    Number(f64),
    /// Inclusive numeric range `(min, max)`.
    NumberRange(Option<f64>, Option<f64>),
    /// Inclusive millisecond timestamp range `(min_ms, max_ms)`.
    DateRange(Option<i64>, Option<i64>),
    /// List of allowed/required cell values.
    List(Vec<CellValue>),
    /// Opaque custom filter payload.
    Custom(String),
}

impl From<String> for FilterValue {
    #[inline]
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for FilterValue {
    #[inline]
    fn from(value: &str) -> Self {
        Self::Text(String::from(value))
    }
}

impl From<bool> for FilterValue {
    #[inline]
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for FilterValue {
    #[inline]
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<i64> for FilterValue {
    #[inline]
    fn from(value: i64) -> Self {
        Self::Number(value as f64)
    }
}

impl From<(Option<f64>, Option<f64>)> for FilterValue {
    #[inline]
    fn from((min, max): (Option<f64>, Option<f64>)) -> Self {
        Self::NumberRange(min, max)
    }
}

impl From<Vec<CellValue>> for FilterValue {
    #[inline]
    fn from(value: Vec<CellValue>) -> Self {
        Self::List(value)
    }
}

/// Active filter entry for a single column.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColumnFilter {
    /// Target column ID.
    pub id: String,
    /// Filter value.
    pub value: FilterValue,
}

impl ColumnFilter {
    /// Creates a new [`ColumnFilter`].
    #[inline]
    pub fn new(id: impl Into<String>, value: impl Into<FilterValue>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
        }
    }

    /// Creates a text [`ColumnFilter`].
    #[inline]
    pub fn text(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            value: FilterValue::Text(text.into()),
        }
    }
}

/// List of active column filters.
pub type ColumnFiltersState = Vec<ColumnFilter>;

/// Zero-based page index and clamped page size (`>= 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PaginationState {
    /// Zero-based active page index.
    pub page_index: usize,
    /// Number of rows per page (always clamped to `>= 1` by [`PaginationState::new`]).
    pub page_size: usize,
}

impl PaginationState {
    /// Creates a new [`PaginationState`], clamping `page_size` to at least `1`.
    #[inline]
    pub const fn new(page_index: usize, page_size: usize) -> Self {
        Self {
            page_index,
            page_size: if page_size == 0 { 1 } else { page_size },
        }
    }
}

impl Default for PaginationState {
    #[inline]
    fn default() -> Self {
        Self {
            page_index: 0,
            page_size: 10,
        }
    }
}

/// Set of selected effective row IDs.
pub type RowSelectionState = BTreeSet<String>;

/// Map from column ID to visibility (`true` = visible, `false` = hidden; absent defaults to visible).
pub type ColumnVisibilityState = BTreeMap<String, bool>;

/// Complete serializable state of a table instance.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TableState {
    /// Active column sorting rules.
    pub sorting: SortingState,
    /// Active per-column filters.
    pub column_filters: ColumnFiltersState,
    /// Active global search query.
    pub global_filter: Option<String>,
    /// Active pagination window.
    pub pagination: PaginationState,
    /// Selected row IDs.
    pub row_selection: RowSelectionState,
    /// Column visibility overrides.
    pub column_visibility: ColumnVisibilityState,
}
