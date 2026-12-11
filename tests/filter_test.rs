use tablecore::{
    CellValue, ColumnDef, ColumnFilter, FilterStrategy, FilterValue, ResolvedFilterValue,
    TableOptions, auto_remove_filter_value, evaluate_filters, resolve_filter_value,
};

#[derive(Clone)]
struct Record {
    name: &'static str,
    status: &'static str,
    amount: CellValue,
    created_at: CellValue,
    notes: CellValue,
    tags: CellValue,
    active: bool,
}

fn sample_records() -> Vec<Record> {
    vec![
        Record {
            name: "Alice Smith",
            status: "active",
            amount: CellValue::Float(25.0),
            created_at: CellValue::TimestampMs(1_000),
            notes: CellValue::Text(String::from("VIP")),
            tags: CellValue::List(vec![CellValue::from("rust"), CellValue::from("ui")]),
            active: true,
        },
        Record {
            name: "Bob Jones",
            status: "pending",
            amount: CellValue::Int(50),
            created_at: CellValue::TimestampMs(2_000),
            notes: CellValue::Text(String::from("   \t\n")),
            tags: CellValue::List(vec![CellValue::from("rust")]),
            active: false,
        },
        Record {
            name: "charlie brown",
            status: "active",
            amount: CellValue::Null,
            created_at: CellValue::Null,
            notes: CellValue::Null,
            tags: CellValue::List(vec![]),
            active: true,
        },
        Record {
            name: "Dana White",
            status: "failed",
            amount: CellValue::Float(f64::NAN),
            created_at: CellValue::Text(String::from("not-a-date")),
            notes: CellValue::Text(String::new()),
            tags: CellValue::List(vec![CellValue::from("wasm"), CellValue::from("ui")]),
            active: false,
        },
        Record {
            name: "Eve Adams",
            status: "active",
            amount: CellValue::Text(String::from("30")),
            created_at: CellValue::Int(1_500),
            notes: CellValue::Text(String::from("ok")),
            tags: CellValue::Text(String::from("rust-table")),
            active: true,
        },
    ]
}

fn base_columns() -> Vec<ColumnDef<Record>> {
    vec![
        ColumnDef::accessor("name", "Name", |r: &Record| CellValue::from(r.name)),
        ColumnDef::accessor("status", "Status", |r: &Record| CellValue::from(r.status)),
        ColumnDef::accessor("amount", "Amount", |r: &Record| r.amount.clone()),
        ColumnDef::accessor("created_at", "Created", |r: &Record| r.created_at.clone()),
        ColumnDef::accessor("notes", "Notes", |r: &Record| r.notes.clone()),
        ColumnDef::accessor("tags", "Tags", |r: &Record| r.tags.clone()),
        ColumnDef::accessor("active", "Active", |r: &Record| CellValue::Bool(r.active)),
    ]
}

#[test]
fn auto_remove_and_resolve_filter_value() {
    let inc: FilterStrategy<Record> = FilterStrategy::IncludesString;
    assert!(auto_remove_filter_value(&inc, &FilterValue::Text(String::new())));
    assert!(!auto_remove_filter_value(&inc, &FilterValue::from("a")));
    assert!(auto_remove_filter_value(&inc, &FilterValue::List(vec![])));
    assert!(auto_remove_filter_value(
        &inc,
        &FilterValue::NumberRange(None, None)
    ));
    assert!(auto_remove_filter_value(
        &inc,
        &FilterValue::DateRange(None, None)
    ));
    assert!(auto_remove_filter_value(&inc, &FilterValue::Number(f64::NAN)));
    assert!(!auto_remove_filter_value(&inc, &FilterValue::Number(0.0)));

    let empty_strat: FilterStrategy<Record> = FilterStrategy::Empty;
    let not_empty_strat: FilterStrategy<Record> = FilterStrategy::NotEmpty;
    let eq_strat: FilterStrategy<Record> = FilterStrategy::Equals;
    assert!(auto_remove_filter_value(&empty_strat, &FilterValue::Bool(false)));
    assert!(auto_remove_filter_value(
        &not_empty_strat,
        &FilterValue::Bool(false)
    ));
    assert!(!auto_remove_filter_value(&empty_strat, &FilterValue::Bool(true)));
    assert!(!auto_remove_filter_value(&eq_strat, &FilterValue::Bool(false)));

    // Pre-normalization: lowercase once, swap reversed ranges once.
    assert_eq!(
        resolve_filter_value(&inc, &FilterValue::from("HeLLo")),
        ResolvedFilterValue::TextLower(String::from("hello"))
    );
    let num_range: FilterStrategy<Record> = FilterStrategy::InNumberRange;
    assert_eq!(
        resolve_filter_value(&num_range, &FilterValue::NumberRange(Some(50.0), Some(10.0))),
        ResolvedFilterValue::NumberRange(10.0, 50.0)
    );
    let date_range: FilterStrategy<Record> = FilterStrategy::InDateRange;
    assert_eq!(
        resolve_filter_value(&date_range, &FilterValue::DateRange(Some(2000), Some(1000))),
        ResolvedFilterValue::DateRange(1000, 2000)
    );
}

