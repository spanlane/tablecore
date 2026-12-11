//! Headless, plain-field, stage-versioned data-table pipeline (`TableCore<T>`).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use core::ops::Range;

use crate::column::{ColumnDef, FilterStrategy, TableOptions};
use crate::dirty::TableDirtyFlags;
use crate::facet::{
    compute_faceted_min_max_values, compute_faceted_unique_values, faceted_row_indices_from_matrix,
};
use crate::filter::{FilterPassMatrix, auto_remove_filter_value, evaluate_filters};
use crate::header::{HeaderGroup, build_header_groups};
use crate::pagination;
use crate::selection;
use crate::sort::{compute_toggled_sorting, sort_row_indices};
use crate::state::{
    ColumnFilter, ColumnFiltersState, ColumnSort, ColumnVisibilityState, FilterValue,
    PaginationState, RowSelectionState, SortDirection, SortingState, TableState,
};
use crate::value::FacetKey;
use crate::visibility;

/// Diagnostic record emitted when a duplicate raw row ID is deterministically disambiguated.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DuplicateRowId {
    /// Original zero-based row index in `data`.
    pub row_index: usize,
    /// Duplicate raw row ID produced by the extractor.
    pub raw_id: String,
    /// Disambiguated unique row ID assigned to this row (e.g. `"a#2"`, `"a#3"`).
    pub resolved_id: String,
}

/// Monotonic per-stage recomputation counters for deterministic cache verification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PipelineGenerations {
    /// Incremented whenever row data is loaded or replaced.
    pub data: u64,
    /// Incremented whenever the filter stage runs.
    pub filtered: u64,
    /// Incremented whenever the sort stage runs.
    pub sorted: u64,
    /// Incremented whenever the pagination slice stage runs.
    pub paginated: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RecomputeMask(u8);

impl RecomputeMask {
    const NONE: Self = Self(0);
    const ROW_IDS: Self = Self(1 << 0);
    const DATA_GEN: Self = Self(1 << 1);
    const FILTER: Self = Self(1 << 2);
    const SORT: Self = Self(1 << 3);
    const PAGINATE: Self = Self(1 << 4);
    const HEADERS: Self = Self(1 << 5);

    #[inline]
    const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[inline]
    const fn affects_row_count(self) -> bool {
        self.contains(Self::FILTER) || self.contains(Self::SORT)
    }
}

/// Headless, `#![no_std]` + `alloc`, zero-`RefCell` data-table engine.
///
/// `TableCore<T>` is `Send + Sync` whenever `T: Send + Sync`.
pub struct TableCore<T> {
    data: Vec<T>,
    columns: Vec<ColumnDef<T>>,
    options: TableOptions<T>,
    state: TableState,
    initial_state: TableState,

    row_ids: Vec<String>,
    row_id_to_index: BTreeMap<String, usize>,
    duplicate_row_ids: Vec<DuplicateRowId>,

    filtered_indices: Vec<usize>,
    pass_matrix: FilterPassMatrix,
    sorted_indices: Vec<usize>,
    page_range: Range<usize>,
    header_groups: Vec<HeaderGroup>,

    generations: PipelineGenerations,

    batch_depth: usize,
    pending_dirty: TableDirtyFlags,
    pending_recompute: RecomputeMask,
    pending_clamp_page_index: bool,
}

impl<T: Clone> Clone for TableCore<T> {
    fn clone(&self) -> Self {
        Self {
            data: self.data.clone(),
            columns: self.columns.clone(),
            options: self.options.clone(),
            state: self.state.clone(),
            initial_state: self.initial_state.clone(),
            row_ids: self.row_ids.clone(),
            row_id_to_index: self.row_id_to_index.clone(),
            duplicate_row_ids: self.duplicate_row_ids.clone(),
            filtered_indices: self.filtered_indices.clone(),
            pass_matrix: self.pass_matrix.clone(),
            sorted_indices: self.sorted_indices.clone(),
            page_range: self.page_range.clone(),
            header_groups: self.header_groups.clone(),
            generations: self.generations,
            batch_depth: self.batch_depth,
            pending_dirty: self.pending_dirty,
            pending_recompute: self.pending_recompute,
            pending_clamp_page_index: self.pending_clamp_page_index,
        }
    }
}

impl<T> fmt::Debug for TableCore<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TableCore")
            .field("data_len", &self.data.len())
            .field("columns_len", &self.columns.len())
            .field("options", &self.options)
            .field("state", &self.state)
            .field("generations", &self.generations)
            .field("duplicate_row_ids", &self.duplicate_row_ids)
            .finish()
    }
}

impl<T> TableCore<T> {
    /// Creates a new [`TableCore`] with default initial state.
    pub fn new(data: Vec<T>, columns: Vec<ColumnDef<T>>, options: TableOptions<T>) -> Self {
        Self::with_initial_state(data, columns, options, TableState::default())
    }

