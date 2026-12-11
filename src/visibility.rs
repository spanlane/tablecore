//! Column visibility helper functions matching `@tanstack/table-core` `columnVisibilityFeature.utils.ts`.

use crate::column::{ColumnDef, TableOptions};
use crate::state::ColumnVisibilityState;

/// Evaluates whether `column` is visible under `visibility`.
///
/// Leaf columns default to `true` when absent from `visibility`.
/// Group columns are visible iff at least one descendant leaf column is visible.
pub fn is_column_def_visible<T>(
    column: &ColumnDef<T>,
    visibility: &ColumnVisibilityState,
) -> bool {
    if column.sub_columns.is_empty() {
        visibility.get(&column.id).copied().unwrap_or(true)
    } else {
        column
            .sub_columns
            .iter()
            .any(|child| is_column_def_visible(child, visibility))
    }
}

/// Evaluates whether the column identified by `id` is visible.
pub fn is_column_visible<T>(
    columns: &[ColumnDef<T>],
    visibility: &ColumnVisibilityState,
    id: &str,
) -> bool {
    match ColumnDef::find_column(columns, id) {
        Some(col) => is_column_def_visible(col, visibility),
        None => visibility.get(id).copied().unwrap_or(true),
    }
}

/// Computes the next [`ColumnVisibilityState`] when toggling a single leaf or group column.
///
/// Returns `None` if the column does not exist, cannot be hidden, or if the resulting
/// visibility map is identical to `visibility`.
pub fn compute_toggled_column_visibility<T>(
    columns: &[ColumnDef<T>],
    options: &TableOptions<T>,
    visibility: &ColumnVisibilityState,
    id: &str,
    explicit_visible: Option<bool>,
) -> Option<ColumnVisibilityState> {
    let col = ColumnDef::find_column(columns, id)?;
    if !col.can_hide(options) {
        return None;
    }

    let target = explicit_visible.unwrap_or_else(|| !is_column_def_visible(col, visibility));
    let mut next = visibility.clone();

    if col.sub_columns.is_empty() {
        next.insert(col.id.clone(), target);
    } else {
        for leaf in ColumnDef::leaf_columns(&col.sub_columns) {
            if leaf.can_hide(options) {
                next.insert(leaf.id.clone(), target);
            }
        }
    }

    if next == *visibility {
        None
    } else {
        Some(next)
    }
}

/// Computes the next [`ColumnVisibilityState`] when showing or hiding all hideable leaf columns.
///
/// Non-hideable leaf columns remain visible when hiding all columns (`target == false`).
pub fn compute_toggled_all_columns_visibility<T>(
    columns: &[ColumnDef<T>],
    options: &TableOptions<T>,
    visibility: &ColumnVisibilityState,
    explicit_visible: Option<bool>,
) -> Option<ColumnVisibilityState> {
    let leaves = ColumnDef::leaf_columns(columns);
    let all_visible = leaves
        .iter()
        .all(|leaf| visibility.get(&leaf.id).copied().unwrap_or(true));
    let target = explicit_visible.unwrap_or(!all_visible);

    let mut next = visibility.clone();
    for leaf in leaves {
        let leaf_visible = if target {
            true
        } else {
            !leaf.can_hide(options)
        };
        next.insert(leaf.id.clone(), leaf_visible);
    }

    if next == *visibility {
        None
    } else {
        Some(next)
    }
}
