#![allow(dead_code)]
use geo_registry::{Dataset, Kind, NewDataset, Source};
use serde_json::json;
use sqlx::{Connection, PgConnection, PgPool, postgres::PgPoolOptions};

pub struct TestDb {
    pub pool: PgPool,
    admin_url: String,
    name: String,
}

impl TestDb {
    /// A fresh database with the repo migrations applied.
    pub async fn new() -> Self {
        let admin_url = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
        let name = format!("geo_reg_{}", uuid::Uuid::new_v4().simple());
        let mut admin = PgConnection::connect(&admin_url).await.unwrap();
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&mut admin)
            .await
            .unwrap();
        let (base, _) = admin_url.rsplit_once('/').unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect(&format!("{base}/{name}"))
            .await
            .unwrap();
        sqlx::migrate!("../../migrations").run(&pool).await.unwrap();
        Self {
            pool,
            admin_url,
            name,
        }
    }

    pub async fn drop(self) {
        self.pool.close().await;
        let mut admin = PgConnection::connect(&self.admin_url).await.unwrap();
        sqlx::query(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await
            .unwrap();
    }
}

pub fn new_dataset(id: &str, kind: Kind, owner: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source: Source::Duckdb,
        name: "Test dataset".into(),
        location: "s3://openui-geo/test.geoparquet".into(),
        tiles_path: None,
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": [{"name": "value", "type": "double"}]}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: None,
        extent: None,
        stats: None,
    }
}

/// The wards fixture (`testdata/nairobi_wards_sample.geoparquet`): 12 rows, with sample rows stored.
pub fn wards(owner: &str) -> NewDataset {
    let samples: Vec<_> = (1..=12)
        .map(|i| {
            json!({"pcode": format!("KE047{i:02}"), "ward_name": format!("Ward Name {i}"), "parent_pcode": "KE047"})
        })
        .collect();
    NewDataset {
        id: "ds_wards".into(),
        kind: Kind::Vector,
        name: "Nairobi wards".into(),
        schema: json!({"columns": [
            {"name": "pcode", "type": "string"},
            {"name": "ward_name", "type": "string"},
            {"name": "parent_pcode", "type": "string"},
            {"name": "geometry", "type": "geometry"}
        ]}),
        row_count: Some(12),
        extent: Some(vec![36.65, -1.40, 37.10, -1.15]),
        stats: Some(json!({"samples": samples, "columns": {}})),
        ..new_dataset("ds_wards", Kind::Vector, owner)
    }
}

pub fn assert_dataset(d: &Dataset, id: &str) {
    assert_eq!(d.id, id);
}