    /// Creates a new [`TableCore`] with an explicit initial [`TableState`].
    pub fn with_initial_state(
        data: Vec<T>,
        columns: Vec<ColumnDef<T>>,
        options: TableOptions<T>,
        mut initial_state: TableState,
    ) -> Self {
        initial_state.pagination = PaginationState::new(
            initial_state.pagination.page_index,
            initial_state.pagination.page_size,
        );
        let state = initial_state.clone();

        let mut core = Self {
            data,
            columns,
            options,
            state,
            initial_state,
            row_ids: Vec::new(),
            row_id_to_index: BTreeMap::new(),
            duplicate_row_ids: Vec::new(),
            filtered_indices: Vec::new(),
            pass_matrix: FilterPassMatrix::default(),
            sorted_indices: Vec::new(),
            page_range: 0..0,
            header_groups: Vec::new(),
            generations: PipelineGenerations::default(),
            batch_depth: 0,
            pending_dirty: TableDirtyFlags::NONE,
            pending_recompute: RecomputeMask::NONE,
            pending_clamp_page_index: false,
        };

        core.pending_recompute.insert(RecomputeMask::ROW_IDS);
        core.pending_recompute.insert(RecomputeMask::DATA_GEN);
        core.pending_recompute.insert(RecomputeMask::FILTER);
        core.pending_recompute.insert(RecomputeMask::SORT);
        core.pending_recompute.insert(RecomputeMask::PAGINATE);
        core.pending_recompute.insert(RecomputeMask::HEADERS);
        core.flush_recompute();
        core
    }

    /// Defers pipeline stage recomputations until `f` returns, coalescing all mutations
    /// into a single pass and returning the accumulated [`TableDirtyFlags`].
    pub fn batch<F>(&mut self, f: F) -> TableDirtyFlags
    where
        F: FnOnce(&mut Self),
    {
        let prev_dirty = self.pending_dirty;
        self.pending_dirty = TableDirtyFlags::NONE;
        self.batch_depth += 1;

        f(self);

        self.batch_depth -= 1;
        let batch_dirty = self.pending_dirty;

        if self.batch_depth == 0 {
            self.pending_dirty = TableDirtyFlags::NONE;
            self.flush_recompute();
            prev_dirty | batch_dirty
        } else {
            self.pending_dirty = prev_dirty | batch_dirty;
            batch_dirty
        }
    }

    // -------------------------------------------------------------------------
    // Internal pipeline execution & row-ID disambiguation
    // -------------------------------------------------------------------------

    fn commit(&mut self, dirty: TableDirtyFlags, recompute: RecomputeMask) -> TableDirtyFlags {
        if dirty.is_empty() && recompute.is_empty() {
            return TableDirtyFlags::NONE;
        }
        self.pending_recompute.insert(recompute);
        if self.batch_depth > 0 {
            self.pending_dirty |= dirty;
            dirty
        } else {
            self.flush_recompute();
            dirty
        }
    }

    fn flush_recompute(&mut self) {
        let mask = self.pending_recompute;
        self.pending_recompute = RecomputeMask::NONE;

        if mask.is_empty() {
            return;
        }

        if mask.contains(RecomputeMask::DATA_GEN) {
            self.generations.data += 1;
        }

        if mask.contains(RecomputeMask::ROW_IDS) {
            self.rebuild_row_ids();
        }

        let mut ran_filter = false;
        if mask.contains(RecomputeMask::FILTER) {
            if self.options.manual_filtering {
                self.filtered_indices = (0..self.data.len()).collect();
                self.pass_matrix = FilterPassMatrix::all_pass(self.data.len());
            } else {
                let res = evaluate_filters(
                    &self.data,
                    &self.columns,
                    &self.state.column_filters,
                    self.state.global_filter.as_deref(),
                    &self.options,
                );
                self.filtered_indices = res.indices;
                self.pass_matrix = res.pass_matrix;
            }
            self.generations.filtered += 1;
            ran_filter = true;
        }

        let mut ran_sort = false;
        if ran_filter || mask.contains(RecomputeMask::SORT) {
            if self.options.manual_sorting {
                self.sorted_indices = self.filtered_indices.clone();
            } else {
                self.sorted_indices = sort_row_indices(
                    &self.data,
                    &self.filtered_indices,
                    &self.columns,
                    &self.state.sorting,
                    &self.options,
                );
            }
            self.generations.sorted += 1;
            ran_sort = true;
        }

        if self.pending_clamp_page_index {
            self.pending_clamp_page_index = false;
            let pc = self.page_count();
            self.state.pagination.page_index =
                pagination::clamp_page_index(self.state.pagination.page_index, pc);
        }

        if ran_sort || mask.contains(RecomputeMask::PAGINATE) {
            self.page_range = pagination::compute_page_range(
                self.sorted_indices.len(),
                self.state.pagination,
                self.options.manual_pagination,
            );
            self.generations.paginated += 1;
        }

        if mask.contains(RecomputeMask::HEADERS) {
            self.header_groups = build_header_groups(&self.columns, &self.state.column_visibility);
        }
    }

