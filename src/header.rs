//! Multi-level static header group builder matching `@tanstack/table-core` `buildHeaderGroups.ts`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::column::{ColumnAlign, ColumnDef};
use crate::state::ColumnVisibilityState;

/// A single header cell within a [`HeaderGroup`] row.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HeaderCell {
    /// Deterministic unique header cell identifier.
    pub id: String,
    /// Associated column ID.
    pub column_id: String,
    /// Display header label.
    pub header: String,
    /// Zero-based header row depth (`0` is the top-most row).
    pub depth: usize,
    /// Zero-based horizontal position within its [`HeaderGroup`].
    pub index: usize,
    /// Horizontal column span (`>= 1`).
    pub col_span: usize,
    /// Vertical row span (`0` when covered by an ancestor placeholder chain top).
    pub row_span: usize,
    /// `true` when this cell is a vertical placeholder above a shallow leaf column.
    pub is_placeholder: bool,
    /// Disambiguating placeholder index when `is_placeholder` is `true`.
    pub placeholder_id: Option<usize>,
    /// Horizontal alignment inherited from the column.
    pub align: ColumnAlign,
}

/// A single row of header cells at a given `depth`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HeaderGroup {
    /// Deterministic header group identifier (`"{depth}"`).
    pub id: String,
    /// Zero-based row depth (`0` is the top-most row).
    pub depth: usize,
    /// Ordered header cells in this row.
    pub headers: Vec<HeaderCell>,
}

/// Internal flattened column metadata used during header group construction.
struct ColNode<'a, T> {
    col: &'a ColumnDef<T>,
    depth: usize,
    parent: Option<usize>,
    visible: bool,
}

/// Internal arena node for bottom-up header construction and top-down span calculation.
struct HeaderNode {
    id: String,
    col_node_idx: usize,
    col_span: usize,
    row_span: usize,
    is_placeholder: bool,
    placeholder_id: Option<usize>,
    sub_headers: Vec<usize>,
}

fn flatten_columns<'a, T>(
    columns: &'a [ColumnDef<T>],
    depth: usize,
    parent: Option<usize>,
    visibility: &ColumnVisibilityState,
    nodes: &mut Vec<ColNode<'a, T>>,
    visible_leaves: &mut Vec<usize>,
) -> bool {
    let mut any_visible = false;
    for col in columns {
        let idx = nodes.len();
        nodes.push(ColNode {
            col,
            depth,
            parent,
            visible: false,
        });

        let is_visible = if col.sub_columns.is_empty() {
            let v = visibility.get(&col.id).copied().unwrap_or(true);
            if v {
                visible_leaves.push(idx);
            }
            v
        } else {
            flatten_columns(
                &col.sub_columns,
                depth + 1,
                Some(idx),
                visibility,
                nodes,
                visible_leaves,
            )
        };

        nodes[idx].visible = is_visible;
        if is_visible {
            any_visible = true;
        }
    }
    any_visible
}

fn format_header_id(depth: usize, column_id: &str, child_header_id: &str) -> String {
    let mut id = String::new();
    if depth > 0 {
        id.push_str(&depth.to_string());
    }
    if !column_id.is_empty() {
        if !id.is_empty() {
            id.push('_');
        }
        id.push_str(column_id);
    }
    if !child_header_id.is_empty() {
        if !id.is_empty() {
            id.push('_');
        }
        id.push_str(child_header_id);
    }
    id
}

