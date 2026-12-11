use core::cmp::Ordering;
use std::collections::BTreeSet;

use tablecore::{
    CellValue, ColumnSort, FacetKey, PaginationState, SortDirection, TableDirtyFlags,
};
#[cfg(feature = "serde")]
use tablecore::{ColumnFilter, FilterValue, TableState};

#[test]
fn cell_value_cmp_basic_satisfies_total_order_axioms() {
    let values = [
        CellValue::Null,
        CellValue::Bool(false),
        CellValue::Bool(true),
        CellValue::Float(f64::NEG_INFINITY),
        CellValue::Int(i64::MIN),
        CellValue::Float(-1.5),
        CellValue::Int(-1),
        CellValue::Float(-0.0),
        CellValue::Float(0.0),
        CellValue::Int(0),
        CellValue::Int(2),
        CellValue::Float(2.5),
        CellValue::Int(9_007_199_254_740_992),
        CellValue::Float(9_007_199_254_740_992.0),
        CellValue::Int(9_007_199_254_740_993),
        CellValue::Int(i64::MAX),
        CellValue::Float(f64::INFINITY),
        CellValue::Float(f64::NAN),
        CellValue::Float(-f64::NAN),
        CellValue::TimestampMs(1_700_000_000_000),
        CellValue::Text(String::from("alpha")),
        CellValue::Text(String::from("beta")),
        CellValue::List(vec![]),
        CellValue::List(vec![CellValue::Int(1)]),
    ];

    // Reflexive
    for a in &values {
        assert_eq!(a.cmp_basic(a), Ordering::Equal, "reflexive failed for {a:?}");
    }

    // Antisymmetric
    for a in &values {
        for b in &values {
            let ab = a.cmp_basic(b);
            let ba = b.cmp_basic(a);
            assert_eq!(ab, ba.reverse(), "antisymmetry failed for {a:?} vs {b:?}");
        }
    }

    // Transitive
    for a in &values {
        for b in &values {
            for c in &values {
                let ab = a.cmp_basic(b);
                let bc = b.cmp_basic(c);
                let ac = a.cmp_basic(c);
                if ab != Ordering::Greater && bc != Ordering::Greater {
                    assert_ne!(
                        ac,
                        Ordering::Greater,
                        "transitivity failed for {a:?} <= {b:?} <= {c:?}"
                    );
                }
                if ab == Ordering::Less && bc == Ordering::Less {
                    assert_eq!(
                        ac,
                        Ordering::Less,
                        "strict transitivity failed for {a:?} < {b:?} < {c:?}"
                    );
                }
            }
        }
    }

    // -0.0 and +0.0 collapse to Equal
    assert_eq!(
        CellValue::Float(-0.0).cmp_basic(&CellValue::Float(0.0)),
        Ordering::Equal
    );
    assert_eq!(
        CellValue::Float(-0.0).cmp_basic(&CellValue::Int(0)),
        Ordering::Equal
    );
    // All NaNs compare Equal to each other and Greater than +Inf
    assert_eq!(
        CellValue::Float(f64::NAN).cmp_basic(&CellValue::Float(-f64::NAN)),
        Ordering::Equal
    );
    assert_eq!(
        CellValue::Float(f64::NAN).cmp_basic(&CellValue::Float(f64::INFINITY)),
        Ordering::Greater
    );
}

#[test]
fn facet_key_normalizes_neg_zero_and_nan_and_orders_numerically() {
    let neg_zero = FacetKey::from(&CellValue::Float(-0.0));
    let pos_zero = FacetKey::from(&CellValue::Float(0.0));
    assert_eq!(neg_zero, pos_zero);
    assert_eq!(neg_zero.cmp(&pos_zero), Ordering::Equal);

    let nan1 = FacetKey::from(&CellValue::Float(f64::NAN));
    let nan2 = FacetKey::from(&CellValue::Float(-f64::NAN));
    assert_eq!(nan1, nan2);
    assert_eq!(nan1.cmp(&nan2), Ordering::Equal);

    // Numeric ordering of FloatBits (NOT raw u64 bit order, where negative floats have sign bit 1)
    let neg_inf = FacetKey::from_f64(f64::NEG_INFINITY);
    let neg_val = FacetKey::from_f64(-1.5);
    let zero = FacetKey::from_f64(0.0);
    let pos_val = FacetKey::from_f64(2.5);
    let pos_inf = FacetKey::from_f64(f64::INFINITY);

    let mut set = BTreeSet::new();
    set.insert(nan1.clone());
    set.insert(pos_inf.clone());
    set.insert(neg_val.clone());
    set.insert(pos_val.clone());
    set.insert(neg_zero.clone());
    set.insert(pos_zero.clone());
    set.insert(neg_inf.clone());
    set.insert(nan2.clone());

    let ordered: Vec<_> = set.into_iter().collect();
    assert_eq!(
        ordered,
        vec![neg_inf, neg_val, zero, pos_val, pos_inf, nan1]
    );
}

