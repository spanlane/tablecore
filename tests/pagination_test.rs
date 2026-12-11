use tablecore::{
    CellValue, ColumnDef, FilterValue, PageCountOption, PaginationState, TableCore,
    TableDirtyFlags, TableOptions, TableState,
};

struct Row {
    id: usize,
    group: &'static str,
}

fn make_rows(count: usize) -> Vec<Row> {
    (0..count)
        .map(|id| Row {
            id,
            group: if id % 2 == 0 { "even" } else { "odd" },
        })
        .collect()
}

fn make_cols() -> Vec<ColumnDef<Row>> {
    vec![
        ColumnDef::accessor("id", "ID", |r: &Row| CellValue::Int(r.id as i64)),
        ColumnDef::accessor("group", "Group", |r: &Row| CellValue::Text(r.group.into())),
    ]
}

#[test]
fn set_page_size_preserves_top_visible_row_and_clamps_minimum_to_one() {
    let mut table = TableCore::new(make_rows(50), make_cols(), TableOptions::default());
    table.set_page_index(2);
    assert_eq!(table.state().pagination, PaginationState::new(2, 10));
    assert_eq!(table.page_indices()[0], 20);

    // (2, 10) -> size 25 => top_row = 20, 20 / 25 = 0.
    table.set_page_size(25);
    assert_eq!(table.state().pagination, PaginationState::new(0, 25));

    // Reset back to (2, 10) -> size 5 => top_row = 20, 20 / 5 = 4.
    table.set_pagination(PaginationState::new(2, 10));
    table.set_page_size(5);
    assert_eq!(table.state().pagination, PaginationState::new(4, 5));
    assert_eq!(table.page_indices()[0], 20);

    // Size 0 clamps to 1 and preserves top row 20 -> page 20.
    table.set_page_size(0);
    assert_eq!(table.state().pagination, PaginationState::new(20, 1));
    assert_eq!(table.page_indices(), &[20]);
}

#[test]
fn manual_unknown_page_count_semantics() {
    let options = TableOptions::<Row>::default()
        .with_manual_pagination(true)
        .with_unknown_page_count();
    let mut table = TableCore::new(make_rows(10), make_cols(), options);

    assert_eq!(table.options().page_count, PageCountOption::Unknown);
    assert_eq!(table.page_count(), None);
    assert_eq!(table.display_page_count(), None);
    assert!(table.page_options().is_empty());
    assert!(!table.can_previous_page());
    assert!(table.can_next_page());
    assert!(!table.can_last_page());

    // last_page() is a no-op when page count is unknown.
    let dirty = table.last_page();
    assert_eq!(dirty, TableDirtyFlags::NONE);
    assert_eq!(table.state().pagination.page_index, 0);

    // set_page_index is unclamped when unknown.
    let dirty = table.set_page_index(999);
    assert_eq!(dirty, TableDirtyFlags::PAGINATION);
    assert_eq!(table.state().pagination.page_index, 999);
    assert!(table.can_previous_page());
    assert!(table.can_next_page());
    assert!(!table.can_last_page());

    // Manual pagination short-circuits slicing -> all 10 rows remain in page_indices().
    assert_eq!(table.page_indices().len(), 10);
}

#[test]
fn known_page_count_and_empty_dataset_display_page_count() {
    let options = TableOptions::<Row>::default()
        .with_manual_pagination(true)
        .with_page_count(4);
    let mut table = TableCore::new(make_rows(10), make_cols(), options);

    assert_eq!(table.page_count(), Some(4));
    assert_eq!(table.display_page_count(), Some(4));
    assert_eq!(table.page_options(), vec![0, 1, 2, 3]);
    assert!(table.can_last_page());

    table.set_page_index(99);
    assert_eq!(table.state().pagination.page_index, 3);
    assert!(!table.can_next_page());
    assert!(!table.can_last_page());

    table.first_page();
    assert_eq!(table.state().pagination.page_index, 0);
    table.last_page();
    assert_eq!(table.state().pagination.page_index, 3);

    // Empty auto-paginated dataset: page_count = Some(0), display_page_count = Some(1).
    let empty = TableCore::new(Vec::<Row>::new(), make_cols(), TableOptions::default());
    assert_eq!(empty.page_count(), Some(0));
    assert_eq!(empty.display_page_count(), Some(1));
    assert!(empty.page_options().is_empty());
    assert!(!empty.can_previous_page());
    assert!(!empty.can_next_page());
    assert!(!empty.can_last_page());
}

#[test]
fn auto_reset_page_index_is_strict_noop_on_page_zero() {
    let mut table = TableCore::new(make_rows(30), make_cols(), TableOptions::default());
    assert_eq!(table.state().pagination.page_index, 0);

    // Filter change on page 0 must emit FILTERING only, ZERO PAGINATION dirty flag.
    let dirty = table.set_column_filter("group", FilterValue::from("even"));
    assert_eq!(dirty, TableDirtyFlags::FILTERING);
    assert!(!dirty.contains(TableDirtyFlags::PAGINATION));

    // Sort change on page 0 must emit SORTING only, ZERO PAGINATION dirty flag.
    let dirty = table.toggle_sort("id", Some(true), false);
    assert_eq!(dirty, TableDirtyFlags::SORTING);
    assert!(!dirty.contains(TableDirtyFlags::PAGINATION));

    // Move to page 1, then change filter -> resets to page 0 AND emits PAGINATION.
    table.next_page();
    assert_eq!(table.state().pagination.page_index, 1);
    let dirty = table.clear_column_filter("group");
    assert_eq!(dirty, TableDirtyFlags::FILTERING | TableDirtyFlags::PAGINATION);
    assert_eq!(table.state().pagination.page_index, 0);

    // Move to page 2, then replace data -> resets to page 0 AND emits DATA | PAGINATION.
    table.set_page_index(2);
    let dirty = table.set_data(make_rows(25));
    assert_eq!(dirty, TableDirtyFlags::DATA | TableDirtyFlags::PAGINATION);
    assert_eq!(table.state().pagination.page_index, 0);
}

#[test]
fn reset_pagination_helpers_honor_initial_vs_default_state() {
    let initial = TableState {
        pagination: PaginationState::new(1, 5),
        ..TableState::default()
    };
    let mut table = TableCore::with_initial_state(
        make_rows(30),
        make_cols(),
        TableOptions::default(),
        initial,
    );

    table.set_pagination(PaginationState::new(2, 15));
    table.reset_page_index(false);
    assert_eq!(table.state().pagination, PaginationState::new(1, 15));

    table.reset_page_size(false);
    // From (1, 15) -> size 5 => top_row 15 / 5 = 3.
    assert_eq!(table.state().pagination, PaginationState::new(3, 5));

    table.reset_pagination(false);
    assert_eq!(table.state().pagination, PaginationState::new(1, 5));

    table.reset_pagination(true);
    assert_eq!(table.state().pagination, PaginationState::default());
}
