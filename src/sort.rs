//! Zero-allocation alphanumeric sorting, Schwartzian sort-key precomputation,
//! multi-column sort engine, and sort-toggle state reducers.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::column::{
    ColumnDef, CustomSortFn, SortFirstDir, SortStrategy, SortUndefined, TableOptions,
};
use crate::state::{ColumnSort, SortDirection, SortingState};
use crate::value::{CellValue, canonical_f64};

/// Zero-allocation natural alphanumeric string comparator matching TanStack Table v9.
///
/// Splits both strings inline into alternating ASCII digit (`b'0'..=b'9'`) and
/// non-digit chunks without heap allocation:
/// - Non-digit (string) chunks sort lexicographically and always sort **before**
///   numeric chunks when chunk types differ at the same position.
/// - Numeric chunks strip leading `'0'` bytes and compare by exact arbitrary-precision
///   integer value (significant digit count first, then digit bytes lexicographically).
/// - When one side is exhausted, the tie-breaker compares the count of remaining
///   non-empty chunks.
pub fn compare_alphanumeric(a: &str, b: &str) -> Ordering {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    let mut ai = 0usize;
    let mut bi = 0usize;

    while ai < a_bytes.len() && bi < b_bytes.len() {
        let a_is_num = a_bytes[ai].is_ascii_digit();
        let b_is_num = b_bytes[bi].is_ascii_digit();

        let a_end = find_chunk_end(a_bytes, ai, a_is_num);
        let b_end = find_chunk_end(b_bytes, bi, b_is_num);

        // Both are non-digit string chunks.
        if !a_is_num && !b_is_num {
            let ord = a_bytes[ai..a_end].cmp(&b_bytes[bi..b_end]);
            if ord != Ordering::Equal {
                return ord;
            }
            ai = a_end;
            bi = b_end;
            continue;
        }

        // Mixed chunk types: non-digit string chunk sorts before numeric chunk.
        if a_is_num != b_is_num {
            return if a_is_num {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }

        // Both are numeric chunks: compare by arbitrary-precision value.
        let ord = compare_numeric_chunks(&a_bytes[ai..a_end], &b_bytes[bi..b_end]);
        if ord != Ordering::Equal {
            return ord;
        }

        ai = a_end;
        bi = b_end;
    }

    // One side is exhausted: compare remaining non-empty chunk counts.
    count_remaining_chunks(a_bytes, ai).cmp(&count_remaining_chunks(b_bytes, bi))
}

#[inline]
fn find_chunk_end(bytes: &[u8], start: usize, is_numeric: bool) -> usize {
    let mut end = start + 1;
    while end < bytes.len() && bytes[end].is_ascii_digit() == is_numeric {
        end += 1;
    }
    end
}

#[inline]
fn compare_numeric_chunks(a: &[u8], b: &[u8]) -> Ordering {
    let a_sig = strip_leading_zeros(a);
    let b_sig = strip_leading_zeros(b);
    a_sig.len().cmp(&b_sig.len()).then_with(|| a_sig.cmp(b_sig))
}

#[inline]
fn strip_leading_zeros(bytes: &[u8]) -> &[u8] {
    let mut idx = 0usize;
    while idx < bytes.len() && bytes[idx] == b'0' {
        idx += 1;
    }
    &bytes[idx..]
}

#[inline]
fn count_remaining_chunks(bytes: &[u8], mut idx: usize) -> usize {
    let mut count = 0usize;
    while idx < bytes.len() {
        count += 1;
        idx = find_chunk_end(bytes, idx, bytes[idx].is_ascii_digit());
    }
    count
}

/// Lexicographical text comparator.
#[inline]
pub fn compare_text(a: &str, b: &str) -> Ordering {
    a.cmp(b)
}

/// Strict total ordering comparator on [`CellValue`].
#[inline]
pub fn compare_basic(a: &CellValue, b: &CellValue) -> Ordering {
    a.cmp_basic(b)
}

/// Chronological comparator on [`CellValue`].
///
/// Compares millisecond timestamps when both values convert via
/// [`CellValue::as_timestamp_ms`], falling back to [`CellValue::cmp_basic`]
/// to preserve strict total ordering across heterogeneous or invalid values.
#[inline]
pub fn compare_datetime(a: &CellValue, b: &CellValue) -> Ordering {
    match (a.as_timestamp_ms(), b.as_timestamp_ms()) {
        (Some(ms_a), Some(ms_b)) => ms_a.cmp(&ms_b),
        _ => a.cmp_basic(b),
    }
}

/// Converts a [`CellValue`] into its normalized sort string, matching
/// TanStack `toString` (`NaN`/`Infinity` -> `""`, `Null` -> `""`).
fn to_sort_string(value: &CellValue, case_insensitive: bool) -> String {
    let raw = match value {
        CellValue::Null => String::new(),
        CellValue::Bool(b) => {
            if *b {
                String::from("true")
            } else {
                String::from("false")
            }
        }
        CellValue::Int(i) => i.to_string(),
        CellValue::Float(f) => {
            if f.is_finite() {
                canonical_f64(*f).to_string()
            } else {
                String::new()
            }
        }
        CellValue::Text(s) => {
            if case_insensitive {
                return s.to_lowercase();
            }
            return s.clone();
        }
        CellValue::TimestampMs(ms) => ms.to_string(),
        CellValue::List(_) => value.to_display_string(),
    };

    if case_insensitive {
        raw.to_lowercase()
    } else {
        raw
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResolvedBuiltInSort {
    Alphanumeric,
    AlphanumericCaseSensitive,
    Text,
    TextCaseSensitive,
    Basic,
    Datetime,
}

/// Resolves `SortStrategy::Auto` by sampling up to 10 already-extracted values.
fn resolve_auto_sort_strategy(values: &[CellValue]) -> ResolvedBuiltInSort {
    let mut is_text = false;
    for value in values.iter().take(10) {
        match value {
            CellValue::TimestampMs(_) => return ResolvedBuiltInSort::Datetime,
            CellValue::Text(s) => {
                is_text = true;
                if s.bytes().any(|b| b.is_ascii_digit()) {
                    return ResolvedBuiltInSort::Alphanumeric;
                }
            }
            _ => {}
        }
    }

    if is_text {
        ResolvedBuiltInSort::Text
    } else {
        ResolvedBuiltInSort::Basic
    }
}

enum PreparedSortKeys<'a, T> {
    Alphanumeric {
        values: Vec<String>,
        is_null: Vec<bool>,
    },
    Text {
        values: Vec<String>,
        is_null: Vec<bool>,
    },
    Basic {
        values: Vec<CellValue>,
        is_null: Vec<bool>,
    },
    Datetime {
        values: Vec<CellValue>,
        is_null: Vec<bool>,
    },
    Custom {
        cmp: &'a CustomSortFn<T>,
        is_null: Option<Vec<bool>>,
    },
}

struct PreparedSort<'a, T> {
    desc: bool,
    sort_undefined: SortUndefined,
    invert_sorting: bool,
    keys: PreparedSortKeys<'a, T>,
}

impl<T> PreparedSort<'_, T> {
    #[inline]
    fn is_null(&self, pos: usize) -> bool {
        match &self.keys {
            PreparedSortKeys::Alphanumeric { is_null, .. }
            | PreparedSortKeys::Text { is_null, .. }
            | PreparedSortKeys::Basic { is_null, .. }
            | PreparedSortKeys::Datetime { is_null, .. } => is_null[pos],
            PreparedSortKeys::Custom { is_null, .. } => {
                is_null.as_ref().is_some_and(|flags| flags[pos])
            }
        }
    }

    #[inline]
    fn compare_values(&self, data: &[T], indices: &[usize], pos_a: usize, pos_b: usize) -> Ordering {
        match &self.keys {
            PreparedSortKeys::Alphanumeric { values, .. } => {
                compare_alphanumeric(&values[pos_a], &values[pos_b])
            }
            PreparedSortKeys::Text { values, .. } => compare_text(&values[pos_a], &values[pos_b]),
            PreparedSortKeys::Basic { values, .. } => {
                compare_basic(&values[pos_a], &values[pos_b])
            }
            PreparedSortKeys::Datetime { values, .. } => {
                compare_datetime(&values[pos_a], &values[pos_b])
            }
            PreparedSortKeys::Custom { cmp, .. } => {
                cmp(&data[indices[pos_a]], &data[indices[pos_b]])
            }
        }
    }
}

