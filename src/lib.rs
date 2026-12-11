//! Pure Rust, `#![no_std] + alloc` UI- and runtime-agnostic headless data-table engine.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod column;
pub mod dirty;
pub mod header;
pub mod state;
pub mod value;

pub use column::{
    AccessorFn, ColumnAlign, ColumnDef, ColumnKind, CustomFilterFn, CustomSortFn, FilterStrategy,
    RowIdExtractor, RowSelectableFn, SortFirstDir, SortStrategy, SortUndefined, TableOptions,
    UniqueValuesFn,
};
pub use dirty::TableDirtyFlags;
pub use header::{HeaderCell, HeaderGroup, build_header_groups};
pub use state::{
    ColumnFilter, ColumnFiltersState, ColumnSort, ColumnVisibilityState, FilterValue,
    PaginationState, RowSelectionState, SortDirection, SortingState, TableState,
};
pub use value::{CellValue, FacetKey};
