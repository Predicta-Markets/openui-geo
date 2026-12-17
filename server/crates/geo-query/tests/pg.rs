use std::collections::HashMap;

use geo_query::{QueryError, pg, validate};
use sqlx::{Connection, PgConnection, PgPool, postgres::PgPoolOptions};

struct Db {
    pool: PgPool,
    admin_url: String,
    name: String,
}

async fn db() -> Db {
    let admin_url = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
    let name = format!("geo_q_{}", uuid::Uuid::new_v4().simple());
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
    Db {
        pool,
        admin_url,
        name,
    }
}

impl Db {
    async fn drop(self) {
        self.pool.close().await;
        let mut admin = PgConnection::connect(&self.admin_url).await.unwrap();
        sqlx::query(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await
            .unwrap();
    }
}

fn map(id: &str, table: &str) -> HashMap<String, (String, String)> {
    HashMap::from([(id.to_string(), ("geo_data".to_string(), table.to_string()))])
}

#[test]
fn location_parsing() {
    assert_eq!(pg::parse_location("geo_data.wards").unwrap().1, "wards");
    for bad in [
        "public.datasets",
        "geo_data.a;drop",
        "geo_data.",
        "wards",
        "geo_data.\"x\"",
        "geo_data.A",
    ] {
        assert!(pg::parse_location(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn select_after_migration_and_limits() {
    let db = db().await;
    // A table created after the migration is readable through the default privileges.
    sqlx::query("CREATE TABLE geo_data.wards (name text, pop int, area numeric, geom geometry(Point, 4326))")
        .execute(&db.pool).await.unwrap();
    sqlx::query("INSERT INTO geo_data.wards SELECT 'w' || g, g, g * 1.5, ST_SetSRID(ST_MakePoint(36 + g, -1), 4326) FROM generate_series(1, 5) g")
        .execute(&db.pool).await.unwrap();

    let v = validate("SELECT name, pop, area, geom FROM ds_wards ORDER BY pop").unwrap();
    let out = pg::run(&db.pool, 5000, 100, v, &map("ds_wards", "wards"))
        .await
        .unwrap();
    assert_eq!(out.rows(), 5);
    assert_eq!(out.geometry_columns, ["geom"]);
    let g = out.schema.field_with_name("geom").unwrap();
    assert_eq!(
        g.metadata().get("ARROW:extension:name").map(String::as_str),
        Some("geoarrow.wkb")
    );

    let v = validate("SELECT * FROM ds_wards").unwrap();
    let out = pg::run(&db.pool, 5000, 3, v, &map("ds_wards", "wards"))
        .await
        .unwrap();
    assert!(out.overflow);
    assert_eq!(out.rows(), 3);

    // Bypassing the guard: the role and transaction still refuse.
    for sql in [
        "INSERT INTO geo_data.wards (name) VALUES ('x')",
        "DELETE FROM geo_data.wards",
        "CREATE TABLE geo_data.t (a int)",
        "SELECT * FROM datasets",
        "SELECT * FROM public.dataset_grants",
        "DROP TABLE geo_data.wards",
    ] {
        assert!(
            pg::probe(&db.pool, 5000, sql).await.is_err(),
            "should fail: {sql}"
        );
    }
    let still: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_data.wards")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(still, 5);
    db.drop().await;
}

#[tokio::test]
async fn pg_sleep_times_out() {
    let db = db().await;
    let t = std::time::Instant::now();
    match pg::probe(&db.pool, 300, "SELECT pg_sleep(30)").await {
        Err(QueryError::Timeout(300)) => {}
        other => panic!("expected timeout, got {other:?}"),
    }
    assert!(t.elapsed().as_secs() < 5);
    db.drop().await;
}