fn prepare_column_sort<'a, T>(
    col: &'a ColumnDef<T>,
    sort_entry: &ColumnSort,
    data: &[T],
    indices: &[usize],
) -> PreparedSort<'a, T> {
    let keys = match &col.sort_strategy {
        SortStrategy::Custom(cmp) => {
            let is_null = if col.sort_undefined != SortUndefined::Ignore {
                col.accessor.as_ref().map(|acc| {
                    indices
                        .iter()
                        .map(|&row_idx| acc(&data[row_idx]).is_null())
                        .collect()
                })
            } else {
                None
            };
            PreparedSortKeys::Custom { cmp, is_null }
        }
        strategy => {
            // Schwartzian transform: extract each row's CellValue strictly once (O(N)).
            let raw_values: Vec<CellValue> = match &col.accessor {
                Some(acc) => indices.iter().map(|&row_idx| acc(&data[row_idx])).collect(),
                None => alloc::vec![CellValue::Null; indices.len()],
            };
            let is_null: Vec<bool> = raw_values.iter().map(CellValue::is_null).collect();

            let resolved = match strategy {
                SortStrategy::Auto => resolve_auto_sort_strategy(&raw_values),
                SortStrategy::Alphanumeric => ResolvedBuiltInSort::Alphanumeric,
                SortStrategy::AlphanumericCaseSensitive => {
                    ResolvedBuiltInSort::AlphanumericCaseSensitive
                }
                SortStrategy::Text => ResolvedBuiltInSort::Text,
                SortStrategy::TextCaseSensitive => ResolvedBuiltInSort::TextCaseSensitive,
                SortStrategy::Basic => ResolvedBuiltInSort::Basic,
                SortStrategy::Datetime => ResolvedBuiltInSort::Datetime,
                SortStrategy::Custom(_) => unreachable!(),
            };

            match resolved {
                ResolvedBuiltInSort::Alphanumeric => PreparedSortKeys::Alphanumeric {
                    values: raw_values
                        .iter()
                        .map(|v| to_sort_string(v, true))
                        .collect(),
                    is_null,
                },
                ResolvedBuiltInSort::AlphanumericCaseSensitive => PreparedSortKeys::Alphanumeric {
                    values: raw_values
                        .iter()
                        .map(|v| to_sort_string(v, false))
                        .collect(),
                    is_null,
                },
                ResolvedBuiltInSort::Text => PreparedSortKeys::Text {
                    values: raw_values
                        .iter()
                        .map(|v| to_sort_string(v, true))
                        .collect(),
                    is_null,
                },
                ResolvedBuiltInSort::TextCaseSensitive => PreparedSortKeys::Text {
                    values: raw_values
                        .iter()
                        .map(|v| to_sort_string(v, false))
                        .collect(),
                    is_null,
                },
                ResolvedBuiltInSort::Basic => PreparedSortKeys::Basic {
                    values: raw_values,
                    is_null,
                },
                ResolvedBuiltInSort::Datetime => PreparedSortKeys::Datetime {
                    values: raw_values,
                    is_null,
                },
            }
        }
    };

    PreparedSort {
        desc: sort_entry.desc,
        sort_undefined: col.sort_undefined,
        invert_sorting: col.invert_sorting,
        keys,
    }
}

