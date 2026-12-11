use tablecore::{
    CellValue, ColumnAlign, ColumnDef, ColumnVisibilityState, SortFirstDir, TableOptions,
    build_header_groups,
};

struct Row {
    id: String,
    first: String,
    last: String,
    age: i64,
    visits: i64,
}

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn column_def_and_table_options_are_send_and_sync() {
    assert_send_sync::<ColumnDef<Row>>();
    assert_send_sync::<TableOptions<Row>>();
}

#[test]
fn column_capability_resolution_precedence() {
    let mut options = TableOptions::<Row>::default();
    let acc_col = ColumnDef::accessor("age", "Age", |r: &Row| CellValue::Int(r.age));
    let disp_col = ColumnDef::<Row>::display("actions", "Actions");
    let no_sort_col = ColumnDef::accessor("id", "ID", |r: &Row| CellValue::Text(r.id.clone()))
        .with_sortable(false)
        .with_hideable(false);
    let grp_col = ColumnDef::group("info", "Info", vec![acc_col.clone()]);

    assert!(acc_col.can_sort(&options));
    assert!(acc_col.can_multi_sort(&options));
    assert!(acc_col.can_column_filter(&options));
    assert!(acc_col.can_global_filter(&options));
    assert!(acc_col.can_hide(&options));

    assert!(!disp_col.can_sort(&options));
    assert!(!disp_col.can_column_filter(&options));
    assert!(disp_col.can_hide(&options));

    assert!(!no_sort_col.can_sort(&options));
    assert!(!no_sort_col.can_hide(&options));
    assert!(!grp_col.can_sort(&options));

    options.enable_sorting = false;
    assert!(!acc_col.can_sort(&options));
    assert_eq!(options.sort_first_dir, SortFirstDir::Asc);
}

fn sample_three_level_columns() -> Vec<ColumnDef<Row>> {
    // Tree:
    // - id (depth 0 leaf)
    // - person (depth 0 group)
    //   - name (depth 1 group)
    //     - first (depth 2 leaf)
    //     - last  (depth 2 leaf)
    //   - age (depth 1 leaf)
    // - visits (depth 0 leaf)
    vec![
        ColumnDef::accessor_text("id", "ID", |r: &Row| r.id.clone()),
        ColumnDef::group(
            "person",
            "Person",
            vec![
                ColumnDef::group(
                    "name",
                    "Name",
                    vec![
                        ColumnDef::accessor_text("first", "First", |r: &Row| r.first.clone()),
                        ColumnDef::accessor_text("last", "Last", |r: &Row| r.last.clone()),
                    ],
                ),
                ColumnDef::accessor("age", "Age", |r: &Row| CellValue::Int(r.age))
                    .with_align(ColumnAlign::End),
            ],
        ),
        ColumnDef::accessor("visits", "Visits", |r: &Row| CellValue::Int(r.visits)),
    ]
}