    /// Deterministic 2-pass duplicate `row_id` disambiguation (L4 / T3a / Defect D3):
    ///
    /// - Pass 1 extracts all raw IDs and reserves every distinct raw ID for its first occurrence.
    /// - Pass 2 keeps the first occurrence of each raw ID verbatim and assigns subsequent
    ///   duplicates `"{raw}#{n}"` starting at `n = 2`, skipping any ID present in either the
    ///   reserved raw set or already-assigned IDs.
    fn rebuild_row_ids(&mut self) {
        let len = self.data.len();
        let mut raw_ids: Vec<String> = Vec::with_capacity(len);
        let mut reserved: BTreeSet<String> = BTreeSet::new();

        match &self.options.row_id_extractor {
            Some(extractor) => {
                for (idx, row) in self.data.iter().enumerate() {
                    let raw = extractor(row, idx);
                    reserved.insert(raw.clone());
                    raw_ids.push(raw);
                }
            }
            None => {
                for idx in 0..len {
                    let raw = idx.to_string();
                    reserved.insert(raw.clone());
                    raw_ids.push(raw);
                }
            }
        }

        self.row_ids.clear();
        self.row_ids.reserve(len);
        self.row_id_to_index.clear();
        self.duplicate_row_ids.clear();

        let mut seen_raw: BTreeSet<String> = BTreeSet::new();
        let mut assigned: BTreeSet<String> = BTreeSet::new();

        for (idx, raw) in raw_ids.into_iter().enumerate() {
            if seen_raw.insert(raw.clone()) {
                assigned.insert(raw.clone());
                self.row_id_to_index.insert(raw.clone(), idx);
                self.row_ids.push(raw);
            } else {
                let mut suffix = 2usize;
                loop {
                    let candidate = format!("{raw}#{suffix}");
                    if !reserved.contains(&candidate) && !assigned.contains(&candidate) {
                        assigned.insert(candidate.clone());
                        self.row_id_to_index.insert(candidate.clone(), idx);
                        self.duplicate_row_ids.push(DuplicateRowId {
                            row_index: idx,
                            raw_id: raw,
                            resolved_id: candidate.clone(),
                        });
                        self.row_ids.push(candidate);
                        break;
                    }
                    suffix += 1;
                }
            }
        }
    }

    fn apply_auto_reset_page_index(&mut self) -> TableDirtyFlags {
        if self.options.should_auto_reset_page_index() && self.state.pagination.page_index != 0 {
            self.state.pagination.page_index = 0;
            TableDirtyFlags::PAGINATION
        } else {
            TableDirtyFlags::NONE
        }
    }

    // -------------------------------------------------------------------------
    // Zero-copy stage getters
    // -------------------------------------------------------------------------

    /// Underlying row slice.
    #[inline]
    pub fn data(&self) -> &[T] {
        &self.data
    }

    /// Top-level column definitions.
    #[inline]
    pub fn columns(&self) -> &[ColumnDef<T>] {
        &self.columns
    }

    /// All leaf columns in left-to-right order.
    #[inline]
    pub fn leaf_columns(&self) -> Vec<&ColumnDef<T>> {
        ColumnDef::leaf_columns(&self.columns)
    }

    /// Visible leaf columns in left-to-right order.
    pub fn visible_leaf_columns(&self) -> Vec<&ColumnDef<T>> {
        self.leaf_columns()
            .into_iter()
            .filter(|col| visibility::is_column_def_visible(col, &self.state.column_visibility))
            .collect()
    }

    /// Current table state.
    #[inline]
    pub fn state(&self) -> &TableState {
        &self.state
    }

    /// Initial table state captured at construction.
    #[inline]
    pub fn initial_state(&self) -> &TableState {
        &self.initial_state
    }

    /// Table options.
    #[inline]
    pub fn options(&self) -> &TableOptions<T> {
        &self.options
    }

    /// Returns the row at original index `idx`.
    #[inline]
    pub fn row(&self, idx: usize) -> Option<&T> {
        self.data.get(idx)
    }

    /// Returns the resolved unique row ID for original index `idx`.
    #[inline]
    pub fn row_id(&self, idx: usize) -> Option<&str> {
        self.row_ids.get(idx).map(String::as_str)
    }

    /// Returns all resolved unique row IDs indexed by original row position.
    #[inline]
    pub fn row_ids(&self) -> &[String] {
        &self.row_ids
    }

    /// Looks up the original row index for resolved row ID `id`.
    #[inline]
    pub fn row_index_by_id(&self, id: &str) -> Option<usize> {
        self.row_id_to_index.get(id).copied()
    }

    /// Returns diagnostics for any duplicate raw row IDs disambiguated during indexing.
    #[inline]
    pub fn duplicate_row_ids(&self) -> &[DuplicateRowId] {
        &self.duplicate_row_ids
    }

    /// Zero-copy slice of original row indices that passed filtering.
    #[inline]
    pub fn filtered_indices(&self) -> &[usize] {
        &self.filtered_indices
    }

    /// Zero-copy slice of original row indices after filtering and sorting.
    #[inline]
    pub fn sorted_indices(&self) -> &[usize] {
        &self.sorted_indices
    }

    /// Zero-copy slice of original row indices for the active page (borrows directly
    /// into `sorted_indices` with zero extra allocation).
    #[inline]
    pub fn page_indices(&self) -> &[usize] {
        &self.sorted_indices[self.page_range.clone()]
    }

    /// Cached multi-level header groups (rebuilt only on `COLUMNS | VISIBILITY`).
    #[inline]
    pub fn header_groups(&self) -> &[HeaderGroup] {
        &self.header_groups
    }

    /// Monotonic per-stage generation counters.
    #[inline]
    pub fn generations(&self) -> PipelineGenerations {
        self.generations
    }

    // -------------------------------------------------------------------------
    // Pagination
    // -------------------------------------------------------------------------

    /// Total row count used for pagination (`options.row_count` overrides `sorted_indices.len()`).
    #[inline]
    pub fn row_count(&self) -> usize {
        self.options.row_count.unwrap_or(self.sorted_indices.len())
    }

    /// Total number of pages, or `None` when [`crate::PageCountOption::Unknown`].
    #[inline]
    pub fn page_count(&self) -> Option<usize> {
        pagination::resolve_page_count(
            self.options.page_count,
            self.row_count(),
            self.state.pagination.page_size,
        )
    }

    /// UI display page count, clamping `Some(0)` to `Some(1)` while preserving `None`.
    #[inline]
    pub fn display_page_count(&self) -> Option<usize> {
        pagination::resolve_display_page_count(self.page_count())
    }

