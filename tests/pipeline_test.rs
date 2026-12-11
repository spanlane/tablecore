use tablecore::{
    CellValue, ColumnDef, ColumnSort, DuplicateRowId, FilterValue, PaginationState,
    PipelineGenerations, TableCore, TableDirtyFlags, TableOptions, TableState,
};

struct Row {
    raw_id: String,
    name: String,
    score: i64,
}

fn assert_send_sync<T: Send + Sync>() {}

fn make_columns() -> Vec<ColumnDef<Row>> {
    vec![
        ColumnDef::accessor_text("name", "Name", |r: &Row| r.name.clone()),
        ColumnDef::accessor("score", "Score", |r: &Row| CellValue::Int(r.score)),
    ]
}

fn make_rows(n: usize) -> Vec<Row> {
    (0..n)
        .map(|i| Row {
            raw_id: format!("row-{i}"),
            name: format!("User {i}"),
            score: (n - i) as i64,
        })
        .collect()
}

#[test]
fn table_core_is_send_and_sync() {
    assert_send_sync::<TableCore<Row>>();
}

#[test]
fn single_pass_generation_counts_and_batch_coalescing_defect_d1() {
    let mut table = TableCore::new(make_rows(30), make_columns(), TableOptions::default());

    assert_eq!(
        table.generations(),
        PipelineGenerations {
            data: 1,
            filtered: 1,
            sorted: 1,
            paginated: 1,
        }
    );

    // Zero-copy reads never recompute stages.
    let _ = table.sorted_indices();
    let _ = table.page_indices();
    let _ = table.filtered_selected_count();
    assert_eq!(table.generations().filtered, 1);
    assert_eq!(table.generations().sorted, 1);
    assert_eq!(table.generations().paginated, 1);

    // Selection toggle increments ZERO pipeline generations.
    let dirty = table.toggle_row_selected("0");
    assert_eq!(dirty, TableDirtyFlags::SELECTION);
    assert_eq!(
        table.generations(),
        PipelineGenerations {
            data: 1,
            filtered: 1,
            sorted: 1,
            paginated: 1,
        }
    );

    // Page index change increments ONLY paginated generation.
    let dirty = table.set_page_index(1);
    assert_eq!(dirty, TableDirtyFlags::PAGINATION);
    assert_eq!(
        table.generations(),
        PipelineGenerations {
            data: 1,
            filtered: 1,
            sorted: 1,
            paginated: 2,
        }
    );

    // Visibility toggle increments ZERO row-pipeline generations.
    let dirty = table.toggle_column_visibility("score", Some(false));
    assert_eq!(dirty, TableDirtyFlags::VISIBILITY);
    assert_eq!(
        table.generations(),
        PipelineGenerations {
            data: 1,
            filtered: 1,
            sorted: 1,
            paginated: 2,
        }
    );

    // Batch coalescing 3 mutations (column filter + global filter + toggle sort)
    // increments filtered/sorted/paginated strictly ONCE (+1 each).
    let before = table.generations();
    let dirty = table.batch(|core| {
        core.set_column_filter("name", FilterValue::from("User 1"));
        core.set_global_filter(Some("1".into()));
        core.toggle_sort("score", Some(false), false);
    });
    assert!(dirty.contains(TableDirtyFlags::FILTERING));
    assert!(dirty.contains(TableDirtyFlags::SORTING));
    assert!(dirty.contains(TableDirtyFlags::PAGINATION)); // auto-reset from page 1 -> 0
    assert_eq!(
        table.generations(),
        PipelineGenerations {
            data: before.data,
            filtered: before.filtered + 1,
            sorted: before.sorted + 1,
            paginated: before.paginated + 1,
        }
    );
}

#[test]
fn duplicate_row_id_deterministic_disambiguation_and_isolated_selection_defect_d3() {
    let rows = vec![
        Row {
            raw_id: "a".into(),
            name: "First A".into(),
            score: 10,
        },
        Row {
            raw_id: "a".into(),
            name: "Second A".into(),
            score: 20,
        },
        Row {
            raw_id: "a#2".into(),
            name: "Literal A#2".into(),
            score: 30,
        },
    ];
    let opts = TableOptions::<Row>::default().with_row_id_extractor(|r, _| r.raw_id.clone());
    let mut table = TableCore::new(rows, make_columns(), opts);

    // ["a", "a", "a#2"] -> ["a", "a#3", "a#2"] with zero collisions.
    assert_eq!(table.row_ids(), &["a", "a#3", "a#2"]);
    assert_eq!(table.row_id(0), Some("a"));
    assert_eq!(table.row_id(1), Some("a#3"));
    assert_eq!(table.row_id(2), Some("a#2"));
    assert_eq!(table.row_index_by_id("a"), Some(0));
    assert_eq!(table.row_index_by_id("a#3"), Some(1));
    assert_eq!(table.row_index_by_id("a#2"), Some(2));

    assert_eq!(
        table.duplicate_row_ids(),
        &[DuplicateRowId {
            row_index: 1,
            raw_id: "a".into(),
            resolved_id: "a#3".into(),
        }]
    );

    // Selecting row 0 ("a") does NOT select row 1 ("a#3").
    table.toggle_row_selected("a");
    assert!(table.is_row_selected("a"));
    assert!(!table.is_row_selected("a#3"));
    assert_eq!(table.selected_row_indices(), vec![0]);
}

#[test]
fn manual_mode_short_circuits_filter_sort_and_pagination() {
    let opts = TableOptions::<Row>::default()
        .with_manual_filtering(true)
        .with_manual_sorting(true)
        .with_manual_pagination(true)
        .with_page_count(10);

    let initial = TableState {
        column_filters: vec![tablecore::ColumnFilter::text("name", "NO_MATCH")],
        sorting: vec![ColumnSort::asc("score")],
        pagination: PaginationState::new(3, 5),
        ..TableState::default()
    };

    let table = TableCore::with_initial_state(make_rows(12), make_columns(), opts, initial);

    // Manual filtering bypassed -> all 12 rows kept.
    assert_eq!(table.filtered_indices().len(), 12);
    // Manual sorting bypassed -> original order 0..12 kept despite score descending in data.
    assert_eq!(table.sorted_indices(), &(0..12).collect::<Vec<_>>());
    // Manual pagination bypassed -> full slice 0..12 returned.
    assert_eq!(table.page_indices(), &(0..12).collect::<Vec<_>>());
}

#[test]
fn set_state_emits_exact_dirty_flags_and_auto_reset_sorting_defaults_false() {
    let mut table = TableCore::new(make_rows(5), make_columns(), TableOptions::default());
    table.toggle_sort("score", Some(false), false);

    // Default auto_reset_sorting is false -> set_data keeps sorting.
    let dirty = table.set_data(make_rows(6));
    assert_eq!(dirty, TableDirtyFlags::DATA);
    assert_eq!(table.state().sorting.len(), 1);

    // set_state with identical state is a strict no-op.
    let current = table.state().clone();
    assert_eq!(table.set_state(current.clone()), TableDirtyFlags::NONE);

    // set_state changing only pagination emits PAGINATION and only bumps paginated gen.
    let mut next = current;
    next.pagination = PaginationState::new(0, 2);
    let before = table.generations();
    let dirty = table.set_state(next);
    assert_eq!(dirty, TableDirtyFlags::PAGINATION);
    assert_eq!(table.generations().filtered, before.filtered);
    assert_eq!(table.generations().sorted, before.sorted);
    assert_eq!(table.generations().paginated, before.paginated + 1);
}
