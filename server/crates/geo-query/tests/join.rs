//! The join's SQL builder: names are checked and quoted, and every statement passes the guard.
//! The end-to-end join (against fixtures and a reference count) is tested in geo-server.
mod common;

use geo_query::join::{
    AggFn, Aggregate, JoinSpec, point_types, spatial_join, spatial_join_summary,
};

fn spec<'a>(aggs: &'a [Aggregate]) -> JoinSpec<'a> {
    JoinSpec {
        points: "ds_pts_1",
        point_geom: "geometry",
        boundary: "ds_bnd_1",
        key: "pcode",
        aggregates: aggs,
    }
}

#[test]
fn fn_is_a_closed_set() {
    for ok in ["count", "sum", "mean", "max"] {
        AggFn::parse(ok).unwrap();
    }
    for bad in ["median", "SUM", "sum)", "", "count; DROP TABLE x"] {
        assert!(AggFn::parse(bad).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn the_join_and_summary_pass_the_guard_and_read_only_the_two_views() {
    let aggs = [
        Aggregate {
            column: "registrations".into(),
            func: AggFn::Sum,
        },
        Aggregate {
            column: "stage_id".into(),
            func: AggFn::Count,
        },
    ];
    let v = spatial_join(&spec(&aggs)).unwrap();
    assert_eq!(
        v.datasets.iter().cloned().collect::<Vec<_>>(),
        vec!["ds_bnd_1".to_string(), "ds_pts_1".to_string()]
    );
    let s = spatial_join_summary(&spec(&aggs)).unwrap();
    assert_eq!(s.datasets.len(), 2);
    point_types("ds_pts_1", "geometry").unwrap();
}

#[test]
fn a_hostile_column_name_is_quoted_and_then_refused_by_the_guard() {
    let aggs = [Aggregate {
        column: "x\"; DROP TABLE datasets; --".into(),
        func: AggFn::Count,
    }];
    let err = spatial_join(&spec(&aggs)).unwrap_err();
    assert!(matches!(err, geo_query::QueryError::Rejected(_)), "{err:?}");
}

#[test]
fn output_names_may_not_collide() {
    // `sum_x` twice, and an aggregate named like the key or the point count.
    let twice = [
        Aggregate {
            column: "x".into(),
            func: AggFn::Sum,
        },
        Aggregate {
            column: "x".into(),
            func: AggFn::Sum,
        },
    ];
    assert!(spatial_join(&spec(&twice)).is_err());
    let clash = [Aggregate {
        column: "pcode".into(),
        func: AggFn::Count,
    }];
    let mut s = spec(&clash);
    s.key = "count_pcode";
    assert!(spatial_join(&s).is_err());
}
