use std::cmp::Ordering;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

use tablecore::{
    CellValue, ColumnDef, ColumnSort, SortDirection, SortFirstDir, SortStrategy, SortUndefined,
    SortingState, TableOptions, compare_alphanumeric, compare_basic, compare_datetime,
    compare_text, compute_toggled_sorting, next_sorting_order, resolve_first_sort_dir,
    sort_row_indices,
};

/// Reference split-based alphanumeric comparator matching `sortFns.test.ts:180-205`.
fn reference_alphanumeric(a_str: &str, b_str: &str) -> Ordering {
    fn split_chunks(s: &str) -> Vec<&str> {
        let mut chunks = Vec::new();
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let is_num = bytes[i].is_ascii_digit();
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() == is_num {
                i += 1;
            }
            chunks.push(&s[start..i]);
        }
        chunks
    }

    let a = split_chunks(a_str);
    let b = split_chunks(b_str);
    let mut ai = 0;
    let mut bi = 0;

    while ai < a.len() && bi < b.len() {
        let aa = a[ai];
        let bb = b[bi];
        ai += 1;
        bi += 1;

        let a_is_num = aa.as_bytes()[0].is_ascii_digit();
        let b_is_num = bb.as_bytes()[0].is_ascii_digit();

        match (a_is_num, b_is_num) {
            (false, false) => {
                let ord = aa.cmp(bb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (false, true) => return Ordering::Less,
            (true, false) => return Ordering::Greater,
            (true, true) => {
                let a_sig = aa.trim_start_matches('0');
                let b_sig = bb.trim_start_matches('0');
                let ord = a_sig.len().cmp(&b_sig.len()).then_with(|| a_sig.cmp(b_sig));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }

    (a.len() - ai).cmp(&(b.len() - bi))
}

#[test]
fn compare_alphanumeric_full_25_token_vocab_matrix_and_order_axioms() {
    // Exact 25-token vocabulary from TanStack Table `sortFns.test.ts:207-233`.
    const VOCAB: [&str; 25] = [
        "",
        "a",
        "ab",
        "1",
        "0",
        "12",
        "007",
        "7",
        "1a",
        "a1",
        "1a1",
        "a1a",
        "1a2b",
        "a1b2",
        "12ab34",
        "ab12cd",
        "item2",
        "item10",
        "2item",
        "10item",
        "a007b",
        "a7b",
        "nan",
        "infinity",
        "999999999999999999999999999999",
    ];

    for &a in &VOCAB {
        assert_eq!(compare_alphanumeric(a, a), Ordering::Equal, "reflexive: {a:?}");
        for &b in &VOCAB {
            let actual = compare_alphanumeric(a, b);
            let expected = reference_alphanumeric(a, b);
            assert_eq!(
                actual, expected,
                "parity mismatch for compare_alphanumeric({a:?}, {b:?})"
            );

            // Antisymmetry.
            let rev = compare_alphanumeric(b, a);
            assert_eq!(
                actual,
                rev.reverse(),
                "antisymmetry violation for ({a:?}, {b:?})"
            );
        }
    }

    // Transitivity across all 25^3 triples.
    for &a in &VOCAB {
        for &b in &VOCAB {
            let ab = compare_alphanumeric(a, b);
            if ab == Ordering::Greater {
                continue;
            }
            for &c in &VOCAB {
                let bc = compare_alphanumeric(b, c);
                if bc == Ordering::Greater {
                    continue;
                }
                let ac = compare_alphanumeric(a, c);
                assert!(
                    ac != Ordering::Greater,
                    "transitivity violation: {a:?} <= {b:?} <= {c:?} but {a:?} > {c:?}"
                );
            }
        }
    }

    // Spot checks for natural ordering and huge-integer arbitrary-precision comparison.
    assert_eq!(compare_alphanumeric("item2", "item10"), Ordering::Less);
    assert_eq!(compare_alphanumeric("abc", "123"), Ordering::Less);
    assert_eq!(compare_alphanumeric("item007", "item7"), Ordering::Equal);
    assert_eq!(
        compare_alphanumeric(
            "999999999999999999999999999998",
            "999999999999999999999999999999"
        ),
        Ordering::Less
    );
}

#[test]
fn schwartzian_accessor_invoked_exactly_once_per_row_defect_d1() {
    #[derive(Clone)]
    struct Item {
        label: String,
    }

    let n = 100usize;
    let data: Vec<Item> = (0..n)
        .rev()
        .map(|i| Item {
            label: format!("Item{}", (i * 37) % n),
        })
        .collect();
    let indices: Vec<usize> = (0..n).collect();

    // Test with SortStrategy::Auto (samples up to 10 values without extra accessor calls).
    let calls_auto = Arc::new(AtomicUsize::new(0));
    let calls_auto_clone = Arc::clone(&calls_auto);
    let cols_auto = vec![ColumnDef::accessor("label", "Label", move |row: &Item| {
        calls_auto_clone.fetch_add(1, AtomicOrdering::SeqCst);
        CellValue::Text(row.label.clone())
    })];
    let sorting: SortingState = vec![ColumnSort::asc("label")];
    let options = TableOptions::default();

    let sorted = sort_row_indices(&data, &indices, &cols_auto, &sorting, &options);
    assert_eq!(sorted.len(), n);
    assert_eq!(
        calls_auto.load(AtomicOrdering::SeqCst),
        n,
        "Auto sort must invoke accessor exactly N times (Schwartzian), not O(N log N)"
    );
    assert_eq!(data[sorted[0]].label, "Item0");
    assert_eq!(data[sorted[1]].label, "Item1");
    assert_eq!(data[sorted[2]].label, "Item2");
    assert_eq!(data[sorted[10]].label, "Item10");

    // Test with explicit SortStrategy::Alphanumeric.
    let calls_alpha = Arc::new(AtomicUsize::new(0));
    let calls_alpha_clone = Arc::clone(&calls_alpha);
    let cols_alpha = vec![
        ColumnDef::accessor("label", "Label", move |row: &Item| {
            calls_alpha_clone.fetch_add(1, AtomicOrdering::SeqCst);
            CellValue::Text(row.label.clone())
        })
        .with_sort_strategy(SortStrategy::Alphanumeric),
    ];

    let sorted2 = sort_row_indices(&data, &indices, &cols_alpha, &sorting, &options);
    assert_eq!(sorted2, sorted);
    assert_eq!(calls_alpha.load(AtomicOrdering::SeqCst), n);
}

#[test]
fn sort_undefined_first_last_invariant_and_less_greater_flipping() {
    #[derive(Clone)]
    struct Row {
        val: Option<i64>,
        tie: i64,
    }

    let data = vec![
        Row { val: Some(20), tie: 2 },
        Row { val: None, tie: 9 },
        Row { val: Some(10), tie: 1 },
        Row { val: None, tie: 3 },
        Row { val: Some(30), tie: 0 },
    ];
    let indices: Vec<usize> = (0..data.len()).collect();
    let options = TableOptions::default();

    let make_cols = |mode: SortUndefined, invert: bool| {
        vec![
            ColumnDef::accessor("val", "Val", |r: &Row| CellValue::from(r.val))
                .with_sort_undefined(mode)
                .with_invert_sorting(invert),
            ColumnDef::accessor("tie", "Tie", |r: &Row| CellValue::Int(r.tie)),
        ]
    };

    // First: Nulls stay at the front even when desc = true and invert_sorting = true.
    // Both-Null rows continue to secondary sort column ("tie" asc => row 3 (tie=3) before row 1 (tie=9)).
    let sorting_desc = vec![ColumnSort::desc("val"), ColumnSort::asc("tie")];
    let res_first_desc = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::First, false),
        &sorting_desc,
        &options,
    );
    assert_eq!(res_first_desc, vec![3, 1, 4, 0, 2]);

    let res_first_desc_invert = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::First, true),
        &sorting_desc,
        &options,
    );
    // desc + invert => non-nulls sort ascending (10, 20, 30), nulls still FIRST!
    assert_eq!(res_first_desc_invert, vec![3, 1, 2, 0, 4]);

    // Last: Nulls stay at the end regardless of desc and invert_sorting.
    let res_last_desc = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Last, false),
        &sorting_desc,
        &options,
    );
    assert_eq!(res_last_desc, vec![4, 0, 2, 3, 1]);

    let res_last_desc_invert = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Last, true),
        &sorting_desc,
        &options,
    );
    assert_eq!(res_last_desc_invert, vec![2, 0, 4, 3, 1]);

    // Less: Asc => Nulls first; Desc => Nulls flip to last; Desc + Invert => Nulls flip back to first.
    let sorting_asc = vec![ColumnSort::asc("val"), ColumnSort::asc("tie")];
    let res_less_asc = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Less, false),
        &sorting_asc,
        &options,
    );
    assert_eq!(res_less_asc, vec![3, 1, 2, 0, 4]);

    let res_less_desc = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Less, false),
        &sorting_desc,
        &options,
    );
    assert_eq!(res_less_desc, vec![4, 0, 2, 3, 1]);

    let res_less_desc_invert = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Less, true),
        &sorting_desc,
        &options,
    );
    assert_eq!(res_less_desc_invert, vec![3, 1, 2, 0, 4]);

    // Greater: Asc => Nulls last; Desc => Nulls flip to first.
    let res_greater_asc = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Greater, false),
        &sorting_asc,
        &options,
    );
    assert_eq!(res_greater_asc, vec![2, 0, 4, 3, 1]);

    let res_greater_desc = sort_row_indices(
        &data,
        &indices,
        &make_cols(SortUndefined::Greater, false),
        &sorting_desc,
        &options,
    );
    assert_eq!(res_greater_desc, vec![3, 1, 4, 0, 2]);
}

