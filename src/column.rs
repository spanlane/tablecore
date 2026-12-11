//! Column definitions, sort/filter strategies, and table configuration options.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;

use crate::state::FilterValue;
use crate::value::CellValue;

/// Horizontal text alignment for a column header and its cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ColumnAlign {
    /// Logical start alignment (left in LTR, right in RTL).
    #[default]
    Start,
    /// Center alignment.
    Center,
    /// Logical end alignment (right in LTR, left in RTL).
    End,
}

impl ColumnAlign {
    /// Returns the canonical `data-align` attribute value.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }
}

/// Structural kind of a column definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ColumnKind {
    /// Leaf column backed by a data accessor.
    Accessor,
    /// Display-only leaf column (e.g. selection checkbox, row actions).
    Display,
    /// Parent group column containing nested `sub_columns`.
    Group,
}

/// Initial sort direction when toggling an unsorted column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SortFirstDir {
    /// Start ascending (`Asc -> Desc -> None`). Default per L5.
    #[default]
    Asc,
    /// Start descending (`Desc -> Asc -> None`).
    Desc,
    /// Heuristic: text starts ascending, numeric/timestamp/bool starts descending.
    Auto,
}

/// Controls how `CellValue::Null` values are positioned during sorting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SortUndefined {
    /// Defer to the comparator's natural ordering.
    #[default]
    Ignore,
    /// Always place `Null` first regardless of `desc` or `invert_sorting`.
    First,
    /// Always place `Null` last regardless of `desc` or `invert_sorting`.
    Last,
    /// Treat `Null` as smaller than non-null (flipped by `desc` / `invert_sorting`).
    Less,
    /// Treat `Null` as greater than non-null (flipped by `desc` / `invert_sorting`).
    Greater,
}

/// Extracts a typed [`CellValue`] from a row.
pub type AccessorFn<T> = Arc<dyn Fn(&T) -> CellValue + Send + Sync + 'static>;

/// Extracts multiple [`CellValue`] items from a row for faceting (e.g. multi-tag columns).
pub type UniqueValuesFn<T> = Arc<dyn Fn(&T) -> Vec<CellValue> + Send + Sync + 'static>;

/// Custom row-to-row comparator for sorting.
pub type CustomSortFn<T> = Arc<dyn Fn(&T, &T) -> Ordering + Send + Sync + 'static>;

/// Custom row predicate for filtering.
pub type CustomFilterFn<T> = Arc<dyn Fn(&T, &FilterValue) -> bool + Send + Sync + 'static>;

/// Extracts a raw row identifier given `(row, original_index)`.
pub type RowIdExtractor<T> = Arc<dyn Fn(&T, usize) -> String + Send + Sync + 'static>;

/// Determines whether a row at `(row, original_index)` can be selected.
pub type RowSelectableFn<T> = Arc<dyn Fn(&T, usize) -> bool + Send + Sync + 'static>;

/// Sorting strategy for a column.
pub enum SortStrategy<T> {
    /// Automatically infer comparator from sampled non-null cell values.
    Auto,
    /// Case-insensitive alphanumeric natural sort.
    Alphanumeric,
    /// Case-sensitive alphanumeric natural sort.
    AlphanumericCaseSensitive,
    /// Case-insensitive lexicographical text sort.
    Text,
    /// Case-sensitive lexicographical text sort.
    TextCaseSensitive,
    /// Basic typed value comparison (`CellValue::cmp_basic`).
    Basic,
    /// Timestamp / millisecond comparison.
    Datetime,
    /// Custom row comparator.
    Custom(CustomSortFn<T>),
}

impl<T> Default for SortStrategy<T> {
    #[inline]
    fn default() -> Self {
        Self::Auto
    }
}

impl<T> Clone for SortStrategy<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Auto => Self::Auto,
            Self::Alphanumeric => Self::Alphanumeric,
            Self::AlphanumericCaseSensitive => Self::AlphanumericCaseSensitive,
            Self::Text => Self::Text,
            Self::TextCaseSensitive => Self::TextCaseSensitive,
            Self::Basic => Self::Basic,
            Self::Datetime => Self::Datetime,
            Self::Custom(f) => Self::Custom(Arc::clone(f)),
        }
    }
}

