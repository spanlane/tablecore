//! Pure pagination calculations matching `@tanstack/table-core` `rowPaginationFeature.utils.ts`.

use alloc::vec::Vec;
use core::ops::Range;

use crate::column::PageCountOption;
use crate::state::PaginationState;

/// Computes the total page count given `page_count_option`, `row_count`, and `page_size`.
///
/// Returns `None` when `page_count_option` is [`PageCountOption::Unknown`].
#[inline]
pub fn resolve_page_count(
    page_count_option: PageCountOption,
    row_count: usize,
    page_size: usize,
) -> Option<usize> {
    match page_count_option {
        PageCountOption::Known(n) => Some(n),
        PageCountOption::Unknown => None,
        PageCountOption::Auto => Some(row_count.div_ceil(page_size.max(1))),
    }
}

/// Computes the UI display page count, clamping `Some(0)` to `Some(1)` while preserving `None`.
#[inline]
pub fn resolve_display_page_count(page_count: Option<usize>) -> Option<usize> {
    page_count.map(|pc| pc.max(1))
}

/// Returns `[0, 1, ..., page_count - 1]` when `page_count` is `Some(n)` with `n > 0`,
/// or an empty `Vec` when unknown or `0`.
pub fn build_page_options(page_count: Option<usize>) -> Vec<usize> {
    match page_count {
        Some(pc) if pc > 0 => (0..pc).collect(),
        _ => Vec::new(),
    }
}

/// Clamps `page_index` to `[0, page_count - 1]` when `page_count` is known,
/// or leaves it unclamped when `page_count` is `None` (`PageCountOption::Unknown`).
#[inline]
pub fn clamp_page_index(page_index: usize, page_count: Option<usize>) -> usize {
    match page_count {
        Some(0) => 0,
        Some(pc) => page_index.min(pc - 1),
        None => page_index,
    }
}

/// Computes the next [`PaginationState`] when changing `page_size`, clamping `page_size >= 1`
/// and recalculating `page_index = (old_size * old_idx) / new_size` to preserve the top row.
#[inline]
pub fn resize_pagination_preserving_top_row(
    current: PaginationState,
    new_page_size: usize,
) -> PaginationState {
    let old_size = current.page_size.max(1);
    let new_size = new_page_size.max(1);
    let top_row = old_size.saturating_mul(current.page_index);
    let new_page_index = top_row / new_size;
    PaginationState::new(new_page_index, new_size)
}

/// Returns `true` if pagination can move backward (`page_index > 0`).
#[inline]
pub const fn can_previous_page(page_index: usize) -> bool {
    page_index > 0
}

/// Returns `true` if pagination can move forward.
///
/// Unknown page count (`None`) returns `true`; empty (`Some(0)`) returns `false`.
#[inline]
pub const fn can_next_page(page_index: usize, page_count: Option<usize>) -> bool {
    match page_count {
        None => true,
        Some(0) => false,
        Some(pc) => page_index < pc - 1,
    }
}

/// Returns `true` if a known, non-empty last page exists after `page_index`.
#[inline]
pub const fn can_last_page(page_index: usize, page_count: Option<usize>) -> bool {
    match page_count {
        Some(pc) if pc > 0 => page_index < pc - 1,
        _ => false,
    }
}

/// Computes the half-open slice range into `sorted_indices` for the active page.
///
/// When `manual_pagination` is `true`, returns `0..sorted_len` without slicing.
#[inline]
pub fn compute_page_range(
    sorted_len: usize,
    pagination: PaginationState,
    manual_pagination: bool,
) -> Range<usize> {
    if manual_pagination {
        return 0..sorted_len;
    }
    let page_size = pagination.page_size.max(1);
    let start = pagination.page_index.saturating_mul(page_size).min(sorted_len);
    let end = start.saturating_add(page_size).min(sorted_len);
    start..end
}
