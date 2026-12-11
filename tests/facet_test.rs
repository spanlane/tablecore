use tablecore::{
    CellValue, ColumnDef, FacetKey, FilterStrategy, FilterValue, TableCore, TableOptions,
};

struct Item {
    status: Option<String>,
    email: String,
    score: CellValue,
    tags: Vec<String>,
    internal_code: i64,
}

fn make_columns() -> Vec<ColumnDef<Item>> {
    vec![
        ColumnDef::accessor("status", "Status", |r: &Item| match &r.status {
            Some(s) => CellValue::Text(s.clone()),
            None => CellValue::Null,
        })
        .with_filter_strategy(FilterStrategy::EqualsString),
        ColumnDef::accessor_text("email", "Email", |r: &Item| r.email.clone()),
        ColumnDef::accessor("score", "Score", |r: &Item| r.score.clone()),
        ColumnDef::accessor("tags", "Tags", |r: &Item| {
            CellValue::List(r.tags.iter().cloned().map(CellValue::Text).collect())
        })
        .with_global_filter(false),
        ColumnDef::accessor("internal_code", "Code", |r: &Item| {
            CellValue::Int(r.internal_code)
        })
        .with_global_filter(false),
        ColumnDef::<Item>::display("actions", "Actions"),
    ]
}

fn sample_items() -> Vec<Item> {
    vec![
        Item {
            status: Some("active".into()),
            email: "alice@example.com".into(),
            score: CellValue::Float(10.5),
            tags: vec!["rust".into(), "ui".into()],
            internal_code: 100,
        },
        Item {
            status: Some("active".into()),
            email: "bob@example.com".into(),
            score: CellValue::Int(25),
            tags: vec!["rust".into()],
            internal_code: 200,
        },
        Item {
            status: Some("pending".into()),
            email: "carol@example.com".into(),
            score: CellValue::Float(f64::NAN),
            tags: vec!["wasm".into()],
            internal_code: 300,
        },
        Item {
            status: Some("failed".into()),
            email: "dave@example.com".into(),
            score: CellValue::Float(f64::INFINITY),
            tags: vec![],
            internal_code: 400,
        },
        Item {
            status: None,
            email: "erin@example.com".into(),
            score: CellValue::Null,
            tags: vec!["ui".into()],
            internal_code: 500,
        },
    ]
}

#[test]
fn self_excluding_facet_counts_preserve_null_and_sibling_values() {
    let mut table = TableCore::new(sample_items(), make_columns(), TableOptions::default());

    // Filter status == "active": only rows 0 and 1 pass the full filter.
    table.set_column_filter("status", FilterValue::from("active"));
    assert_eq!(table.filtered_indices(), &[0, 1]);

    // Status facet excludes its own filter -> sees all 5 rows, preserving pending/failed/Null.
    let status_facets = table.faceted_unique_values("status");
    assert_eq!(status_facets.get(&FacetKey::Text("active".into())), Some(&2));
    assert_eq!(status_facets.get(&FacetKey::Text("pending".into())), Some(&1));
    assert_eq!(status_facets.get(&FacetKey::Text("failed".into())), Some(&1));
    assert_eq!(status_facets.get(&FacetKey::Null), Some(&1));

    // Email facet DOES apply status == "active" -> only sees alice & bob.
    let email_facets = table.faceted_unique_values("email");
    assert_eq!(email_facets.len(), 2);
    assert_eq!(
        email_facets.get(&FacetKey::Text("alice@example.com".into())),
        Some(&1)
    );
    assert_eq!(
        email_facets.get(&FacetKey::Text("bob@example.com".into())),
        Some(&1)
    );
    assert_eq!(
        email_facets.get(&FacetKey::Text("carol@example.com".into())),
        None
    );

    // Display-only column returns empty facet map.
    assert!(table.faceted_unique_values("actions").is_empty());
}

#[test]
fn facet_flattens_list_and_prefers_unique_values_accessor() {
    let mut cols = make_columns();
    cols.push(
        ColumnDef::accessor_text("custom_tags", "Custom Tags", |r: &Item| r.tags.join(","))
            .with_unique_values_accessor(|r: &Item| {
                r.tags
                    .iter()
                    .map(|t| CellValue::Text(format!("tag:{t}")))
                    .collect()
            }),
    );

    let table = TableCore::new(sample_items(), cols, TableOptions::default());

    let list_facets = table.faceted_unique_values("tags");
    assert_eq!(list_facets.get(&FacetKey::Text("rust".into())), Some(&2));
    assert_eq!(list_facets.get(&FacetKey::Text("ui".into())), Some(&2));
    assert_eq!(list_facets.get(&FacetKey::Text("wasm".into())), Some(&1));

    let custom_facets = table.faceted_unique_values("custom_tags");
    assert_eq!(
        custom_facets.get(&FacetKey::Text("tag:rust".into())),
        Some(&2)
    );
    assert_eq!(custom_facets.get(&FacetKey::Text("tag:ui".into())), Some(&2));
    assert_eq!(
        custom_facets.get(&FacetKey::Text("tag:wasm".into())),
        Some(&1)
    );
}

#[test]
fn global_faceting_excludes_global_filter_and_respects_column_filters_and_opt_out() {
    let mut table = TableCore::new(sample_items(), make_columns(), TableOptions::default());

    table.set_column_filter("status", FilterValue::from("active"));
    table.set_global_filter(Some("alice".into()));

    // Full filtered result: only row 0 (active + alice).
    assert_eq!(table.filtered_indices(), &[0]);

    // Global faceted rows exclude __global__ but keep status == "active" -> rows 0 and 1.
    assert_eq!(table.global_faceted_row_indices(), vec![0, 1]);

    // Global unique values aggregate globally-filterable columns (status, email, score) on rows 0, 1,
    // excluding tags & internal_code which have enable_global_filter = false.
    let global_unique = table.global_faceted_unique_values();
    assert_eq!(global_unique.get(&FacetKey::Text("active".into())), Some(&2));
    assert_eq!(
        global_unique.get(&FacetKey::Text("bob@example.com".into())),
        Some(&1)
    );
    assert_eq!(global_unique.get(&FacetKey::Text("rust".into())), None);
    assert_eq!(global_unique.get(&FacetKey::Int(100)), None);

    // Global min/max sees score 10.5 and 25.0 (ignores internal_code 100/200 because not globally filterable).
    assert_eq!(table.global_faceted_min_max_values(), Some((10.5, 25.0)));
}

#[test]
fn min_max_ignores_nan_inf_non_numeric_and_returns_none_when_empty() {
    let table = TableCore::new(sample_items(), make_columns(), TableOptions::default());
    // Rows have: 10.5, 25, NaN, +inf, Null -> finite range is (10.5, 25.0).
    assert_eq!(table.faceted_min_max_values("score"), Some((10.5, 25.0)));

    // Text-only column has no numeric values -> None.
    assert_eq!(table.faceted_min_max_values("email"), None);

    // Display-only column -> None.
    assert_eq!(table.faceted_min_max_values("actions"), None);

    // Empty dataset -> None.
    let empty_table = TableCore::new(Vec::<Item>::new(), make_columns(), TableOptions::default());
    assert_eq!(empty_table.faceted_min_max_values("score"), None);
    assert_eq!(empty_table.global_faceted_min_max_values(), None);
}