impl<T> fmt::Debug for SortStrategy<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("SortStrategy::Auto"),
            Self::Alphanumeric => f.write_str("SortStrategy::Alphanumeric"),
            Self::AlphanumericCaseSensitive => f.write_str("SortStrategy::AlphanumericCaseSensitive"),
            Self::Text => f.write_str("SortStrategy::Text"),
            Self::TextCaseSensitive => f.write_str("SortStrategy::TextCaseSensitive"),
            Self::Basic => f.write_str("SortStrategy::Basic"),
            Self::Datetime => f.write_str("SortStrategy::Datetime"),
            Self::Custom(_) => f.write_str("SortStrategy::Custom(<fn>)"),
        }
    }
}

/// Filtering strategy for a column or global filter.
pub enum FilterStrategy<T> {
    /// Automatically infer filter strategy from filter value / cell value type.
    Auto,
    /// Case-insensitive substring match.
    IncludesString,
    /// Case-sensitive substring match.
    IncludesStringSensitive,
    /// Case-insensitive exact string match.
    EqualsString,
    /// Case-sensitive exact string match.
    EqualsStringSensitive,
    /// Case-insensitive prefix match.
    StartsWith,
    /// Case-insensitive suffix match.
    EndsWith,
    /// Strict typed equality.
    Equals,
    /// Loose display-string equality.
    WeakEquals,
    /// Matches empty/null values when filter is `Bool(true)`.
    Empty,
    /// Matches non-empty values when filter is `Bool(true)`.
    NotEmpty,
    /// Numeric `>`.
    GreaterThan,
    /// Numeric `>=`.
    GreaterThanOrEqual,
    /// Numeric `<`.
    LessThan,
    /// Numeric `<=`.
    LessThanOrEqual,
    /// Exclusive numeric range `(min, max)`.
    Between,
    /// Inclusive numeric range `[min, max]`.
    BetweenInclusive,
    /// Inclusive numeric range with automatic `[max, min]` swap.
    InNumberRange,
    /// Inclusive timestamp range with automatic `[max, min]` swap.
    InDateRange,
    /// List cell contains a single target value.
    ArrHas,
    /// List cell contains a single target value (alias).
    ArrIncludes,
    /// List cell intersects with at least one filter list item.
    ArrIncludesSome,
    /// List cell contains all filter list items.
    ArrIncludesAll,
    /// Custom row filter predicate.
    Custom(CustomFilterFn<T>),
}

impl<T> Default for FilterStrategy<T> {
    #[inline]
    fn default() -> Self {
        Self::Auto
    }
}

impl<T> Clone for FilterStrategy<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Auto => Self::Auto,
            Self::IncludesString => Self::IncludesString,
            Self::IncludesStringSensitive => Self::IncludesStringSensitive,
            Self::EqualsString => Self::EqualsString,
            Self::EqualsStringSensitive => Self::EqualsStringSensitive,
            Self::StartsWith => Self::StartsWith,
            Self::EndsWith => Self::EndsWith,
            Self::Equals => Self::Equals,
            Self::WeakEquals => Self::WeakEquals,
            Self::Empty => Self::Empty,
            Self::NotEmpty => Self::NotEmpty,
            Self::GreaterThan => Self::GreaterThan,
            Self::GreaterThanOrEqual => Self::GreaterThanOrEqual,
            Self::LessThan => Self::LessThan,
            Self::LessThanOrEqual => Self::LessThanOrEqual,
            Self::Between => Self::Between,
            Self::BetweenInclusive => Self::BetweenInclusive,
            Self::InNumberRange => Self::InNumberRange,
            Self::InDateRange => Self::InDateRange,
            Self::ArrHas => Self::ArrHas,
            Self::ArrIncludes => Self::ArrIncludes,
            Self::ArrIncludesSome => Self::ArrIncludesSome,
            Self::ArrIncludesAll => Self::ArrIncludesAll,
            Self::Custom(f) => Self::Custom(Arc::clone(f)),
        }
    }
}

