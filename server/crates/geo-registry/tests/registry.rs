mod common;
use common::*;
use geo_registry::{Dataset, FileStore, Kind};
use std::sync::Mutex;

struct Recording(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl FileStore for Recording {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.0.lock().unwrap().push(d.id.clone());
        Ok(())
    }
}

#[tokio::test]
async fn migration_applies_and_roundtrips() {
    let db = TestDb::new().await;
    let d = geo_registry::insert(&db.pool, &wards("levdex"))
        .await
        .unwrap();
    assert_dataset(&d, "ds_wards");
    assert_eq!(d.row_count, Some(12));
    assert_eq!(d.extent.as_deref().unwrap().len(), 4);
    assert!(d.created_at.ends_with('Z'));
    let got = geo_registry::get(&db.pool, "ds_wards")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got, d);
    assert!(
        geo_registry::get(&db.pool, "ds_nope")
            .await
            .unwrap()
            .is_none()
    );
    db.drop().await;
}

#[tokio::test]
async fn check_rejects_bad_prefix_kind_pairs() {
    let db = TestDb::new().await;
    for (id, kind) in [
        ("proj_x", Kind::Vector),
        ("ds_x", Kind::Projection),
        ("ds_y", Kind::Boundary),
        ("bnd_z", Kind::Table),
    ] {
        let r = sqlx::query(
            "INSERT INTO datasets (id, kind, source, name, location, owner_host) VALUES ($1,$2,'duckdb','n','l','h')",
        )
        .bind(id)
        .bind(kind.as_str())
        .execute(&db.pool)
        .await;
        assert!(r.is_err(), "{id} as {kind:?} should be rejected");
        // The Rust-side guard agrees.
        assert!(
            geo_registry::insert(&db.pool, &new_dataset(id, kind, "h"))
                .await
                .is_err()
        );
    }
    for (id, kind) in [
        ("ds_a", Kind::Raster),
        ("proj_a", Kind::Projection),
        ("bnd_a", Kind::Boundary),
    ] {
        geo_registry::insert(&db.pool, &new_dataset(id, kind, "h"))
            .await
            .unwrap();
    }
    let bad_kind = sqlx::query("INSERT INTO datasets (id, kind, source, name, location, owner_host) VALUES ('ds_k','blob','duckdb','n','l','h')")
        .execute(&db.pool)
        .await;
    assert!(bad_kind.is_err());
    db.drop().await;
}

#[tokio::test]
async fn list_returns_only_owned_and_granted() {
    let db = TestDb::new().await;
    geo_registry::insert(&db.pool, &new_dataset("ds_a1", Kind::Vector, "a"))
        .await
        .unwrap();
    geo_registry::insert(&db.pool, &new_dataset("ds_a2", Kind::Table, "a"))
        .await
        .unwrap();
    geo_registry::insert(&db.pool, &new_dataset("ds_b1", Kind::Vector, "b"))
        .await
        .unwrap();
    geo_registry::insert(&db.pool, &new_dataset("ds_b2", Kind::Vector, "b"))
        .await
        .unwrap();
    geo_registry::grant(&db.pool, "ds_b2", "a").await.unwrap();

    let ids = |v: Vec<Dataset>| v.into_iter().map(|d| d.id).collect::<Vec<_>>();
    let all = ids(geo_registry::list(&db.pool, "a", None, None).await.unwrap());
    assert_eq!(all, ["ds_a1", "ds_a2", "ds_b2"]);
    let vec_only = ids(geo_registry::list(&db.pool, "a", Some(Kind::Vector), None)
        .await
        .unwrap());
    assert_eq!(vec_only, ["ds_a1", "ds_b2"]);
    let from_b = ids(geo_registry::list(&db.pool, "a", None, Some("b"))
        .await
        .unwrap());
    assert_eq!(from_b, ["ds_b2"]);
    let b_sees = ids(geo_registry::list(&db.pool, "b", None, None).await.unwrap());
    assert_eq!(b_sees, ["ds_b1", "ds_b2"]);
    assert!(
        geo_registry::is_granted(&db.pool, "ds_b2", "a")
            .await
            .unwrap()
    );
    assert!(
        !geo_registry::is_granted(&db.pool, "ds_b1", "a")
            .await
            .unwrap()
    );
    db.drop().await;
}

#[tokio::test]
async fn pin_and_delete() {
    let db = TestDb::new().await;
    geo_registry::insert(&db.pool, &new_dataset("ds_p", Kind::Vector, "a"))
        .await
        .unwrap();
    geo_registry::grant(&db.pool, "ds_p", "b").await.unwrap();
    let d = geo_registry::set_pinned(&db.pool, "ds_p", true)
        .await
        .unwrap()
        .unwrap();
    assert!(d.pinned);
    assert!(
        geo_registry::set_pinned(&db.pool, "ds_none", true)
            .await
            .unwrap()
            .is_none()
    );
    assert!(geo_registry::delete(&db.pool, "ds_p").await.unwrap());
    assert!(!geo_registry::delete(&db.pool, "ds_p").await.unwrap());
    // Grants go with the dataset.
    assert!(
        !geo_registry::is_granted(&db.pool, "ds_p", "b")
            .await
            .unwrap()
    );
    db.drop().await;
}

#[tokio::test]
async fn purge_removes_expired_unpinned_and_keeps_the_rest() {
    let db = TestDb::new().await;
    let past = Some("2020-01-01T00:00:00Z".to_string());
    let future = Some("2999-01-01T00:00:00Z".to_string());
    let mk = |id: &str, exp: &Option<String>, pinned: bool, managed: bool| {
        let mut d = new_dataset(id, Kind::Vector, "a");
        d.expires_at = exp.clone();
        d.pinned = pinned;
        d.managed = managed;
        d
    };
    for d in [
        mk("ds_expired_managed", &past, false, true),
        mk("ds_expired_url", &past, false, false),
        mk("ds_expired_pinned", &past, true, true),
        mk("ds_future", &future, false, true),
        mk("ds_never", &None, false, true),
    ] {
        geo_registry::insert(&db.pool, &d).await.unwrap();
    }
    assert_eq!(
        geo_registry::expired_ids(&db.pool).await.unwrap(),
        ["ds_expired_managed", "ds_expired_url"]
    );
    let store = Recording(Mutex::new(vec![]));
    let removed = geo_registry::purge_expired(&db.pool, &store).await.unwrap();
    assert_eq!(removed, ["ds_expired_managed", "ds_expired_url"]);
    // Files are removed for managed rows only.
    assert_eq!(*store.0.lock().unwrap(), ["ds_expired_managed"]);
    let left: Vec<_> = geo_registry::list(&db.pool, "a", None, None)
        .await
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(left, ["ds_expired_pinned", "ds_future", "ds_never"]);
    db.drop().await;
}

#[tokio::test]
async fn failed_file_removal_keeps_the_record() {
    struct Failing;
    #[async_trait::async_trait]
    impl FileStore for Failing {
        async fn remove(&self, _: &Dataset) -> Result<(), String> {
            Err("boom".into())
        }
    }
    let db = TestDb::new().await;
    let mut d = new_dataset("ds_x", Kind::Vector, "a");
    d.expires_at = Some("2020-01-01T00:00:00Z".into());
    d.managed = true;
    geo_registry::insert(&db.pool, &d).await.unwrap();
    assert!(
        geo_registry::purge_expired(&db.pool, &Failing)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(geo_registry::get(&db.pool, "ds_x").await.unwrap().is_some());
    db.drop().await;
}