#[test]
fn multi_sort_tie_breaking_and_original_index_stability() {
    #[derive(Clone)]
    struct Row {
        group: &'static str,
        score: i64,
    }

    let data = vec![
        Row { group: "b", score: 10 }, // 0
        Row { group: "a", score: 20 }, // 1
        Row { group: "a", score: 20 }, // 2 (exact tie with 1 -> must preserve 1 < 2)
        Row { group: "a", score: 10 }, // 3
        Row { group: "b", score: 20 }, // 4
    ];
    let cols = vec![
        ColumnDef::accessor("group", "Group", |r: &Row| CellValue::from(r.group)),
        ColumnDef::accessor("score", "Score", |r: &Row| CellValue::Int(r.score)),
    ];
    let options = TableOptions::default();

    // Reverse input indices to verify tie-break uses original row index (1 before 2).
    let indices = vec![4, 2, 1, 3, 0];
    let sorting = vec![ColumnSort::asc("group"), ColumnSort::desc("score")];
    let sorted = sort_row_indices(&data, &indices, &cols, &sorting, &options);
    assert_eq!(sorted, vec![1, 2, 3, 4, 0]);
}

#[test]
fn non_sortable_column_ignored_in_toggle_and_sort_defect_d3() {
    #[derive(Clone)]
    struct Row {
        name: &'static str,
        secret: i64,
    }

    let data = vec![
        Row { name: "b", secret: 30 },
        Row { name: "a", secret: 10 },
        Row { name: "c", secret: 20 },
    ];
    let cols = vec![
        ColumnDef::accessor("name", "Name", |r: &Row| CellValue::from(r.name)),
        ColumnDef::accessor("secret", "Secret", |r: &Row| CellValue::Int(r.secret))
            .with_sortable(false),
    ];
    let options = TableOptions::default();
    let indices = vec![0, 1, 2];

    // compute_toggled_sorting returns None for non-sortable column.
    assert_eq!(
        compute_toggled_sorting(&cols[1], &Vec::new(), None, false, &data, &indices, &options),
        None
    );

    // Manually injected sorting state on non-sortable column leaves row order untouched.
    let injected = vec![ColumnSort::asc("secret")];
    let result = sort_row_indices(&data, &indices, &cols, &injected, &options);
    assert_eq!(result, vec![0, 1, 2]);

    // Nonexistent column also ignored.
    let missing = vec![ColumnSort::asc("does_not_exist")];
    assert_eq!(
        sort_row_indices(&data, &indices, &cols, &missing, &options),
        vec![0, 1, 2]
    );
}

