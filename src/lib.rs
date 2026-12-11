//! Pure Rust, `#![no_std] + alloc` UI- and runtime-agnostic headless data-table engine.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod column;
pub mod dirty;
pub mod facet;
pub mod filter;
pub mod header;
pub mod pagination;
pub mod pipeline;
pub mod selection;
pub mod sort;
pub mod state;
pub mod value;
pub mod visibility;

pub use column::{
    AccessorFn, ColumnAlign, ColumnDef, ColumnKind, CustomFilterFn, CustomSortFn, FilterStrategy,
    PageCountOption, RowIdExtractor, RowSelectableFn, SortFirstDir, SortStrategy, SortUndefined,
    TableOptions, UniqueValuesFn,
};
pub use dirty::TableDirtyFlags;
pub use facet::{
    compute_faceted_min_max_values, compute_faceted_unique_values, faceted_row_indices_from_matrix,
};
pub use filter::{
    FilterPassMatrix, FilteredResult, ResolvedFilterValue, auto_remove_filter_value,
    evaluate_filters, resolve_filter_value,
};
pub use header::{HeaderCell, HeaderGroup, build_header_groups};
pub use pipeline::{DuplicateRowId, PipelineGenerations, TableCore};
pub use sort::{
    compare_alphanumeric, compare_basic, compare_datetime, compare_text, compute_toggled_sorting,
    next_sorting_order, resolve_first_sort_dir, sort_row_indices,
};
pub use state::{
    ColumnFilter, ColumnFiltersState, ColumnSort, ColumnVisibilityState, FilterValue,
    PaginationState, RowSelectionState, SortDirection, SortingState, TableState,
};
pub use value::{CellValue, FacetKey};