#[test]
fn in_number_range_rejects_null_text_nan_and_swaps_reversed_bounds() {
    let data = sample_records();
    let mut cols = base_columns();
    cols[2] = cols[2].clone().with_filter_strategy(FilterStrategy::InNumberRange);
    let opts = TableOptions::default();

    // Reversed [50, 10] swaps to [10, 50]; matches row 0 (25.0) and row 1 (50);
    // strictly rejects row 2 (Null), row 3 (NaN), and row 4 (Text("30")).
    let filters = vec![ColumnFilter::new(
        "amount",
        FilterValue::NumberRange(Some(50.0), Some(10.0)),
    )];
    let res = evaluate_filters(&data, &cols, &filters, None, &opts);
    assert_eq!(res.indices, vec![0, 1]);

    // Open upper bound [30, None) -> only row 1 (50).
    let open_upper = vec![ColumnFilter::new(
        "amount",
        FilterValue::NumberRange(Some(30.0), None),
    )];
    let res_upper = evaluate_filters(&data, &cols, &open_upper, None, &opts);
    assert_eq!(res_upper.indices, vec![1]);

    // Open lower bound (None, 30] -> only row 0 (25.0).
    let open_lower = vec![ColumnFilter::new(
        "amount",
        FilterValue::NumberRange(None, Some(30.0)),
    )];
    let res_lower = evaluate_filters(&data, &cols, &open_lower, None, &opts);
    assert_eq!(res_lower.indices, vec![0]);
}

#[test]
fn in_date_range_matches_timestamp_and_int_and_swaps_bounds() {
    let data = sample_records();
    let mut cols = base_columns();
    cols[3] = cols[3].clone().with_filter_strategy(FilterStrategy::InDateRange);
    let opts = TableOptions::default();

    // Reversed [1800, 1000] swaps to [1000, 1800] -> matches row 0 (TimestampMs(1000)) & row 4 (Int(1500)).
    // Rejects row 1 (2000), row 2 (Null), row 3 (Text).
    let filters = vec![ColumnFilter::new(
        "created_at",
        FilterValue::DateRange(Some(1_800), Some(1_000)),
    )];
    let res = evaluate_filters(&data, &cols, &filters, None, &opts);
    assert_eq!(res.indices, vec![0, 4]);
}

#[test]
fn empty_and_not_empty_handle_whitespace_and_null() {
    let data = sample_records();
    let opts = TableOptions::default();

    let mut cols_empty = base_columns();
    cols_empty[4] = cols_empty[4].clone().with_filter_strategy(FilterStrategy::Empty);
    let res_empty = evaluate_filters(
        &data,
        &cols_empty,
        &vec![ColumnFilter::new("notes", FilterValue::Bool(true))],
        None,
        &opts,
    );
    // Row 1 ("   \t\n"), Row 2 (Null), Row 3 ("") are empty.
    assert_eq!(res_empty.indices, vec![1, 2, 3]);

    // Bool(false) is auto-removed so all rows pass.
    let res_disabled = evaluate_filters(
        &data,
        &cols_empty,
        &vec![ColumnFilter::new("notes", FilterValue::Bool(false))],
        None,
        &opts,
    );
    assert_eq!(res_disabled.indices, vec![0, 1, 2, 3, 4]);

    let mut cols_not_empty = base_columns();
    cols_not_empty[4] = cols_not_empty[4]
        .clone()
        .with_filter_strategy(FilterStrategy::NotEmpty);
    let res_not_empty = evaluate_filters(
        &data,
        &cols_not_empty,
        &vec![ColumnFilter::new("notes", FilterValue::Bool(true))],
        None,
        &opts,
    );
    assert_eq!(res_not_empty.indices, vec![0, 4]);
}

