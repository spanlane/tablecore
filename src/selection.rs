//! Row selection helper functions matching `@tanstack/table-core` `rowSelectionFeature.utils.ts`.

use alloc::string::String;

use crate::column::TableOptions;
use crate::state::RowSelectionState;

/// Evaluates whether the row at `row_idx` in `data` can be selected under `options`.
#[inline]
pub fn can_select_row<T>(data: &[T], row_idx: usize, options: &TableOptions<T>) -> bool {
    if !options.enable_row_selection {
        return false;
    }
    let Some(row) = data.get(row_idx) else {
        return false;
    };
    match &options.row_selectable {
        Some(pred) => pred(row, row_idx),
        None => true,
    }
}

/// Returns `true` if every selectable row in `row_indices` is selected, and at least one
/// selectable row exists in `row_indices`.
pub fn is_all_indices_selected<T>(
    data: &[T],
    row_indices: &[usize],
    row_ids: &[String],
    selection: &RowSelectionState,
    options: &TableOptions<T>,
) -> bool {
    let mut saw_selectable = false;
    for &row_idx in row_indices {
        if !can_select_row(data, row_idx, options) {
            continue;
        }
        saw_selectable = true;
        if !selection.contains(&row_ids[row_idx]) {
            return false;
        }
    }
    saw_selectable
}

/// Returns `true` if at least one selectable row in `row_indices` is selected.
pub fn is_some_indices_selected<T>(
    data: &[T],
    row_indices: &[usize],
    row_ids: &[String],
    selection: &RowSelectionState,
    options: &TableOptions<T>,
) -> bool {
    row_indices
        .iter()
        .any(|&row_idx| can_select_row(data, row_idx, options) && selection.contains(&row_ids[row_idx]))
}

/// Applies a bulk select/deselect operation over all selectable rows in `row_indices`.
///
/// Returns `true` if `selection` was modified.
pub fn apply_select_indices<T>(
    data: &[T],
    row_indices: &[usize],
    row_ids: &[String],
    selection: &mut RowSelectionState,
    options: &TableOptions<T>,
    target: bool,
) -> bool {
    let mut changed = false;
    if target {
        for &row_idx in row_indices {
            if can_select_row(data, row_idx, options) && selection.insert(row_ids[row_idx].clone()) {
                changed = true;
            }
        }
    } else {
        for &row_idx in row_indices {
            if can_select_row(data, row_idx, options) && selection.remove(&row_ids[row_idx]) {
                changed = true;
            }
        }
    }
    changed
}