/// Sorts `indices` according to `sorting`, returning a new vector of row indices.
///
/// - Ignores sort entries for nonexistent columns or columns where `!col.can_sort(options)`.
/// - Precomputes normalized sort keys once per row per active sort column (`O(N)` accessor calls).
/// - Applies `SortUndefined` (`First`/`Last` early-return before `desc`/`invert_sorting`;
///   `Less`/`Greater` flip under `desc`/`invert_sorting`; both `Null` continues to next column).
/// - Ties break deterministically by original row index (`row_a_idx.cmp(&row_b_idx)`).
pub fn sort_row_indices<T>(
    data: &[T],
    indices: &[usize],
    columns: &[ColumnDef<T>],
    sorting: &SortingState,
    options: &TableOptions<T>,
) -> Vec<usize> {
    if indices.is_empty() || sorting.is_empty() {
        return indices.to_vec();
    }

    let mut prepared: Vec<PreparedSort<'_, T>> = Vec::new();
    for sort_entry in sorting {
        let Some(col) = ColumnDef::find_column(columns, &sort_entry.id) else {
            continue;
        };
        if !col.can_sort(options) {
            continue;
        }
        prepared.push(prepare_column_sort(col, sort_entry, data, indices));
    }

    if prepared.is_empty() {
        return indices.to_vec();
    }

    let mut positions: Vec<usize> = (0..indices.len()).collect();
    positions.sort_by(|&pos_a, &pos_b| {
        for entry in &prepared {
            let mut ord = Ordering::Equal;

            if entry.sort_undefined != SortUndefined::Ignore {
                let a_null = entry.is_null(pos_a);
                let b_null = entry.is_null(pos_b);

                if a_null && b_null {
                    continue;
                }

                if a_null || b_null {
                    match entry.sort_undefined {
                        SortUndefined::First => {
                            return if a_null {
                                Ordering::Less
                            } else {
                                Ordering::Greater
                            };
                        }
                        SortUndefined::Last => {
                            return if a_null {
                                Ordering::Greater
                            } else {
                                Ordering::Less
                            };
                        }
                        SortUndefined::Less => {
                            ord = if a_null {
                                Ordering::Less
                            } else {
                                Ordering::Greater
                            };
                        }
                        SortUndefined::Greater => {
                            ord = if a_null {
                                Ordering::Greater
                            } else {
                                Ordering::Less
                            };
                        }
                        SortUndefined::Ignore => unreachable!(),
                    }
                }
            }

            if ord == Ordering::Equal {
                ord = entry.compare_values(data, indices, pos_a, pos_b);
            }

            if ord != Ordering::Equal {
                if entry.desc {
                    ord = ord.reverse();
                }
                if entry.invert_sorting {
                    ord = ord.reverse();
                }
                return ord;
            }
        }

        indices[pos_a].cmp(&indices[pos_b])
    });

    positions.into_iter().map(|pos| indices[pos]).collect()
}