#[test]
fn array_filter_strategies_arr_has_includes_some_and_all() {
    let data = sample_records();
    let opts = TableOptions::default();

    // ArrHas on scalar `status` column.
    let mut cols = base_columns();
    cols[1] = cols[1].clone().with_filter_strategy(FilterStrategy::ArrHas);
    let res_has = evaluate_filters(
        &data,
        &cols,
        &vec![ColumnFilter::new(
            "status",
            FilterValue::List(vec![CellValue::from("pending"), CellValue::from("failed")]),
        )],
        None,
        &opts,
    );
    assert_eq!(res_has.indices, vec![1, 3]);

    // ArrIncludes matches both List cells containing item and Text cells containing substring.
    let mut cols_inc = base_columns();
    cols_inc[5] = cols_inc[5].clone().with_filter_strategy(FilterStrategy::ArrIncludes);
    let res_inc = evaluate_filters(
        &data,
        &cols_inc,
        &vec![ColumnFilter::new(
            "tags",
            FilterValue::List(vec![CellValue::from("rust")]),
        )],
        None,
        &opts,
    );
    // Row 0 (["rust","ui"]), Row 1 (["rust"]), Row 4 ("rust-table").
    assert_eq!(res_inc.indices, vec![0, 1, 4]);

    // ArrIncludesSome matches only List cells intersecting with filter list.
    let mut cols_some = base_columns();
    cols_some[5] = cols_some[5]
        .clone()
        .with_filter_strategy(FilterStrategy::ArrIncludesSome);
    let res_some = evaluate_filters(
        &data,
        &cols_some,
        &vec![ColumnFilter::new(
            "tags",
            FilterValue::List(vec![CellValue::from("rust"), CellValue::from("wasm")]),
        )],
        None,
        &opts,
    );
    assert_eq!(res_some.indices, vec![0, 1, 3]);

    // ArrIncludesAll matches only List cells containing EVERY item.
    let mut cols_all = base_columns();
    cols_all[5] = cols_all[5]
        .clone()
        .with_filter_strategy(FilterStrategy::ArrIncludesAll);
    let res_all = evaluate_filters(
        &data,
        &cols_all,
        &vec![ColumnFilter::new(
            "tags",
            FilterValue::List(vec![CellValue::from("rust"), CellValue::from("ui")]),
        )],
        None,
        &opts,
    );
    assert_eq!(res_all.indices, vec![0]);
}

#[test]
fn between_and_between_inclusive_open_bounds() {
    let data = sample_records();
    let opts = TableOptions::default();

    // Exclusive Between (25.0, 50.0) -> neither 25.0 nor 50.0 matches.
    let mut cols_exc = base_columns();
    cols_exc[2] = cols_exc[2].clone().with_filter_strategy(FilterStrategy::Between);
    let res_exc = evaluate_filters(
        &data,
        &cols_exc,
        &vec![ColumnFilter::new(
            "amount",
            FilterValue::NumberRange(Some(25.0), Some(50.0)),
        )],
        None,
        &opts,
    );
    assert!(res_exc.indices.is_empty());

    // Open upper bound (25.0, None) -> row 1 (50).
    let res_exc_open = evaluate_filters(
        &data,
        &cols_exc,
        &vec![ColumnFilter::new(
            "amount",
            FilterValue::NumberRange(Some(25.0), None),
        )],
        None,
        &opts,
    );
    assert_eq!(res_exc_open.indices, vec![1]);

    // Inclusive BetweenInclusive [25.0, 50.0] -> rows 0 and 1.
    let mut cols_inc = base_columns();
    cols_inc[2] = cols_inc[2]
        .clone()
        .with_filter_strategy(FilterStrategy::BetweenInclusive);
    let res_inc = evaluate_filters(
        &data,
        &cols_inc,
        &vec![ColumnFilter::new(
            "amount",
            FilterValue::NumberRange(Some(25.0), Some(50.0)),
        )],
        None,
        &opts,
    );
    assert_eq!(res_inc.indices, vec![0, 1]);
}