impl<T> fmt::Debug for FilterStrategy<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("FilterStrategy::Auto"),
            Self::IncludesString => f.write_str("FilterStrategy::IncludesString"),
            Self::IncludesStringSensitive => f.write_str("FilterStrategy::IncludesStringSensitive"),
            Self::EqualsString => f.write_str("FilterStrategy::EqualsString"),
            Self::EqualsStringSensitive => f.write_str("FilterStrategy::EqualsStringSensitive"),
            Self::StartsWith => f.write_str("FilterStrategy::StartsWith"),
            Self::EndsWith => f.write_str("FilterStrategy::EndsWith"),
            Self::Equals => f.write_str("FilterStrategy::Equals"),
            Self::WeakEquals => f.write_str("FilterStrategy::WeakEquals"),
            Self::Empty => f.write_str("FilterStrategy::Empty"),
            Self::NotEmpty => f.write_str("FilterStrategy::NotEmpty"),
            Self::GreaterThan => f.write_str("FilterStrategy::GreaterThan"),
            Self::GreaterThanOrEqual => f.write_str("FilterStrategy::GreaterThanOrEqual"),
            Self::LessThan => f.write_str("FilterStrategy::LessThan"),
            Self::LessThanOrEqual => f.write_str("FilterStrategy::LessThanOrEqual"),
            Self::Between => f.write_str("FilterStrategy::Between"),
            Self::BetweenInclusive => f.write_str("FilterStrategy::BetweenInclusive"),
            Self::InNumberRange => f.write_str("FilterStrategy::InNumberRange"),
            Self::InDateRange => f.write_str("FilterStrategy::InDateRange"),
            Self::ArrHas => f.write_str("FilterStrategy::ArrHas"),
            Self::ArrIncludes => f.write_str("FilterStrategy::ArrIncludes"),
            Self::ArrIncludesSome => f.write_str("FilterStrategy::ArrIncludesSome"),
            Self::ArrIncludesAll => f.write_str("FilterStrategy::ArrIncludesAll"),
            Self::Custom(_) => f.write_str("FilterStrategy::Custom(<fn>)"),
        }
    }
}

/// Declarative definition of a table column (accessor leaf, display leaf, or column group).
pub struct ColumnDef<T> {
    /// Unique column identifier.
    pub id: String,
    /// Display header label.
    pub header: String,
    /// Optional footer label.
    pub footer: Option<String>,
    /// Horizontal alignment.
    pub align: ColumnAlign,
    /// Structural kind (`Accessor`, `Display`, or `Group`).
    pub kind: ColumnKind,
    /// Explicit override for whether this column can be sorted.
    pub enable_sorting: Option<bool>,
    /// Explicit override for whether this column can participate in multi-column sorting.
    pub enable_multi_sort: Option<bool>,
    /// Explicit override for whether this column can be column-filtered.
    pub enable_column_filter: Option<bool>,
    /// Explicit override for whether this column participates in global filtering.
    pub enable_global_filter: Option<bool>,
    /// Explicit override for whether this column can be hidden.
    pub enable_hiding: Option<bool>,
    /// Optional per-column initial sort direction override.
    pub sort_first_dir: Option<SortFirstDir>,
    /// Controls how `Null` values are ordered when sorting this column.
    pub sort_undefined: SortUndefined,
    /// If `true`, inverts the sort direction for this column.
    pub invert_sorting: bool,
    /// Typed value accessor for data columns.
    pub accessor: Option<AccessorFn<T>>,
    /// Optional multi-value extractor for faceting.
    pub accessor_unique_values: Option<UniqueValuesFn<T>>,
    /// Sorting strategy.
    pub sort_strategy: SortStrategy<T>,
    /// Filtering strategy.
    pub filter_strategy: FilterStrategy<T>,
    /// Child columns for `ColumnKind::Group`.
    pub sub_columns: Vec<ColumnDef<T>>,
}

impl<T> Clone for ColumnDef<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            header: self.header.clone(),
            footer: self.footer.clone(),
            align: self.align,
            kind: self.kind,
            enable_sorting: self.enable_sorting,
            enable_multi_sort: self.enable_multi_sort,
            enable_column_filter: self.enable_column_filter,
            enable_global_filter: self.enable_global_filter,
            enable_hiding: self.enable_hiding,
            sort_first_dir: self.sort_first_dir,
            sort_undefined: self.sort_undefined,
            invert_sorting: self.invert_sorting,
            accessor: self.accessor.as_ref().map(Arc::clone),
            accessor_unique_values: self.accessor_unique_values.as_ref().map(Arc::clone),
            sort_strategy: self.sort_strategy.clone(),
            filter_strategy: self.filter_strategy.clone(),
            sub_columns: self.sub_columns.clone(),
        }
    }
}