    /// Zero-based list of available page indices (`0..page_count`), or empty when unknown/0.
    #[inline]
    pub fn page_options(&self) -> Vec<usize> {
        pagination::build_page_options(self.page_count())
    }

    /// Returns `true` if the current page can move backward.
    #[inline]
    pub fn can_previous_page(&self) -> bool {
        pagination::can_previous_page(self.state.pagination.page_index)
    }

    /// Returns `true` if the current page can move forward.
    #[inline]
    pub fn can_next_page(&self) -> bool {
        pagination::can_next_page(self.state.pagination.page_index, self.page_count())
    }

    /// Returns `true` if a known, non-empty last page exists after the current page.
    #[inline]
    pub fn can_last_page(&self) -> bool {
        pagination::can_last_page(self.state.pagination.page_index, self.page_count())
    }

    /// Replaces the pagination state, clamping `page_size >= 1`.
    pub fn set_pagination(&mut self, pagination_state: PaginationState) -> TableDirtyFlags {
        let normalized = PaginationState::new(pagination_state.page_index, pagination_state.page_size);
        if normalized == self.state.pagination {
            return TableDirtyFlags::NONE;
        }
        self.state.pagination = normalized;
        self.commit(TableDirtyFlags::PAGINATION, RecomputeMask::PAGINATE)
    }