#[test]
fn string_relational_and_equality_strategies() {
    let data = sample_records();
    let opts = TableOptions::default();

    // StartsWith (case-insensitive)
    let mut cols = base_columns();
    cols[0] = cols[0].clone().with_filter_strategy(FilterStrategy::StartsWith);
    assert_eq!(
        evaluate_filters(&data, &cols, &vec![ColumnFilter::text("name", "ch")], None, &opts)
            .indices,
        vec![2]
    );

    // EndsWith (case-insensitive)
    cols[0] = cols[0].clone().with_filter_strategy(FilterStrategy::EndsWith);
    assert_eq!(
        evaluate_filters(
            &data,
            &cols,
            &vec![ColumnFilter::text("name", "smith")],
            None,
            &opts
        )
        .indices,
        vec![0]
    );

    // IncludesStringSensitive
    cols[0] = cols[0]
        .clone()
        .with_filter_strategy(FilterStrategy::IncludesStringSensitive);
    assert_eq!(
        evaluate_filters(&data, &cols, &vec![ColumnFilter::text("name", "Alice")], None, &opts)
            .indices,
        vec![0]
    );
    assert!(
        evaluate_filters(&data, &cols, &vec![ColumnFilter::text("name", "alice")], None, &opts)
            .indices
            .is_empty()
    );

    // WeakEquals matches Int(50) with Text("50") and Text("30") with Number(30.0).
    cols[2] = cols[2].clone().with_filter_strategy(FilterStrategy::WeakEquals);
    assert_eq!(
        evaluate_filters(&data, &cols, &vec![ColumnFilter::text("amount", "50")], None, &opts)
            .indices,
        vec![1]
    );
    assert_eq!(
        evaluate_filters(
            &data,
            &cols,
            &vec![ColumnFilter::new("amount", FilterValue::Number(30.0))],
            None,
            &opts
        )
        .indices,
        vec![4]
    );

    // GreaterThan / LessThanOrEqual
    cols[2] = cols[2].clone().with_filter_strategy(FilterStrategy::GreaterThan);
    assert_eq!(
        evaluate_filters(
            &data,
            &cols,
            &vec![ColumnFilter::new("amount", FilterValue::Number(25.0))],
            None,
            &opts
        )
        .indices,
        vec![1, 4]
    );
}

#[test]
fn global_filter_ignores_disabled_columns_and_pass_matrix_supports_self_exclusion() {
    let data = sample_records();
    let mut cols = base_columns();
    // Disable global filter on `notes` so "VIP" in row 0 does not match global search.
    cols[4] = cols[4].clone().with_global_filter(false);
    let opts = TableOptions::default();

    let res_vip = evaluate_filters(&data, &cols, &vec![], Some("VIP"), &opts);
    assert!(
        res_vip.indices.is_empty(),
        "global filter must ignore columns with enable_global_filter = false"
    );

    // Combine column filter `status == "active"` (rows 0, 2, 4) with global filter `"a"`
    // (matches name: Alice(0), charlie(2), Dana(3), Eve Adams(4); status: active(0,2,4), failed(3)).
    // Narrow global query to `"adams"` (only row 4) + column filter `status = "active"` (rows 0, 2, 4)
    // + column filter `active = true` (rows 0, 2, 4).
    let filters = vec![
        ColumnFilter::text("status", "active"),
        ColumnFilter::new("active", FilterValue::Bool(true)),
    ];
    let res = evaluate_filters(&data, &cols, &filters, Some("smith"), &opts);
    // Only row 0 ("Alice Smith") passes status="active" AND active=true AND global="smith".
    assert_eq!(res.indices, vec![0]);

    let pm = &res.pass_matrix;
    assert_eq!(pm.row_count(), 5);
    assert!(pm.has_global_filter());
    assert_eq!(pm.active_column_ids(), &["status", "active"]);

    // passes_all: only row 0.
    assert!(pm.passes_all(0));
    assert!(!pm.passes_all(1));
    assert!(!pm.passes_all(2));

    // Excluding global filter: rows 0, 2, 4 pass (all active=true & status="active").
    let without_global: Vec<usize> = (0..data.len())
        .filter(|&i| pm.passes_excluding(i, None, true))
        .collect();
    assert_eq!(without_global, vec![0, 2, 4]);

    // Excluding `status` column filter while keeping `active=true` and `global="smith"`: still row 0.
    let without_status: Vec<usize> = (0..data.len())
        .filter(|&i| pm.passes_excluding(i, Some("status"), false))
        .collect();
    assert_eq!(without_status, vec![0]);

    // Check individual pass accessors.
    assert_eq!(pm.column_pass(0, "status"), Some(true));
    assert_eq!(pm.column_pass(1, "status"), Some(false));
    assert_eq!(pm.column_pass(0, "nonexistent"), None);
    assert_eq!(pm.global_pass(0), Some(true));
    assert_eq!(pm.global_pass(4), Some(false));
}