impl<T> fmt::Debug for ColumnDef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ColumnDef")
            .field("id", &self.id)
            .field("header", &self.header)
            .field("footer", &self.footer)
            .field("align", &self.align)
            .field("kind", &self.kind)
            .field("enable_sorting", &self.enable_sorting)
            .field("enable_multi_sort", &self.enable_multi_sort)
            .field("enable_column_filter", &self.enable_column_filter)
            .field("enable_global_filter", &self.enable_global_filter)
            .field("enable_hiding", &self.enable_hiding)
            .field("sort_first_dir", &self.sort_first_dir)
            .field("sort_undefined", &self.sort_undefined)
            .field("invert_sorting", &self.invert_sorting)
            .field("has_accessor", &self.accessor.is_some())
            .field(
                "has_accessor_unique_values",
                &self.accessor_unique_values.is_some(),
            )
            .field("sort_strategy", &self.sort_strategy)
            .field("filter_strategy", &self.filter_strategy)
            .field("sub_columns", &self.sub_columns)
            .finish()
    }
}

impl<T> ColumnDef<T> {
    /// Creates an accessor-backed data column.
    pub fn accessor<F>(id: impl Into<String>, header: impl Into<String>, accessor: F) -> Self
    where
        F: Fn(&T) -> CellValue + Send + Sync + 'static,
    {
        Self {
            id: id.into(),
            header: header.into(),
            footer: None,
            align: ColumnAlign::Start,
            kind: ColumnKind::Accessor,
            enable_sorting: None,
            enable_multi_sort: None,
            enable_column_filter: None,
            enable_global_filter: None,
            enable_hiding: None,
            sort_first_dir: None,
            sort_undefined: SortUndefined::Ignore,
            invert_sorting: false,
            accessor: Some(Arc::new(accessor)),
            accessor_unique_values: None,
            sort_strategy: SortStrategy::Auto,
            filter_strategy: FilterStrategy::Auto,
            sub_columns: Vec::new(),
        }
    }

    /// Creates an accessor-backed column whose extractor returns a `String`.
    pub fn accessor_text<F>(id: impl Into<String>, header: impl Into<String>, accessor: F) -> Self
    where
        F: Fn(&T) -> String + Send + Sync + 'static,
    {
        Self::accessor(id, header, move |row| CellValue::Text(accessor(row)))
    }