    /// Resets pagination to `PaginationState::default()` (`default_state = true`)
    /// or `initial_state.pagination` (`default_state = false`).
    pub fn reset_pagination(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            PaginationState::default()
        } else {
            self.initial_state.pagination
        };
        self.set_pagination(target)
    }

    /// Updates `page_index`, clamping to `[0, page_count - 1]` when `page_count` is known
    /// and leaving it unclamped when [`crate::PageCountOption::Unknown`].
    pub fn set_page_index(&mut self, page_index: usize) -> TableDirtyFlags {
        if self.batch_depth > 0 && self.pending_recompute.affects_row_count() {
            self.pending_clamp_page_index = true;
            return self.set_pagination(PaginationState::new(
                page_index,
                self.state.pagination.page_size,
            ));
        }
        let clamped = pagination::clamp_page_index(page_index, self.page_count());
        self.set_pagination(PaginationState::new(
            clamped,
            self.state.pagination.page_size,
        ))
    }

    /// Resets `page_index` to `0` (`default_state = true`) or `initial_state.pagination.page_index`.
    pub fn reset_page_index(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            0
        } else {
            self.initial_state.pagination.page_index
        };
        self.set_page_index(target)
    }

    /// Updates `page_size` (clamped `>= 1`) while recalculating `page_index` to preserve
    /// the current top visible row (`(old_size * old_idx) / new_size`).
    pub fn set_page_size(&mut self, page_size: usize) -> TableDirtyFlags {
        let next = pagination::resize_pagination_preserving_top_row(self.state.pagination, page_size);
        self.set_pagination(next)
    }

    /// Resets `page_size` to default (`10`) or `initial_state.pagination.page_size`.
    pub fn reset_page_size(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            PaginationState::default().page_size
        } else {
            self.initial_state.pagination.page_size
        };
        self.set_page_size(target)
    }

    /// Navigates to page `0`.
    #[inline]
    pub fn first_page(&mut self) -> TableDirtyFlags {
        self.set_page_index(0)
    }

    /// Navigates to the previous page.
    #[inline]
    pub fn previous_page(&mut self) -> TableDirtyFlags {
        self.set_page_index(self.state.pagination.page_index.saturating_sub(1))
    }

    /// Navigates to the next page.
    #[inline]
    pub fn next_page(&mut self) -> TableDirtyFlags {
        self.set_page_index(self.state.pagination.page_index.saturating_add(1))
    }

    /// Navigates to the last known page (no-op when `page_count` is `None` or `Some(0)`).
    pub fn last_page(&mut self) -> TableDirtyFlags {
        match self.page_count() {
            Some(pc) if pc > 0 => self.set_page_index(pc - 1),
            _ => TableDirtyFlags::NONE,
        }
    }

    // -------------------------------------------------------------------------
    // Sorting
    // -------------------------------------------------------------------------

    /// Replaces the sorting state.
    pub fn set_sorting(&mut self, sorting: SortingState) -> TableDirtyFlags {
        if sorting == self.state.sorting {
            return TableDirtyFlags::NONE;
        }
        self.state.sorting = sorting;
        let mut dirty = TableDirtyFlags::SORTING;
        dirty |= self.apply_auto_reset_page_index();
        self.commit(dirty, RecomputeMask::SORT)
    }

    /// Resets sorting to empty (`default_state = true`) or `initial_state.sorting`.
    pub fn reset_sorting(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            Vec::new()
        } else {
            self.initial_state.sorting.clone()
        };
        self.set_sorting(target)
    }

    /// Toggles or explicitly sets sorting for `column_id`.
    pub fn toggle_sort(
        &mut self,
        column_id: &str,
        explicit_desc: Option<bool>,
        multi: bool,
    ) -> TableDirtyFlags {
        let Some(col) = ColumnDef::find_column(&self.columns, column_id) else {
            return TableDirtyFlags::NONE;
        };
        let Some(next) = compute_toggled_sorting(
            col,
            &self.state.sorting,
            explicit_desc,
            multi,
            &self.data,
            &self.filtered_indices,
            &self.options,
        ) else {
            return TableDirtyFlags::NONE;
        };
        self.set_sorting(next)
    }

    /// Clears sorting for `column_id` if present.
    pub fn clear_column_sort(&mut self, column_id: &str) -> TableDirtyFlags {
        if !self.state.sorting.iter().any(|s| s.id == column_id) {
            return TableDirtyFlags::NONE;
        }
        let next = self
            .state
            .sorting
            .iter()
            .filter(|s| s.id != column_id)
            .cloned()
            .collect();
        self.set_sorting(next)
    }

    /// Returns the active [`SortDirection`] for `column_id`.
    pub fn column_sort_direction(&self, column_id: &str) -> SortDirection {
        self.state
            .sorting
            .iter()
            .find(|s| s.id == column_id)
            .map_or(SortDirection::None, ColumnSort::direction)
    }

    /// Returns the zero-based priority index of `column_id` in `sorting`, if active.
    pub fn column_sort_index(&self, column_id: &str) -> Option<usize> {
        self.state.sorting.iter().position(|s| s.id == column_id)
    }

    /// Returns `true` if `column_id` exists and can be sorted under current options.
    pub fn can_sort_column(&self, column_id: &str) -> bool {
        ColumnDef::find_column(&self.columns, column_id)
            .is_some_and(|col| col.can_sort(&self.options))
    }

    // -------------------------------------------------------------------------
    // Filtering & Faceting
    // -------------------------------------------------------------------------

    /// Replaces the column filters state.
    pub fn set_column_filters(&mut self, filters: ColumnFiltersState) -> TableDirtyFlags {
        if filters == self.state.column_filters {
            return TableDirtyFlags::NONE;
        }
        self.state.column_filters = filters;
        let mut dirty = TableDirtyFlags::FILTERING;
        dirty |= self.apply_auto_reset_page_index();
        self.commit(dirty, RecomputeMask::FILTER)
    }

    /// Resets column filters to empty (`default_state = true`) or `initial_state.column_filters`.
    pub fn reset_column_filters(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            Vec::new()
        } else {
            self.initial_state.column_filters.clone()
        };
        self.set_column_filters(target)
    }

    /// Sets or updates the column filter for `column_id`.
    ///
    /// Automatically removes blank/empty filter values per [`auto_remove_filter_value`].
    pub fn set_column_filter(&mut self, column_id: &str, value: FilterValue) -> TableDirtyFlags {
        let default_strategy = FilterStrategy::<T>::Auto;
        let strategy = ColumnDef::find_column(&self.columns, column_id)
            .map_or(&default_strategy, |col| &col.filter_strategy);

        if auto_remove_filter_value(strategy, &value) {
            return self.clear_column_filter(column_id);
        }

        let mut next = self.state.column_filters.clone();
        if let Some(existing) = next.iter_mut().find(|f| f.id == column_id) {
            existing.value = value;
        } else {
            next.push(ColumnFilter::new(column_id, value));
        }
        self.set_column_filters(next)
    }

    /// Clears the column filter for `column_id` if present.
    pub fn clear_column_filter(&mut self, column_id: &str) -> TableDirtyFlags {
        if !self.state.column_filters.iter().any(|f| f.id == column_id) {
            return TableDirtyFlags::NONE;
        }
        let next = self
            .state
            .column_filters
            .iter()
            .filter(|f| f.id != column_id)
            .cloned()
            .collect();
        self.set_column_filters(next)
    }

    /// Returns the active [`FilterValue`] for `column_id`, if any.
    pub fn column_filter_value(&self, column_id: &str) -> Option<&FilterValue> {
        self.state
            .column_filters
            .iter()
            .find(|f| f.id == column_id)
            .map(|f| &f.value)
    }

    /// Sets or clears the global filter query (`Some("")` is normalized to `None`).
    pub fn set_global_filter(&mut self, value: Option<String>) -> TableDirtyFlags {
        let normalized = value.filter(|s| {
            !auto_remove_filter_value(
                &self.options.global_filter_strategy,
                &FilterValue::Text(s.clone()),
            )
        });
        if normalized == self.state.global_filter {
            return TableDirtyFlags::NONE;
        }
        self.state.global_filter = normalized;
        let mut dirty = TableDirtyFlags::FILTERING;
        dirty |= self.apply_auto_reset_page_index();
        self.commit(dirty, RecomputeMask::FILTER)
    }

    /// Resets the global filter to `None` (`default_state = true`) or `initial_state.global_filter`.
    pub fn reset_global_filter(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            None
        } else {
            self.initial_state.global_filter.clone()
        };
        self.set_global_filter(target)
    }

    /// Returns the active global filter string, if any.
    #[inline]
    pub fn global_filter(&self) -> Option<&str> {
        self.state.global_filter.as_deref()
    }

    /// Returns self-excluding faceted row indices for `column_id` in `O(N)`.
    pub fn faceted_row_indices(&self, column_id: &str) -> Vec<usize> {
        faceted_row_indices_from_matrix(
            self.data.len(),
            &self.pass_matrix,
            Some(column_id),
            false,
        )
    }

    /// Returns self-excluding faceted row indices for the global filter (`__global__`) in `O(N)`.
    pub fn global_faceted_row_indices(&self) -> Vec<usize> {
        faceted_row_indices_from_matrix(self.data.len(), &self.pass_matrix, None, true)
    }

    /// Computes self-excluding faceted unique value counts for `column_id`.
    pub fn faceted_unique_values(&self, column_id: &str) -> BTreeMap<FacetKey, usize> {
        let row_indices = self.faceted_row_indices(column_id);
        compute_faceted_unique_values(&self.data, &row_indices, &self.columns, &[column_id])
    }

    /// Computes self-excluding faceted unique value counts across all globally filterable columns.
    pub fn global_faceted_unique_values(&self) -> BTreeMap<FacetKey, usize> {
        let row_indices = self.global_faceted_row_indices();
        let target_ids: Vec<&str> = self
            .leaf_columns()
            .into_iter()
            .filter(|col| col.can_global_filter(&self.options))
            .map(|col| col.id.as_str())
            .collect();
        compute_faceted_unique_values(&self.data, &row_indices, &self.columns, &target_ids)
    }

    /// Computes self-excluding faceted `(min, max)` finite numeric bounds for `column_id`.
    pub fn faceted_min_max_values(&self, column_id: &str) -> Option<(f64, f64)> {
        let row_indices = self.faceted_row_indices(column_id);
        compute_faceted_min_max_values(&self.data, &row_indices, &self.columns, &[column_id])
    }

    /// Computes self-excluding faceted `(min, max)` finite numeric bounds across all globally
    /// filterable columns.
    pub fn global_faceted_min_max_values(&self) -> Option<(f64, f64)> {
        let row_indices = self.global_faceted_row_indices();
        let target_ids: Vec<&str> = self
            .leaf_columns()
            .into_iter()
            .filter(|col| col.can_global_filter(&self.options))
            .map(|col| col.id.as_str())
            .collect();
        compute_faceted_min_max_values(&self.data, &row_indices, &self.columns, &target_ids)
    }

    // -------------------------------------------------------------------------
    // Row Selection
    // -------------------------------------------------------------------------

    /// Returns `true` if the row at `row_idx` can be selected under current options.
    #[inline]
    pub fn can_select_row(&self, row_idx: usize) -> bool {
        selection::can_select_row(&self.data, row_idx, &self.options)
    }

    /// Returns `true` if `row_id` is currently selected.
    #[inline]
    pub fn is_row_selected(&self, row_id: &str) -> bool {
        self.state.row_selection.contains(row_id)
    }

    /// Toggles selection for `row_id`.
    pub fn toggle_row_selected(&mut self, row_id: &str) -> TableDirtyFlags {
        let next = !self.is_row_selected(row_id);
        self.set_row_selected(row_id, next)
    }

    /// Explicitly selects or deselects `row_id`, honoring `can_select_row` and
    /// single-select mode when `!options.enable_multi_row_selection`.
    pub fn set_row_selected(&mut self, row_id: &str, selected: bool) -> TableDirtyFlags {
        let Some(row_idx) = self.row_index_by_id(row_id) else {
            return TableDirtyFlags::NONE;
        };
        if !self.can_select_row(row_idx) {
            return TableDirtyFlags::NONE;
        }

        if selected {
            if !self.options.enable_multi_row_selection {
                if self.state.row_selection.len() == 1
                    && self.state.row_selection.contains(row_id)
                {
                    return TableDirtyFlags::NONE;
                }
                self.state.row_selection.clear();
                self.state.row_selection.insert(String::from(row_id));
                return self.commit(TableDirtyFlags::SELECTION, RecomputeMask::NONE);
            }
            if !self.state.row_selection.insert(String::from(row_id)) {
                return TableDirtyFlags::NONE;
            }
            self.commit(TableDirtyFlags::SELECTION, RecomputeMask::NONE)
        } else {
            if !self.state.row_selection.remove(row_id) {
                return TableDirtyFlags::NONE;
            }
            self.commit(TableDirtyFlags::SELECTION, RecomputeMask::NONE)
        }
    }

    /// Selects or deselects all selectable filtered rows.
    pub fn toggle_all_rows_selected(&mut self, selected: Option<bool>) -> TableDirtyFlags {
        let target = selected.unwrap_or_else(|| !self.is_all_rows_selected());
        let changed = selection::apply_select_indices(
            &self.data,
            &self.filtered_indices,
            &self.row_ids,
            &mut self.state.row_selection,
            &self.options,
            target,
        );
        if changed {
            self.commit(TableDirtyFlags::SELECTION, RecomputeMask::NONE)
        } else {
            TableDirtyFlags::NONE
        }
    }

    /// Selects or deselects all selectable rows on the current page.
    pub fn toggle_all_page_rows_selected(&mut self, selected: Option<bool>) -> TableDirtyFlags {
        let target = selected.unwrap_or_else(|| !self.is_all_page_rows_selected());
        let page_slice = &self.sorted_indices[self.page_range.clone()];
        let changed = selection::apply_select_indices(
            &self.data,
            page_slice,
            &self.row_ids,
            &mut self.state.row_selection,
            &self.options,
            target,
        );
        if changed {
            self.commit(TableDirtyFlags::SELECTION, RecomputeMask::NONE)
        } else {
            TableDirtyFlags::NONE
        }
    }

    /// Returns `true` if every selectable filtered row is selected (and at least one exists).
    pub fn is_all_rows_selected(&self) -> bool {
        selection::is_all_indices_selected(
            &self.data,
            &self.filtered_indices,
            &self.row_ids,
            &self.state.row_selection,
            &self.options,
        )
    }

    /// Returns `true` if at least one row ID is selected.
    #[inline]
    pub fn is_some_rows_selected(&self) -> bool {
        !self.state.row_selection.is_empty()
    }

    /// Returns `true` if every selectable row on the current page is selected.
    ///
    /// Returns `false` when the current page has 0 selectable rows.
    pub fn is_all_page_rows_selected(&self) -> bool {
        selection::is_all_indices_selected(
            &self.data,
            self.page_indices(),
            &self.row_ids,
            &self.state.row_selection,
            &self.options,
        )
    }

    /// Returns `true` if at least one selectable row on the current page is selected.
    pub fn is_some_page_rows_selected(&self) -> bool {
        selection::is_some_indices_selected(
            &self.data,
            self.page_indices(),
            &self.row_ids,
            &self.state.row_selection,
            &self.options,
        )
    }

    /// Number of selected row IDs in `state.row_selection`.
    #[inline]
    pub fn selected_count(&self) -> usize {
        self.state.row_selection.len()
    }

    /// Original row indices of all currently selected rows present in `data`.
    pub fn selected_row_indices(&self) -> Vec<usize> {
        (0..self.data.len())
            .filter(|&idx| self.state.row_selection.contains(&self.row_ids[idx]))
            .collect()
    }

    /// Original row indices of selected rows within the cached `filtered_indices`.
    pub fn filtered_selected_row_indices(&self) -> Vec<usize> {
        self.filtered_indices
            .iter()
            .copied()
            .filter(|&idx| self.state.row_selection.contains(&self.row_ids[idx]))
            .collect()
    }

    /// Count of selected rows within the cached `filtered_indices`.
    pub fn filtered_selected_count(&self) -> usize {
        self.filtered_indices
            .iter()
            .filter(|&&idx| self.state.row_selection.contains(&self.row_ids[idx]))
            .count()
    }

    /// Replaces the row selection state.
    pub fn set_row_selection(&mut self, selection_state: RowSelectionState) -> TableDirtyFlags {
        if selection_state == self.state.row_selection {
            return TableDirtyFlags::NONE;
        }
        self.state.row_selection = selection_state;
        self.commit(TableDirtyFlags::SELECTION, RecomputeMask::NONE)
    }

    /// Resets row selection to empty (`default_state = true`) or `initial_state.row_selection`.
    pub fn reset_row_selection(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            RowSelectionState::new()
        } else {
            self.initial_state.row_selection.clone()
        };
        self.set_row_selection(target)
    }

    // -------------------------------------------------------------------------
    // Column Visibility
    // -------------------------------------------------------------------------

    /// Returns `true` if the column (leaf or group) is visible.
    ///
    /// Group columns are visible iff at least one descendant leaf is visible.
    #[inline]
    pub fn is_column_visible(&self, id: &str) -> bool {
        visibility::is_column_visible(&self.columns, &self.state.column_visibility, id)
    }

    /// Returns `true` if the column exists and can be hidden under current options.
    #[inline]
    pub fn can_hide_column(&self, id: &str) -> bool {
        ColumnDef::find_column(&self.columns, id).is_some_and(|col| col.can_hide(&self.options))
    }

    /// Toggles or explicitly sets visibility for a leaf or group column.
    ///
    /// No-op if `!can_hide_column(id)`. Group columns toggle all hideable descendant leaves.
    pub fn toggle_column_visibility(&mut self, id: &str, visible: Option<bool>) -> TableDirtyFlags {
        let Some(next) = visibility::compute_toggled_column_visibility(
            &self.columns,
            &self.options,
            &self.state.column_visibility,
            id,
            visible,
        ) else {
            return TableDirtyFlags::NONE;
        };
        self.set_column_visibility(next)
    }

    /// Shows or hides all hideable leaf columns (non-hideable columns stay visible).
    pub fn toggle_all_columns_visible(&mut self, visible: Option<bool>) -> TableDirtyFlags {
        let Some(next) = visibility::compute_toggled_all_columns_visibility(
            &self.columns,
            &self.options,
            &self.state.column_visibility,
            visible,
        ) else {
            return TableDirtyFlags::NONE;
        };
        self.set_column_visibility(next)
    }

    /// Returns `true` if every leaf column is visible.
    pub fn is_all_columns_visible(&self) -> bool {
        self.leaf_columns()
            .into_iter()
            .all(|col| visibility::is_column_def_visible(col, &self.state.column_visibility))
    }

    /// Returns `true` if at least one leaf column is visible.
    pub fn is_some_columns_visible(&self) -> bool {
        self.leaf_columns()
            .into_iter()
            .any(|col| visibility::is_column_def_visible(col, &self.state.column_visibility))
    }

    /// Replaces column visibility state and rebuilds cached `header_groups`.
    pub fn set_column_visibility(
        &mut self,
        visibility_state: ColumnVisibilityState,
    ) -> TableDirtyFlags {
        if visibility_state == self.state.column_visibility {
            return TableDirtyFlags::NONE;
        }
        self.state.column_visibility = visibility_state;
        self.commit(TableDirtyFlags::VISIBILITY, RecomputeMask::HEADERS)
    }

    /// Resets column visibility to empty (`default_state = true`) or `initial_state.column_visibility`.
    pub fn reset_column_visibility(&mut self, default_state: bool) -> TableDirtyFlags {
        let target = if default_state {
            ColumnVisibilityState::new()
        } else {
            self.initial_state.column_visibility.clone()
        };
        self.set_column_visibility(target)
    }

    // -------------------------------------------------------------------------
    // Bulk Setters
    // -------------------------------------------------------------------------

    /// Replaces the row dataset, disambiguates row IDs, and recomputes the pipeline.
    pub fn set_data(&mut self, data: Vec<T>) -> TableDirtyFlags {
        self.data = data;
        let mut dirty = TableDirtyFlags::DATA;
        let mut mask = RecomputeMask::NONE;
        mask.insert(RecomputeMask::ROW_IDS);
        mask.insert(RecomputeMask::DATA_GEN);
        mask.insert(RecomputeMask::FILTER);

        if self
            .options
            .auto_reset_all
            .unwrap_or(self.options.auto_reset_sorting)
            && !self.state.sorting.is_empty()
        {
            self.state.sorting.clear();
            dirty |= TableDirtyFlags::SORTING;
        }

        dirty |= self.apply_auto_reset_page_index();
        self.commit(dirty, mask)
    }

    /// Replaces column definitions, recomputing filtering/sorting/pagination and header groups.
    pub fn set_columns(&mut self, columns: Vec<ColumnDef<T>>) -> TableDirtyFlags {
        self.columns = columns;
        let mut mask = RecomputeMask::NONE;
        mask.insert(RecomputeMask::FILTER);
        mask.insert(RecomputeMask::HEADERS);
        self.commit(TableDirtyFlags::COLUMNS, mask)
    }

    /// Replaces table options and recomputes affected stages.
    pub fn set_options(&mut self, options: TableOptions<T>) -> TableDirtyFlags {
        let mut dirty = TableDirtyFlags::NONE;
        let mut mask = RecomputeMask::NONE;

        let row_id_changed = match (&self.options.row_id_extractor, &options.row_id_extractor) {
            (None, None) => false,
            (Some(a), Some(b)) => !alloc::sync::Arc::ptr_eq(a, b),
            _ => true,
        };
        if row_id_changed {
            dirty |= TableDirtyFlags::DATA;
            mask.insert(RecomputeMask::ROW_IDS);
        }

        let filter_opts_changed = self.options.manual_filtering != options.manual_filtering
            || self.options.enable_column_filters != options.enable_column_filters
            || self.options.enable_global_filter != options.enable_global_filter
            || !filter_strategy_shallow_eq(
                &self.options.global_filter_strategy,
                &options.global_filter_strategy,
            );
        if filter_opts_changed {
            dirty |= TableDirtyFlags::FILTERING;
            mask.insert(RecomputeMask::FILTER);
        }

        let sort_opts_changed = self.options.manual_sorting != options.manual_sorting
            || self.options.enable_sorting != options.enable_sorting
            || self.options.enable_multi_sort != options.enable_multi_sort
            || self.options.enable_sorting_removal != options.enable_sorting_removal
            || self.options.enable_multi_remove != options.enable_multi_remove
            || self.options.max_multi_sort_col_count != options.max_multi_sort_col_count
            || self.options.sort_first_dir != options.sort_first_dir;
        if sort_opts_changed {
            dirty |= TableDirtyFlags::SORTING;
            mask.insert(RecomputeMask::SORT);
        }

        let page_opts_changed = self.options.manual_pagination != options.manual_pagination
            || self.options.page_count != options.page_count
            || self.options.row_count != options.row_count;
        if page_opts_changed {
            dirty |= TableDirtyFlags::PAGINATION;
            mask.insert(RecomputeMask::PAGINATE);
        }

        let selection_opts_changed = self.options.enable_row_selection
            != options.enable_row_selection
            || self.options.enable_multi_row_selection != options.enable_multi_row_selection
            || match (&self.options.row_selectable, &options.row_selectable) {
                (None, None) => false,
                (Some(a), Some(b)) => !alloc::sync::Arc::ptr_eq(a, b),
                _ => true,
            };
        if selection_opts_changed {
            dirty |= TableDirtyFlags::SELECTION;
        }

        if self.options.enable_hiding != options.enable_hiding {
            dirty |= TableDirtyFlags::VISIBILITY;
        }

        self.options = options;
        self.commit(dirty, mask)
    }

    /// Replaces the entire [`TableState`], emitting exact [`TableDirtyFlags`] for only the
    /// slices that actually changed and recomputing only affected stages.
    pub fn set_state(&mut self, mut state: TableState) -> TableDirtyFlags {
        state.pagination =
            PaginationState::new(state.pagination.page_index, state.pagination.page_size);

        let mut dirty = TableDirtyFlags::NONE;
        let mut mask = RecomputeMask::NONE;

        if state.column_filters != self.state.column_filters
            || state.global_filter != self.state.global_filter
        {
            dirty |= TableDirtyFlags::FILTERING;
            mask.insert(RecomputeMask::FILTER);
        }
        if state.sorting != self.state.sorting {
            dirty |= TableDirtyFlags::SORTING;
            mask.insert(RecomputeMask::SORT);
        }
        if state.pagination != self.state.pagination {
            dirty |= TableDirtyFlags::PAGINATION;
            mask.insert(RecomputeMask::PAGINATE);
        }
        if state.row_selection != self.state.row_selection {
            dirty |= TableDirtyFlags::SELECTION;
        }
        if state.column_visibility != self.state.column_visibility {
            dirty |= TableDirtyFlags::VISIBILITY;
            mask.insert(RecomputeMask::HEADERS);
        }

        if dirty.is_empty() {
            return TableDirtyFlags::NONE;
        }

        self.state = state;
        self.commit(dirty, mask)
    }
}

fn filter_strategy_shallow_eq<T>(a: &FilterStrategy<T>, b: &FilterStrategy<T>) -> bool {
    match (a, b) {
        (FilterStrategy::Custom(fa), FilterStrategy::Custom(fb)) => {
            alloc::sync::Arc::ptr_eq(fa, fb)
        }
        _ => core::mem::discriminant(a) == core::mem::discriminant(b),
    }
}
