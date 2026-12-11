//! Self-excluding column and global faceting engine (`O(N)` via [`FilterPassMatrix`]).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::column::ColumnDef;
use crate::filter::FilterPassMatrix;
use crate::value::{CellValue, FacetKey, canonical_f64};

/// Computes the self-excluding faceted row indices in `O(N)` directly from `pass_matrix`
/// without re-running filter predicates.
///
/// - For a column facet `C`: pass `excluded_column_id = Some(C)`, `exclude_global = false`.
/// - For the global facet (`__global__`): pass `excluded_column_id = None`, `exclude_global = true`.
pub fn faceted_row_indices_from_matrix(
    row_count: usize,
    pass_matrix: &FilterPassMatrix,
    excluded_column_id: Option<&str>,
    exclude_global: bool,
) -> Vec<usize> {
    let limit = row_count.min(pass_matrix.row_count());
    let mut indices = Vec::with_capacity(limit);
    for row_idx in 0..limit {
        if pass_matrix.passes_excluding(row_idx, excluded_column_id, exclude_global) {
            indices.push(row_idx);
        }
    }
    indices
}

/// Aggregates unique [`FacetKey`] frequencies across `row_indices` for `target_column_ids`.
///
/// - Preserves [`FacetKey::Null`] counts.
/// - Uses `col.accessor_unique_values` when configured; otherwise falls back to `col.accessor`
///   and flattens top-level [`CellValue::List`] values.
/// - Skips display-only columns with neither accessor nor unique-values extractor.
pub fn compute_faceted_unique_values<T>(
    data: &[T],
    row_indices: &[usize],
    columns: &[ColumnDef<T>],
    target_column_ids: &[&str],
) -> BTreeMap<FacetKey, usize> {
    let mut counts = BTreeMap::new();
    if row_indices.is_empty() || target_column_ids.is_empty() {
        return counts;
    }

    let resolved_cols: Vec<&ColumnDef<T>> = target_column_ids
        .iter()
        .filter_map(|id| ColumnDef::find_column(columns, id))
        .collect();

    if resolved_cols.is_empty() {
        return counts;
    }

    for &row_idx in row_indices {
        let Some(row) = data.get(row_idx) else {
            continue;
        };

        for col in &resolved_cols {
            if let Some(unique_fn) = &col.accessor_unique_values {
                for val in unique_fn(row) {
                    *counts.entry(FacetKey::from(val)).or_insert(0) += 1;
                }
            } else if let Some(acc) = &col.accessor {
                match acc(row) {
                    CellValue::List(items) => {
                        for item in items {
                            *counts.entry(FacetKey::from(item)).or_insert(0) += 1;
                        }
                    }
                    val => {
                        *counts.entry(FacetKey::from(val)).or_insert(0) += 1;
                    }
                }
            }
        }
    }

    counts
}

/// Computes the minimum and maximum finite numeric values across `row_indices` for
/// `target_column_ids`.
///
/// Ignores `NaN`, non-finite (`±inf`), and non-numeric values. Returns `None` when
/// no finite numeric value exists.
pub fn compute_faceted_min_max_values<T>(
    data: &[T],
    row_indices: &[usize],
    columns: &[ColumnDef<T>],
    target_column_ids: &[&str],
) -> Option<(f64, f64)> {
    if row_indices.is_empty() || target_column_ids.is_empty() {
        return None;
    }

    let resolved_cols: Vec<&ColumnDef<T>> = target_column_ids
        .iter()
        .filter_map(|id| ColumnDef::find_column(columns, id))
        .filter(|col| col.accessor.is_some())
        .collect();

    if resolved_cols.is_empty() {
        return None;
    }

    let mut min_val = f64::INFINITY;
    let mut max_val = f64::NEG_INFINITY;
    let mut found = false;

    for &row_idx in row_indices {
        let Some(row) = data.get(row_idx) else {
            continue;
        };

        for col in &resolved_cols {
            let Some(acc) = &col.accessor else {
                continue;
            };
            if let Some(raw) = acc(row).as_f64()
                && raw.is_finite()
            {
                let v = canonical_f64(raw);
                found = true;
                if v < min_val {
                    min_val = v;
                }
                if v > max_val {
                    max_val = v;
                }
            }
        }
    }

    if found {
        Some((min_val, max_val))
    } else {
        None
    }
}