    /// Creates a display-only leaf column (no data accessor).
    pub fn display(id: impl Into<String>, header: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            header: header.into(),
            footer: None,
            align: ColumnAlign::Start,
            kind: ColumnKind::Display,
            enable_sorting: None,
            enable_multi_sort: None,
            enable_column_filter: None,
            enable_global_filter: None,
            enable_hiding: None,
            sort_first_dir: None,
            sort_undefined: SortUndefined::Ignore,
            invert_sorting: false,
            accessor: None,
            accessor_unique_values: None,
            sort_strategy: SortStrategy::Auto,
            filter_strategy: FilterStrategy::Auto,
            sub_columns: Vec::new(),
        }
    }

    /// Creates a column group containing nested child columns.
    pub fn group(
        id: impl Into<String>,
        header: impl Into<String>,
        sub_columns: Vec<ColumnDef<T>>,
    ) -> Self {
        Self {
            id: id.into(),
            header: header.into(),
            footer: None,
            align: ColumnAlign::Start,
            kind: ColumnKind::Group,
            enable_sorting: Some(false),
            enable_multi_sort: Some(false),
            enable_column_filter: Some(false),
            enable_global_filter: Some(false),
            enable_hiding: None,
            sort_first_dir: None,
            sort_undefined: SortUndefined::Ignore,
            invert_sorting: false,
            accessor: None,
            accessor_unique_values: None,
            sort_strategy: SortStrategy::Auto,
            filter_strategy: FilterStrategy::Auto,
            sub_columns,
        }
    }

    /// Sets the column footer text.
    #[inline]
    pub fn with_footer(mut self, footer: impl Into<String>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    /// Sets the horizontal column alignment.
    #[inline]
    pub fn with_align(mut self, align: ColumnAlign) -> Self {
        self.align = align;
        self
    }

    /// Explicitly enables or disables sorting on this column.
    #[inline]
    pub fn with_sortable(mut self, enabled: bool) -> Self {
        self.enable_sorting = Some(enabled);
        self
    }

    /// Explicitly enables or disables multi-column sorting on this column.
    #[inline]
    pub fn with_multi_sort(mut self, enabled: bool) -> Self {
        self.enable_multi_sort = Some(enabled);
        self
    }

    /// Explicitly enables or disables column filtering on this column.
    #[inline]
    pub fn with_column_filter(mut self, enabled: bool) -> Self {
        self.enable_column_filter = Some(enabled);
        self
    }

    /// Explicitly enables or disables global filtering on this column.
    #[inline]
    pub fn with_global_filter(mut self, enabled: bool) -> Self {
        self.enable_global_filter = Some(enabled);
        self
    }

    /// Explicitly enables or disables hiding on this column.
    #[inline]
    pub fn with_hideable(mut self, enabled: bool) -> Self {
        self.enable_hiding = Some(enabled);
        self
    }

    /// Sets the initial sort direction override for this column.
    #[inline]
    pub fn with_sort_first_dir(mut self, dir: SortFirstDir) -> Self {
        self.sort_first_dir = Some(dir);
        self
    }

    /// Sets how `Null` values are ordered when sorting this column.
    #[inline]
    pub fn with_sort_undefined(mut self, mode: SortUndefined) -> Self {
        self.sort_undefined = mode;
        self
    }

    /// Sets whether sorting direction is inverted for this column.
    #[inline]
    pub fn with_invert_sorting(mut self, invert: bool) -> Self {
        self.invert_sorting = invert;
        self
    }

    /// Sets the sorting strategy for this column.
    #[inline]
    pub fn with_sort_strategy(mut self, strategy: SortStrategy<T>) -> Self {
        self.sort_strategy = strategy;
        self
    }

    /// Sets a custom row comparator for sorting this column.
    #[inline]
    pub fn with_custom_sort<F>(mut self, comparator: F) -> Self
    where
        F: Fn(&T, &T) -> Ordering + Send + Sync + 'static,
    {
        self.sort_strategy = SortStrategy::Custom(Arc::new(comparator));
        self
    }

    /// Sets the filtering strategy for this column.
    #[inline]
    pub fn with_filter_strategy(mut self, strategy: FilterStrategy<T>) -> Self {
        self.filter_strategy = strategy;
        self
    }

    /// Sets a custom row predicate for filtering this column.
    #[inline]
    pub fn with_custom_filter<F>(mut self, filter_fn: F) -> Self
    where
        F: Fn(&T, &FilterValue) -> bool + Send + Sync + 'static,
    {
        self.filter_strategy = FilterStrategy::Custom(Arc::new(filter_fn));
        self
    }

    /// Sets a multi-value extractor for faceting this column.
    #[inline]
    pub fn with_unique_values_accessor<F>(mut self, extractor: F) -> Self
    where
        F: Fn(&T) -> Vec<CellValue> + Send + Sync + 'static,
    {
        self.accessor_unique_values = Some(Arc::new(extractor));
        self
    }

    /// Returns `true` if this column is a group column.
    #[inline]
    pub fn is_group(&self) -> bool {
        self.kind == ColumnKind::Group || !self.sub_columns.is_empty()
    }

    /// Returns `true` if this column has a data accessor.
    #[inline]
    pub fn has_accessor(&self) -> bool {
        self.accessor.is_some()
    }

    /// Resolves whether this column can be sorted given `options`.
    ///
    /// Precedence: group columns are never sortable -> table `enable_sorting` ->
    /// column `enable_sorting` override -> accessor or custom sort strategy existence.
    pub fn can_sort(&self, options: &TableOptions<T>) -> bool {
        if self.is_group() || !options.enable_sorting {
            return false;
        }
        match self.enable_sorting {
            Some(v) => v,
            None => self.has_accessor() || matches!(self.sort_strategy, SortStrategy::Custom(_)),
        }
    }

    /// Resolves whether this column can participate in multi-column sorting.
    pub fn can_multi_sort(&self, options: &TableOptions<T>) -> bool {
        self.can_sort(options)
            && options.enable_multi_sort
            && self.enable_multi_sort.unwrap_or(true)
    }

    /// Resolves whether this column can be column-filtered given `options`.
    pub fn can_column_filter(&self, options: &TableOptions<T>) -> bool {
        if self.is_group() || !options.enable_column_filters {
            return false;
        }
        match self.enable_column_filter {
            Some(v) => v,
            None => {
                self.has_accessor() || matches!(self.filter_strategy, FilterStrategy::Custom(_))
            }
        }
    }

    /// Resolves whether this column participates in global filtering given `options`.
    pub fn can_global_filter(&self, options: &TableOptions<T>) -> bool {
        if self.is_group() || !options.enable_global_filter {
            return false;
        }
        match self.enable_global_filter {
            Some(v) => v,
            None => {
                self.has_accessor() || matches!(self.filter_strategy, FilterStrategy::Custom(_))
            }
        }
    }

    /// Resolves whether this column can be hidden given `options`.
    pub fn can_hide(&self, options: &TableOptions<T>) -> bool {
        if !options.enable_hiding {
            return false;
        }
        self.enable_hiding.unwrap_or(true)
    }

    /// Flattens a slice of column definitions into its leaf columns in left-to-right order.
    pub fn leaf_columns(columns: &[ColumnDef<T>]) -> Vec<&ColumnDef<T>> {
        fn collect<'a, T>(cols: &'a [ColumnDef<T>], out: &mut Vec<&'a ColumnDef<T>>) {
            for col in cols {
                if col.sub_columns.is_empty() {
                    out.push(col);
                } else {
                    collect(&col.sub_columns, out);
                }
            }
        }
        let mut out = Vec::new();
        collect(columns, &mut out);
        out
    }

    /// Recursively finds a column (group or leaf) by `id`.
    pub fn find_column<'a>(columns: &'a [ColumnDef<T>], id: &str) -> Option<&'a ColumnDef<T>> {
        for col in columns {
            if col.id == id {
                return Some(col);
            }
            if !col.sub_columns.is_empty()
                && let Some(found) = Self::find_column(&col.sub_columns, id)
            {
                return Some(found);
            }
        }
        None
    }
}