#[test]
fn header_groups_three_level_mixed_depth_spans() {
    let cols = sample_three_level_columns();
    let vis = ColumnVisibilityState::new();
    let groups = build_header_groups(&cols, &vis);

    assert_eq!(groups.len(), 3);

    // Row 0 (top): [id (placeholder, colSpan=1, rowSpan=3), person (colSpan=3, rowSpan=1), visits (placeholder, colSpan=1, rowSpan=3)]
    assert_eq!(groups[0].depth, 0);
    assert_eq!(groups[0].headers.len(), 3);
    assert_eq!(groups[0].headers[0].column_id, "id");
    assert!(groups[0].headers[0].is_placeholder);
    assert_eq!(groups[0].headers[0].col_span, 1);
    assert_eq!(groups[0].headers[0].row_span, 3);

    assert_eq!(groups[0].headers[1].column_id, "person");
    assert!(!groups[0].headers[1].is_placeholder);
    assert_eq!(groups[0].headers[1].col_span, 3);
    assert_eq!(groups[0].headers[1].row_span, 1);

    assert_eq!(groups[0].headers[2].column_id, "visits");
    assert!(groups[0].headers[2].is_placeholder);
    assert_eq!(groups[0].headers[2].col_span, 1);
    assert_eq!(groups[0].headers[2].row_span, 3);

    // Row 1 (mid): [id (covered, rowSpan=0), name (colSpan=2, rowSpan=1), age (placeholder, colSpan=1, rowSpan=2), visits (covered, rowSpan=0)]
    assert_eq!(groups[1].depth, 1);
    assert_eq!(groups[1].headers.len(), 4);
    assert_eq!(groups[1].headers[0].column_id, "id");
    assert!(groups[1].headers[0].is_placeholder);
    assert_eq!(groups[1].headers[0].row_span, 0);

    assert_eq!(groups[1].headers[1].column_id, "name");
    assert!(!groups[1].headers[1].is_placeholder);
    assert_eq!(groups[1].headers[1].col_span, 2);
    assert_eq!(groups[1].headers[1].row_span, 1);

    assert_eq!(groups[1].headers[2].column_id, "age");
    assert!(groups[1].headers[2].is_placeholder);
    assert_eq!(groups[1].headers[2].col_span, 1);
    assert_eq!(groups[1].headers[2].row_span, 2);
    assert_eq!(groups[1].headers[2].align, ColumnAlign::End);

    assert_eq!(groups[1].headers[3].column_id, "visits");
    assert!(groups[1].headers[3].is_placeholder);
    assert_eq!(groups[1].headers[3].row_span, 0);

    // Row 2 (bottom leaves): [id (rowSpan=0), first (rowSpan=1), last (rowSpan=1), age (rowSpan=0), visits (rowSpan=0)]
    assert_eq!(groups[2].depth, 2);
    assert_eq!(groups[2].headers.len(), 5);
    assert_eq!(groups[2].headers[0].column_id, "id");
    assert!(!groups[2].headers[0].is_placeholder);
    assert_eq!(groups[2].headers[0].row_span, 0);

    assert_eq!(groups[2].headers[1].column_id, "first");
    assert!(!groups[2].headers[1].is_placeholder);
    assert_eq!(groups[2].headers[1].row_span, 1);

    assert_eq!(groups[2].headers[2].column_id, "last");
    assert!(!groups[2].headers[2].is_placeholder);
    assert_eq!(groups[2].headers[2].row_span, 1);

    assert_eq!(groups[2].headers[3].column_id, "age");
    assert!(!groups[2].headers[3].is_placeholder);
    assert_eq!(groups[2].headers[3].row_span, 0);

    assert_eq!(groups[2].headers[4].column_id, "visits");
    assert!(!groups[2].headers[4].is_placeholder);
    assert_eq!(groups[2].headers[4].row_span, 0);
}

#[test]
fn header_groups_visibility_hides_leaves_shrinks_spans_and_removes_empty_groups() {
    let cols = sample_three_level_columns();

    // 1. Hide one leaf ("first") -> "name" col_span shrinks 2 -> 1, "person" shrinks 3 -> 2
    let mut vis = ColumnVisibilityState::new();
    vis.insert(String::from("first"), false);
    let groups = build_header_groups(&cols, &vis);
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].headers[1].column_id, "person");
    assert_eq!(groups[0].headers[1].col_span, 2);
    assert_eq!(groups[1].headers[1].column_id, "name");
    assert_eq!(groups[1].headers[1].col_span, 1);

    // 2. Hide all leaves under "name" ("first" and "last") -> "name" group removed, max depth shrinks 3 -> 2
    vis.insert(String::from("last"), false);
    let groups = build_header_groups(&cols, &vis);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].headers[1].column_id, "person");
    assert_eq!(groups[0].headers[1].col_span, 1);
    assert_eq!(groups[1].headers[1].column_id, "age");
    assert_eq!(groups[1].headers[1].row_span, 1);

    // 3. Hide all leaves -> empty Vec
    vis.insert(String::from("id"), false);
    vis.insert(String::from("age"), false);
    vis.insert(String::from("visits"), false);
    let groups = build_header_groups(&cols, &vis);
    assert!(groups.is_empty());
}