#[test]
fn toggle_sorting_rules_max_multi_removal_and_auto_first_dir() {
    #[derive(Clone)]
    struct Row {
        name: Option<&'static str>,
        amount: Option<i64>,
        age: i64,
    }

    let data = vec![
        Row { name: None, amount: None, age: 10 },
        Row { name: None, amount: Some(100), age: 20 },
        Row { name: Some("Alice"), amount: Some(200), age: 30 },
    ];
    let cols = [
        ColumnDef::accessor("name", "Name", |r: &Row| CellValue::from(r.name)),
        ColumnDef::accessor("amount", "Amount", |r: &Row| CellValue::from(r.amount)),
        ColumnDef::accessor("age", "Age", |r: &Row| CellValue::Int(r.age)),
    ];
    let indices = vec![0, 1, 2];

    // SortFirstDir::Auto skips leading Nulls: Text -> Asc, Int -> Desc.
    let auto_opts = TableOptions {
        sort_first_dir: SortFirstDir::Auto,
        ..Default::default()
    };
    assert_eq!(
        resolve_first_sort_dir(&cols[0], &data, &indices, &auto_opts),
        SortDirection::Asc
    );
    assert_eq!(
        resolve_first_sort_dir(&cols[1], &data, &indices, &auto_opts),
        SortDirection::Desc
    );

    // Default cycle: None -> Asc -> Desc -> None.
    let opts = TableOptions::default();
    let s1 = compute_toggled_sorting(&cols[0], &Vec::new(), None, false, &data, &indices, &opts)
        .unwrap();
    assert_eq!(s1, vec![ColumnSort::asc("name")]);
    let s2 = compute_toggled_sorting(&cols[0], &s1, None, false, &data, &indices, &opts).unwrap();
    assert_eq!(s2, vec![ColumnSort::desc("name")]);
    let s3 = compute_toggled_sorting(&cols[0], &s2, None, false, &data, &indices, &opts).unwrap();
    assert!(s3.is_empty());

    // enable_sorting_removal = false: cycles Asc <-> Desc without removing.
    let no_remove = TableOptions {
        enable_sorting_removal: false,
        ..Default::default()
    };
    assert_eq!(
        next_sorting_order(&cols[0], &s2, &data, &indices, &no_remove, false),
        SortDirection::Asc
    );
    let s_cycle =
        compute_toggled_sorting(&cols[0], &s2, None, false, &data, &indices, &no_remove).unwrap();
    assert_eq!(s_cycle, vec![ColumnSort::asc("name")]);

    // enable_multi_remove = false: in multi-sort, cycles instead of removing; single-sort still removes.
    let no_multi_remove = TableOptions {
        enable_multi_remove: false,
        ..Default::default()
    };
    let multi_state = vec![ColumnSort::desc("name"), ColumnSort::asc("age")];
    let toggled_multi = compute_toggled_sorting(
        &cols[0],
        &multi_state,
        None,
        true,
        &data,
        &indices,
        &no_multi_remove,
    )
    .unwrap();
    assert_eq!(
        toggled_multi,
        vec![ColumnSort::asc("name"), ColumnSort::asc("age")]
    );

    // max_multi_sort_col_count = Some(2): retains the latest 2 columns.
    let max2 = TableOptions {
        max_multi_sort_col_count: Some(2),
        ..Default::default()
    };
    let m1 = compute_toggled_sorting(&cols[0], &Vec::new(), None, true, &data, &indices, &max2)
        .unwrap();
    let m2 = compute_toggled_sorting(&cols[1], &m1, None, true, &data, &indices, &max2).unwrap();
    let m3 = compute_toggled_sorting(&cols[2], &m2, None, true, &data, &indices, &max2).unwrap();
    assert_eq!(m3, vec![ColumnSort::asc("amount"), ColumnSort::asc("age")]);
}