/// Configures how the total page count is determined for pagination.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PageCountOption {
    /// Compute page count automatically from `row_count` and `page_size`.
    #[default]
    Auto,
    /// Use an explicitly known total page count (typical in server-side pagination).
    Known(usize),
    /// Total page count is unknown (e.g. cursor/infinite server pagination).
    ///
    /// In this mode `page_count()` returns `None`, `can_next_page()` returns `true`,
    /// `can_last_page()` returns `false`, `last_page()` is a no-op, and
    /// `set_page_index()` is unclamped.
    Unknown,
}

/// Table-level configuration options.
pub struct TableOptions<T> {
    /// If `true`, filtering is handled externally (server-side) and the filter stage is bypassed.
    pub manual_filtering: bool,
    /// If `true`, sorting is handled externally (server-side) and the sort stage is bypassed.
    pub manual_sorting: bool,
    /// If `true`, pagination is handled externally (server-side) and the page slice stage is bypassed.
    pub manual_pagination: bool,
    /// Controls how total page count is resolved (`Auto`, `Known(n)`, or `Unknown`).
    pub page_count: PageCountOption,
    /// Optional externally known total row count (used in manual pagination mode).
    pub row_count: Option<usize>,
    /// Enables sorting across the table (default `true`).
    pub enable_sorting: bool,
    /// Enables multi-column sorting (default `true`).
    pub enable_multi_sort: bool,
    /// Allows removing a sort when cycling past the final direction (default `true`).
    pub enable_sorting_removal: bool,
    /// Allows removing a column from multi-sort when cycling past the final direction (default `true`).
    pub enable_multi_remove: bool,
    /// Optional maximum number of simultaneous multi-sort columns.
    pub max_multi_sort_col_count: Option<usize>,
    /// Default initial sort direction when toggling an unsorted column (default `Asc`).
    pub sort_first_dir: SortFirstDir,
    /// Enables per-column filtering (default `true`).
    pub enable_column_filters: bool,
    /// Enables global filtering (default `true`).
    pub enable_global_filter: bool,
    /// Strategy used for global filtering (default `IncludesString`).
    pub global_filter_strategy: FilterStrategy<T>,
    /// Enables column visibility toggling (default `true`).
    pub enable_hiding: bool,
    /// Enables row selection (default `true`).
    pub enable_row_selection: bool,
    /// Enables selecting multiple rows at once (default `true`).
    pub enable_multi_row_selection: bool,
    /// Controls automatic reset of `page_index` to `0` on data/filter/sort changes.
    /// When `None`, defaults to `!manual_pagination`.
    pub auto_reset_page_index: Option<bool>,
    /// Controls automatic reset of sorting on data changes (default `false`).
    pub auto_reset_sorting: bool,
    /// Global override for all `auto_reset_*` behaviors when `Some(...)`.
    pub auto_reset_all: Option<bool>,
    /// Optional custom row ID extractor. Defaults to stringified row index.
    pub row_id_extractor: Option<RowIdExtractor<T>>,
    /// Optional per-row selectability predicate.
    pub row_selectable: Option<RowSelectableFn<T>>,
}

