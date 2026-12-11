use tablecore::{
    CellValue, ColumnDef, FilterValue, PaginationState, TableCore, TableDirtyFlags, TableOptions,
    TableState,
};

struct User {
    id: String,
    role: &'static str,
    locked: bool,
}

fn sample_users() -> Vec<User> {
    vec![
        User {
            id: "u1".into(),
            role: "admin",
            locked: false,
        },
        User {
            id: "u2".into(),
            role: "admin",
            locked: true,
        },
        User {
            id: "u3".into(),
            role: "member",
            locked: false,
        },
        User {
            id: "u4".into(),
            role: "member",
            locked: false,
        },
    ]
}

fn grouped_columns() -> Vec<ColumnDef<User>> {
    vec![
        ColumnDef::accessor_text("id", "ID", |u: &User| u.id.clone()).with_hideable(false),
        ColumnDef::group(
            "meta",
            "Meta",
            vec![
                ColumnDef::accessor("role", "Role", |u: &User| CellValue::Text(u.role.into())),
                ColumnDef::accessor("locked", "Locked", |u: &User| CellValue::Bool(u.locked)),
            ],
        ),
    ]
}

#[test]
fn empty_page_and_non_selectable_page_return_false_for_all_page_rows_selected() {
    let empty = TableCore::new(Vec::<User>::new(), grouped_columns(), TableOptions::default());
    assert!(!empty.is_all_page_rows_selected());
    assert!(!empty.is_some_page_rows_selected());
    assert!(!empty.is_all_rows_selected());

    // All rows non-selectable -> is_all_page_rows_selected must still be false.
    let opts = TableOptions::<User>::default()
        .with_row_id_extractor(|u, _| u.id.clone())
        .with_row_selectable(|_, _| false);
    let table = TableCore::new(sample_users(), grouped_columns(), opts);
    assert!(!table.is_all_page_rows_selected());
    assert!(!table.is_all_rows_selected());
}

#[test]
fn row_selectable_predicate_and_filtered_selected_count() {
    let opts = TableOptions::<User>::default()
        .with_row_id_extractor(|u, _| u.id.clone())
        .with_row_selectable(|u, _| !u.locked);
    let initial = TableState {
        pagination: PaginationState::new(0, 2),
        ..TableState::default()
    };
    let mut table = TableCore::with_initial_state(sample_users(), grouped_columns(), opts, initial);

    assert!(table.can_select_row(0));
    assert!(!table.can_select_row(1));

    // Selecting locked row u2 is a strict no-op.
    assert_eq!(table.set_row_selected("u2", true), TableDirtyFlags::NONE);
    assert!(!table.is_row_selected("u2"));

    // Select all on page 0 (rows u1 [selectable], u2 [locked]) -> selects only u1.
    assert_eq!(
        table.toggle_all_page_rows_selected(None),
        TableDirtyFlags::SELECTION
    );
    assert!(table.is_row_selected("u1"));
    assert!(!table.is_row_selected("u2"));
    assert!(table.is_all_page_rows_selected());
    assert!(table.is_some_page_rows_selected());
    assert!(!table.is_all_rows_selected());

    // Select all filtered rows -> selects u1, u3, u4 (skips locked u2).
    table.toggle_all_rows_selected(Some(true));
    assert_eq!(table.selected_count(), 3);
    assert!(table.is_all_rows_selected());
    assert!(!table.is_row_selected("u2"));

    // Filtering to role == "member" leaves row_selection untouched (3),
    // while filtered_selected_count reflects only matching rows (u3, u4 -> 2).
    table.set_column_filter("role", FilterValue::from("member"));
    assert_eq!(table.selected_count(), 3);
    assert_eq!(table.filtered_selected_count(), 2);
    assert_eq!(table.filtered_selected_row_indices(), vec![2, 3]);
}

#[test]
fn single_select_mode_replaces_previous_selection() {
    let opts = TableOptions::<User>::default()
        .with_row_id_extractor(|u, _| u.id.clone())
        .with_enable_multi_row_selection(false);
    let mut table = TableCore::new(sample_users(), grouped_columns(), opts);

    assert_eq!(table.set_row_selected("u1", true), TableDirtyFlags::SELECTION);
    assert_eq!(table.selected_count(), 1);
    assert!(table.is_row_selected("u1"));

    // Re-selecting same row is a no-op.
    assert_eq!(table.set_row_selected("u1", true), TableDirtyFlags::NONE);

    // Selecting u3 clears u1.
    assert_eq!(table.set_row_selected("u3", true), TableDirtyFlags::SELECTION);
    assert_eq!(table.selected_count(), 1);
    assert!(!table.is_row_selected("u1"));
    assert!(table.is_row_selected("u3"));
}

#[test]
fn visibility_preserves_non_hideable_and_updates_header_groups() {
    let mut table = TableCore::new(sample_users(), grouped_columns(), TableOptions::default());

    assert!(!table.can_hide_column("id"));
    assert!(table.can_hide_column("role"));
    assert!(table.is_all_columns_visible());
    assert_eq!(table.header_groups().len(), 2);
    assert_eq!(table.header_groups()[0].headers[1].col_span, 2);

    // Attempt to hide non-hideable "id" is a no-op.
    assert_eq!(
        table.toggle_column_visibility("id", Some(false)),
        TableDirtyFlags::NONE
    );
    assert!(table.is_column_visible("id"));

    // Hide all columns -> "id" stays visible, "role" and "locked" hide, group "meta" becomes hidden.
    let dirty = table.toggle_all_columns_visible(Some(false));
    assert_eq!(dirty, TableDirtyFlags::VISIBILITY);
    assert!(table.is_column_visible("id"));
    assert!(!table.is_column_visible("role"));
    assert!(!table.is_column_visible("locked"));
    assert!(!table.is_column_visible("meta"));
    assert!(!table.is_all_columns_visible());
    assert!(table.is_some_columns_visible());

    // Header groups collapsed to 1 row with only "id".
    assert_eq!(table.header_groups().len(), 1);
    assert_eq!(table.header_groups()[0].headers.len(), 1);
    assert_eq!(table.header_groups()[0].headers[0].column_id, "id");

    // Toggle group "meta" visible -> both hideable leaves become visible and header groups expand to 2 rows.
    let dirty = table.toggle_column_visibility("meta", Some(true));
    assert_eq!(dirty, TableDirtyFlags::VISIBILITY);
    assert!(table.is_column_visible("meta"));
    assert!(table.is_column_visible("role"));
    assert!(table.is_column_visible("locked"));
    assert_eq!(table.header_groups().len(), 2);
    assert_eq!(table.header_groups()[0].headers[1].col_span, 2);
}