#[test]
fn cell_value_empty_and_conversions() {
    assert!(CellValue::Null.is_null());
    assert!(CellValue::Null.is_empty_value());
    assert!(CellValue::from("   \t\n").is_empty_value());
    assert!(CellValue::List(vec![]).is_empty_value());
    assert!(!CellValue::from("a").is_empty_value());
    assert!(!CellValue::from(0_i64).is_empty_value());
    assert_eq!(CellValue::from(Some(42_i32)), CellValue::Int(42));
    assert_eq!(CellValue::from(Option::<i32>::None), CellValue::Null);
    assert_eq!(CellValue::Float(-0.0).to_display_string(), "0");
    assert_eq!(CellValue::from("123").as_f64(), None);
    assert_eq!(CellValue::from(123_i64).as_f64(), Some(123.0));
}

#[test]
fn sort_direction_aria_and_data_attrs() {
    assert_eq!(SortDirection::default(), SortDirection::None);
    assert_eq!(SortDirection::None.aria_sort_attr(), None);
    assert_eq!(SortDirection::Asc.aria_sort_attr(), Some("ascending"));
    assert_eq!(SortDirection::Desc.aria_sort_attr(), Some("descending"));

    assert_eq!(SortDirection::None.data_sort_attr(), "none");
    assert_eq!(SortDirection::Asc.data_sort_attr(), "ascending");
    assert_eq!(SortDirection::Desc.data_sort_attr(), "descending");

    assert_eq!(SortDirection::None.next(), SortDirection::Asc);
    assert_eq!(SortDirection::Asc.next(), SortDirection::Desc);
    assert_eq!(SortDirection::Desc.next(), SortDirection::None);

    assert_eq!(ColumnSort::asc("name").direction(), SortDirection::Asc);
    assert_eq!(ColumnSort::desc("name").direction(), SortDirection::Desc);
}

#[test]
fn pagination_clamps_page_size_to_at_least_one() {
    assert_eq!(PaginationState::default(), PaginationState::new(0, 10));
    let clamped = PaginationState::new(0, 0);
    assert_eq!(clamped.page_index, 0);
    assert_eq!(clamped.page_size, 1);
}

#[test]
fn dirty_flags_operations() {
    let mut flags = TableDirtyFlags::NONE;
    assert!(flags.is_empty());
    flags.insert(TableDirtyFlags::SORTING);
    assert!(!flags.is_empty());
    assert!(flags.contains(TableDirtyFlags::SORTING));
    assert!(!flags.contains(TableDirtyFlags::FILTERING));
    let combined = flags | TableDirtyFlags::PAGINATION;
    assert!(combined.intersects(TableDirtyFlags::PAGINATION));
    assert_eq!(
        combined & TableDirtyFlags::SORTING,
        TableDirtyFlags::SORTING
    );
    assert!(TableDirtyFlags::ALL.contains(combined));
}

#[cfg(feature = "serde")]
#[test]
fn serde_round_trip_table_state_and_cell_value() {
    let mut state = TableState::default();
    state.sorting.push(ColumnSort::desc("amount"));
    state
        .column_filters
        .push(ColumnFilter::new("status", FilterValue::Text("active".into())));
    state.global_filter = Some(String::from("alice"));
    state.pagination = PaginationState::new(2, 25);
    state.row_selection.insert(String::from("row-1"));
    state.column_visibility.insert(String::from("email"), false);

    let json = serde_json::to_string(&state).expect("serialize TableState");
    let decoded: TableState = serde_json::from_str(&json).expect("deserialize TableState");
    assert_eq!(decoded, state);

    let val = CellValue::List(vec![
        CellValue::Null,
        CellValue::Bool(true),
        CellValue::Int(-7),
        CellValue::Float(3.25),
        CellValue::Text(String::from("ok")),
        CellValue::TimestampMs(1_700_000_000_000),
    ]);
    let val_json = serde_json::to_string(&val).expect("serialize CellValue");
    let val_decoded: CellValue = serde_json::from_str(&val_json).expect("deserialize CellValue");
    assert_eq!(val_decoded, val);
}