impl<T> Default for TableOptions<T> {
    fn default() -> Self {
        Self {
            manual_filtering: false,
            manual_sorting: false,
            manual_pagination: false,
            page_count: PageCountOption::Auto,
            row_count: None,
            enable_sorting: true,
            enable_multi_sort: true,
            enable_sorting_removal: true,
            enable_multi_remove: true,
            max_multi_sort_col_count: None,
            sort_first_dir: SortFirstDir::Asc,
            enable_column_filters: true,
            enable_global_filter: true,
            global_filter_strategy: FilterStrategy::IncludesString,
            enable_hiding: true,
            enable_row_selection: true,
            enable_multi_row_selection: true,
            auto_reset_page_index: None,
            auto_reset_sorting: false,
            auto_reset_all: None,
            row_id_extractor: None,
            row_selectable: None,
        }
    }
}

impl<T> Clone for TableOptions<T> {
    fn clone(&self) -> Self {
        Self {
            manual_filtering: self.manual_filtering,
            manual_sorting: self.manual_sorting,
            manual_pagination: self.manual_pagination,
            page_count: self.page_count,
            row_count: self.row_count,
            enable_sorting: self.enable_sorting,
            enable_multi_sort: self.enable_multi_sort,
            enable_sorting_removal: self.enable_sorting_removal,
            enable_multi_remove: self.enable_multi_remove,
            max_multi_sort_col_count: self.max_multi_sort_col_count,
            sort_first_dir: self.sort_first_dir,
            enable_column_filters: self.enable_column_filters,
            enable_global_filter: self.enable_global_filter,
            global_filter_strategy: self.global_filter_strategy.clone(),
            enable_hiding: self.enable_hiding,
            enable_row_selection: self.enable_row_selection,
            enable_multi_row_selection: self.enable_multi_row_selection,
            auto_reset_page_index: self.auto_reset_page_index,
            auto_reset_sorting: self.auto_reset_sorting,
            auto_reset_all: self.auto_reset_all,
            row_id_extractor: self.row_id_extractor.as_ref().map(Arc::clone),
            row_selectable: self.row_selectable.as_ref().map(Arc::clone),
        }
    }
}

impl<T> fmt::Debug for TableOptions<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TableOptions")
            .field("manual_filtering", &self.manual_filtering)
            .field("manual_sorting", &self.manual_sorting)
            .field("manual_pagination", &self.manual_pagination)
            .field("page_count", &self.page_count)
            .field("row_count", &self.row_count)
            .field("enable_sorting", &self.enable_sorting)
            .field("enable_multi_sort", &self.enable_multi_sort)
            .field("enable_sorting_removal", &self.enable_sorting_removal)
            .field("enable_multi_remove", &self.enable_multi_remove)
            .field("max_multi_sort_col_count", &self.max_multi_sort_col_count)
            .field("sort_first_dir", &self.sort_first_dir)
            .field("enable_column_filters", &self.enable_column_filters)
            .field("enable_global_filter", &self.enable_global_filter)
            .field("global_filter_strategy", &self.global_filter_strategy)
            .field("enable_hiding", &self.enable_hiding)
            .field("enable_row_selection", &self.enable_row_selection)
            .field(
                "enable_multi_row_selection",
                &self.enable_multi_row_selection,
            )
            .field("auto_reset_page_index", &self.auto_reset_page_index)
            .field("auto_reset_sorting", &self.auto_reset_sorting)
            .field("auto_reset_all", &self.auto_reset_all)
            .field("has_row_id_extractor", &self.row_id_extractor.is_some())
            .field("has_row_selectable", &self.row_selectable.is_some())
            .finish()
    }
}