#[test]
fn comparator_helpers_and_strategies() {
    assert_eq!(compare_text("item10", "item2"), Ordering::Less);
    assert_eq!(
        compare_basic(&CellValue::Int(5), &CellValue::Float(5.0)),
        Ordering::Equal
    );
    assert_eq!(
        compare_datetime(&CellValue::TimestampMs(1000), &CellValue::TimestampMs(2000)),
        Ordering::Less
    );
    assert_eq!(
        compare_datetime(&CellValue::TimestampMs(2000), &CellValue::Int(1000)),
        Ordering::Greater
    );

    // Custom sort strategy + Datetime auto-detection.
    let data = vec![
        (1_700_000_200_i64, "b"),
        (1_700_000_100_i64, "A"),
        (1_700_000_300_i64, "a"),
    ];
    let cols = vec![
        ColumnDef::accessor("ts", "TS", |r: &(i64, &str)| CellValue::TimestampMs(r.0)),
        ColumnDef::accessor("txt", "TXT", |r: &(i64, &str)| CellValue::from(r.1))
            .with_sort_strategy(SortStrategy::TextCaseSensitive),
    ];
    let indices = vec![0, 1, 2];
    let opts = TableOptions::default();

    assert_eq!(
        sort_row_indices(&data, &indices, &cols, &vec![ColumnSort::asc("ts")], &opts),
        vec![1, 0, 2]
    );
    assert_eq!(
        sort_row_indices(&data, &indices, &cols, &vec![ColumnSort::asc("txt")], &opts),
        vec![1, 2, 0]
    );
}