/// Resolves the initial sort direction for `column` when toggling from unsorted.
///
/// Precedence: `column.sort_first_dir` -> `options.sort_first_dir` -> default `Asc`.
/// When resolved to [`SortFirstDir::Auto`], samples up to 10 filtered rows skipping
/// `CellValue::Null`: `Text` starts `Asc`, any other non-null value (or no non-null
/// sample) starts `Desc`.
pub fn resolve_first_sort_dir<T>(
    column: &ColumnDef<T>,
    data: &[T],
    filtered_indices: &[usize],
    options: &TableOptions<T>,
) -> SortDirection {
    match column.sort_first_dir.unwrap_or(options.sort_first_dir) {
        SortFirstDir::Asc => SortDirection::Asc,
        SortFirstDir::Desc => SortDirection::Desc,
        SortFirstDir::Auto => {
            if let Some(acc) = &column.accessor {
                for &row_idx in filtered_indices.iter().take(10) {
                    if let Some(row) = data.get(row_idx) {
                        let val = acc(row);
                        if val.is_null() {
                            continue;
                        }
                        return match val {
                            CellValue::Text(_) => SortDirection::Asc,
                            _ => SortDirection::Desc,
                        };
                    }
                }
            }
            SortDirection::Desc
        }
    }
}

/// Computes the next [`SortDirection`] in `column`'s toggle cycle.
///
/// Respects `options.enable_sorting_removal` and (in multi-sort mode)
/// `options.enable_multi_remove`.
pub fn next_sorting_order<T>(
    column: &ColumnDef<T>,
    sorting: &SortingState,
    data: &[T],
    filtered_indices: &[usize],
    options: &TableOptions<T>,
    multi: bool,
) -> SortDirection {
    let first_dir = resolve_first_sort_dir(column, data, filtered_indices, options);
    let current_dir = sorting
        .iter()
        .find(|s| s.id == column.id)
        .map_or(SortDirection::None, ColumnSort::direction);

    if current_dir == SortDirection::None {
        return first_dir;
    }

    let is_multi = multi && column.can_multi_sort(options);
    if current_dir != first_dir
        && options.enable_sorting_removal
        && (!is_multi || options.enable_multi_remove)
    {
        return SortDirection::None;
    }

    if current_dir == SortDirection::Desc {
        SortDirection::Asc
    } else {
        SortDirection::Desc
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortAction {
    Add,
    Toggle,
    Remove,
    Replace,
}

/// Computes the next [`SortingState`] when toggling or explicitly setting a column's sort.
///
/// Returns `None` when `!column.can_sort(options)` or when the resulting state is
/// identical to `sorting`. Handles `add`, `toggle`, `remove`, `replace`, and
/// `options.max_multi_sort_col_count` (retaining the latest `N` columns).
pub fn compute_toggled_sorting<T>(
    column: &ColumnDef<T>,
    sorting: &SortingState,
    desc: Option<bool>,
    multi: bool,
    data: &[T],
    filtered_indices: &[usize],
    options: &TableOptions<T>,
) -> Option<SortingState> {
    if !column.can_sort(options) {
        return None;
    }

    let can_multi = column.can_multi_sort(options);
    let next_order = next_sorting_order(
        column,
        sorting,
        data,
        filtered_indices,
        options,
        multi && can_multi,
    );
    let has_manual_value = desc.is_some();
    let next_desc = desc.unwrap_or(next_order == SortDirection::Desc);

    let existing_index = sorting.iter().position(|s| s.id == column.id);
    let is_multi_mode = !sorting.is_empty() && can_multi && multi;

    let mut action = if is_multi_mode {
        if existing_index.is_some() {
            SortAction::Toggle
        } else {
            SortAction::Add
        }
    } else if existing_index.is_some() {
        SortAction::Toggle
    } else {
        SortAction::Replace
    };

    if action == SortAction::Toggle && !has_manual_value && next_order == SortDirection::None {
        action = SortAction::Remove;
    }

    let mut new_sorting = match action {
        SortAction::Add => {
            let mut next = sorting.clone();
            next.push(ColumnSort::new(column.id.clone(), next_desc));
            if let Some(max_cols) = options.max_multi_sort_col_count
                && next.len() > max_cols
            {
                let drop_count = next.len() - max_cols;
                next.drain(0..drop_count);
            }
            next
        }
        SortAction::Toggle => {
            if is_multi_mode {
                sorting
                    .iter()
                    .map(|s| {
                        if s.id == column.id {
                            ColumnSort::new(s.id.clone(), next_desc)
                        } else {
                            s.clone()
                        }
                    })
                    .collect()
            } else {
                alloc::vec![ColumnSort::new(column.id.clone(), next_desc)]
            }
        }
        SortAction::Remove => {
            if is_multi_mode {
                sorting
                    .iter()
                    .filter(|s| s.id != column.id)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            }
        }
        SortAction::Replace => alloc::vec![ColumnSort::new(column.id.clone(), next_desc)],
    };

    // Guard against no-op transitions.
    if new_sorting == *sorting {
        return None;
    }

    // Ensure Vec capacity isn't wasted unnecessarily if empty.
    if new_sorting.is_empty() {
        new_sorting = Vec::new();
    }

    Some(new_sorting)
}