impl<T> TableOptions<T> {
    /// Sets `manual_filtering`.
    #[inline]
    pub fn with_manual_filtering(mut self, enabled: bool) -> Self {
        self.manual_filtering = enabled;
        self
    }

    /// Sets `manual_sorting`.
    #[inline]
    pub fn with_manual_sorting(mut self, enabled: bool) -> Self {
        self.manual_sorting = enabled;
        self
    }

    /// Sets `manual_pagination`.
    #[inline]
    pub fn with_manual_pagination(mut self, enabled: bool) -> Self {
        self.manual_pagination = enabled;
        self
    }

    /// Sets a known `page_count` (`PageCountOption::Known(page_count)`).
    #[inline]
    pub fn with_page_count(mut self, page_count: usize) -> Self {
        self.page_count = PageCountOption::Known(page_count);
        self
    }

    /// Marks the total page count as unknown (`PageCountOption::Unknown`).
    #[inline]
    pub fn with_unknown_page_count(mut self) -> Self {
        self.page_count = PageCountOption::Unknown;
        self
    }

    /// Sets `page_count` directly via [`PageCountOption`].
    #[inline]
    pub fn with_page_count_option(mut self, page_count: PageCountOption) -> Self {
        self.page_count = page_count;
        self
    }

    /// Sets `row_count`.
    #[inline]
    pub fn with_row_count(mut self, row_count: usize) -> Self {
        self.row_count = Some(row_count);
        self
    }

    /// Sets `enable_sorting`.
    #[inline]
    pub fn with_enable_sorting(mut self, enabled: bool) -> Self {
        self.enable_sorting = enabled;
        self
    }

    /// Sets `enable_multi_sort`.
    #[inline]
    pub fn with_enable_multi_sort(mut self, enabled: bool) -> Self {
        self.enable_multi_sort = enabled;
        self
    }

    /// Sets `max_multi_sort_col_count`.
    #[inline]
    pub fn with_max_multi_sort_col_count(mut self, max: usize) -> Self {
        self.max_multi_sort_col_count = Some(max);
        self
    }

    /// Sets `sort_first_dir`.
    #[inline]
    pub fn with_sort_first_dir(mut self, dir: SortFirstDir) -> Self {
        self.sort_first_dir = dir;
        self
    }

    /// Sets `enable_row_selection`.
    #[inline]
    pub fn with_enable_row_selection(mut self, enabled: bool) -> Self {
        self.enable_row_selection = enabled;
        self
    }

    /// Sets `enable_multi_row_selection`.
    #[inline]
    pub fn with_enable_multi_row_selection(mut self, enabled: bool) -> Self {
        self.enable_multi_row_selection = enabled;
        self
    }

    /// Sets `auto_reset_page_index`.
    #[inline]
    pub fn with_auto_reset_page_index(mut self, enabled: bool) -> Self {
        self.auto_reset_page_index = Some(enabled);
        self
    }

    /// Sets `row_id_extractor`.
    #[inline]
    pub fn with_row_id_extractor<F>(mut self, extractor: F) -> Self
    where
        F: Fn(&T, usize) -> String + Send + Sync + 'static,
    {
        self.row_id_extractor = Some(Arc::new(extractor));
        self
    }

    /// Sets `row_selectable`.
    #[inline]
    pub fn with_row_selectable<F>(mut self, predicate: F) -> Self
    where
        F: Fn(&T, usize) -> bool + Send + Sync + 'static,
    {
        self.row_selectable = Some(Arc::new(predicate));
        self
    }

    /// Resolves whether `page_index` should auto-reset on data/filter/sort changes.
    #[inline]
    pub fn should_auto_reset_page_index(&self) -> bool {
        self.auto_reset_all
            .or(self.auto_reset_page_index)
            .unwrap_or(!self.manual_pagination)
    }
}