fn construct_header_group<T>(
    headers_to_group: &[usize],
    depth: usize,
    col_nodes: &[ColNode<'_, T>],
    arena: &mut Vec<HeaderNode>,
    group_rows: &mut Vec<(usize, Vec<usize>)>,
) {
    let mut pending_parent_headers: Vec<usize> = Vec::new();
    let mut row_headers: Vec<usize> = Vec::with_capacity(headers_to_group.len());

    for &header_idx in headers_to_group {
        let col_idx = arena[header_idx].col_node_idx;
        let col_node = &col_nodes[col_idx];
        let is_leaf_header = col_node.depth == depth;

        let (target_col_idx, is_placeholder) = if is_leaf_header {
            if let Some(parent_idx) = col_node.parent {
                (parent_idx, false)
            } else {
                (col_idx, true)
            }
        } else {
            (col_idx, true)
        };

        let merge_with_latest = pending_parent_headers
            .last()
            .is_some_and(|&last_idx| arena[last_idx].col_node_idx == target_col_idx);

        if merge_with_latest {
            let last_idx = *pending_parent_headers.last().unwrap();
            arena[last_idx].sub_headers.push(header_idx);
        } else {
            let placeholder_id = if is_placeholder {
                let count = pending_parent_headers
                    .iter()
                    .filter(|&&idx| arena[idx].col_node_idx == target_col_idx)
                    .count();
                Some(count)
            } else {
                None
            };

            let child_id = arena[header_idx].id.clone();
            let target_col_id = col_nodes[target_col_idx].col.id.as_str();
            let new_id = format_header_id(depth, target_col_id, &child_id);
            let new_idx = arena.len();
            let sub_headers = alloc::vec![header_idx];

            arena.push(HeaderNode {
                id: new_id,
                col_node_idx: target_col_idx,
                col_span: 0,
                row_span: 1,
                is_placeholder,
                placeholder_id,
                sub_headers,
            });
            pending_parent_headers.push(new_idx);
        }

        row_headers.push(header_idx);
    }

    group_rows.push((depth, row_headers));

    if depth > 0 {
        construct_header_group(
            &pending_parent_headers,
            depth - 1,
            col_nodes,
            arena,
            group_rows,
        );
    }
}

fn update_header_spans(headers: &[usize], arena: &mut [HeaderNode]) {
    for &header_idx in headers {
        let sub_headers = arena[header_idx].sub_headers.clone();
        let col_span = if sub_headers.is_empty() {
            1
        } else {
            update_header_spans(&sub_headers, arena);
            sub_headers.iter().map(|&child| arena[child].col_span).sum()
        };

        arena[header_idx].col_span = col_span;

        let is_chain_top = arena[header_idx].is_placeholder
            && sub_headers.len() == 1
            && arena[sub_headers[0]].col_node_idx == arena[header_idx].col_node_idx;

        if is_chain_top {
            let target_col = arena[header_idx].col_node_idx;
            let mut row_span = 1usize;
            let mut chain_child = Some(sub_headers[0]);
            while let Some(child_idx) = chain_child {
                arena[child_idx].row_span = 0;
                row_span += 1;
                let next = &arena[child_idx].sub_headers;
                chain_child = if next.len() == 1 && arena[next[0]].col_node_idx == target_col {
                    Some(next[0])
                } else {
                    None
                };
            }
            arena[header_idx].row_span = row_span;
        } else {
            arena[header_idx].row_span = 1;
        }
    }
}

/// Builds multi-level [`HeaderGroup`] rows for visible columns.
///
/// Faithfully matches `@tanstack/table-core`'s `buildHeaderGroups.ts`:
/// - Excludes hidden leaf columns and parent groups with 0 visible leaves.
/// - Returns an empty `Vec` if no leaf columns are visible.
/// - Computes exact horizontal `col_span` and vertical `row_span` (`0` for covered
///   cells below a shallow leaf's placeholder chain top).
pub fn build_header_groups<T>(
    columns: &[ColumnDef<T>],
    visibility: &ColumnVisibilityState,
) -> Vec<HeaderGroup> {
    let mut col_nodes: Vec<ColNode<'_, T>> = Vec::new();
    let mut visible_leaves: Vec<usize> = Vec::new();
    flatten_columns(columns, 0, None, visibility, &mut col_nodes, &mut visible_leaves);

    if visible_leaves.is_empty() {
        return Vec::new();
    }

    let max_depth = col_nodes
        .iter()
        .filter(|n| n.visible)
        .map(|n| n.depth + 1)
        .max()
        .unwrap_or(1);

    let mut arena: Vec<HeaderNode> = Vec::new();
    let mut bottom_headers: Vec<usize> = Vec::with_capacity(visible_leaves.len());

    for &leaf_col_idx in &visible_leaves {
        let leaf_col = col_nodes[leaf_col_idx].col;
        let node_idx = arena.len();
        arena.push(HeaderNode {
            id: leaf_col.id.clone(),
            col_node_idx: leaf_col_idx,
            col_span: 0,
            row_span: 1,
            is_placeholder: false,
            placeholder_id: None,
            sub_headers: Vec::new(),
        });
        bottom_headers.push(node_idx);
    }

    let mut group_rows: Vec<(usize, Vec<usize>)> = Vec::with_capacity(max_depth);
    construct_header_group(
        &bottom_headers,
        max_depth - 1,
        &col_nodes,
        &mut arena,
        &mut group_rows,
    );

    group_rows.reverse();

    if let Some((_, top_headers)) = group_rows.first() {
        let top_copy = top_headers.clone();
        update_header_spans(&top_copy, &mut arena);
    }

    group_rows
        .into_iter()
        .map(|(group_depth, header_indices)| {
            let headers = header_indices
                .into_iter()
                .enumerate()
                .map(|(index, idx)| {
                    let node = &arena[idx];
                    let col = col_nodes[node.col_node_idx].col;
                    HeaderCell {
                        id: node.id.clone(),
                        column_id: col.id.clone(),
                        header: col.header.clone(),
                        depth: group_depth,
                        index,
                        col_span: node.col_span,
                        row_span: node.row_span,
                        is_placeholder: node.is_placeholder,
                        placeholder_id: node.placeholder_id,
                        align: col.align,
                    }
                })
                .collect();

            HeaderGroup {
                id: format!("{group_depth}"),
                depth: group_depth,
                headers,
            }
        })
        .collect()
}
