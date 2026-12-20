use std::collections::HashMap;

mod common;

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
    fn url(&self) -> String {
        let (base, _) = self.admin_url.rsplit_once('/').unwrap();
        format!("{base}/{}", self.name)
    }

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

/// The cost guard on PostGIS: a cross join over the limit is refused by the planner's estimate
/// (`EXPLAIN`, nothing runs), and an ordinary query passes.
#[tokio::test]
async fn estimate_guard_refuses_cross_joins_and_passes_ordinary_queries() {
    let db = db().await;
    sqlx::query("CREATE TABLE geo_data.wards (name text, pop int, geom geometry(Point, 4326))")
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO geo_data.wards SELECT 'w' || g, g, ST_SetSRID(ST_MakePoint(36 + g, -1), 4326) FROM generate_series(1, 200) g")
        .execute(&db.pool).await.unwrap();
    sqlx::query("ANALYZE geo_data.wards")
        .execute(&db.pool)
        .await
        .unwrap();

    let v = validate("SELECT a.name FROM ds_wards a CROSS JOIN ds_wards b").unwrap();
    let started = std::time::Instant::now();
    let r = pg::run(
        &db.pool,
        5000,
        100,
        10,
        v,
        &map("ds_wards", "wards"),
        pg::Role::GeoQueryRo,
    )
    .await;
    match r {
        Err(QueryError::EstimateTooLarge(10)) => {}
        other => panic!("expected the estimate guard, got {other:?}"),
    }
    assert!(started.elapsed().as_secs() < 5);

    let v = validate("SELECT name FROM ds_wards WHERE pop < 5").unwrap();
    let out = pg::run(
        &db.pool,
        5000,
        100,
        10_000_000,
        v,
        &map("ds_wards", "wards"),
        pg::Role::GeoQueryRo,
    )
    .await
    .unwrap();
    assert_eq!(out.rows(), 4);
    db.drop().await;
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
    let out = pg::run(
        &db.pool,
        5000,
        100,
        u64::MAX,
        v,
        &map("ds_wards", "wards"),
        pg::Role::GeoQueryRo,
    )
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
    let out = pg::run(
        &db.pool,
        5000,
        3,
        u64::MAX,
        v,
        &map("ds_wards", "wards"),
        pg::Role::GeoQueryRo,
    )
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
            pg::probe(&db.pool, 5000, sql, pg::Role::GeoQueryRo)
                .await
                .is_err(),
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

#[test]
fn table_location_parsing() {
    assert_eq!(
        pg::parse_table("public.live_wards").unwrap(),
        ("public".to_string(), "live_wards".to_string())
    );
    assert_eq!(
        pg::parse_table("Survey.Wards_2022").unwrap().1,
        "Wards_2022"
    );
    for bad in [
        "public",
        "public.",
        "pg_catalog.pg_class",
        "information_schema.tables",
        "public.x; drop table y",
        "public.\"x\"",
        "public.1abc",
        "",
    ] {
        assert!(pg::parse_table(bad).is_err(), "{bad}");
    }
}

/// Connects as a non-superuser LOGIN role. The role layer, the READ ONLY transaction and the guard
/// are three separate limits; each test below bypasses the other two and expects the one it names.
async fn login_pool(db: &Db, grants: &str) -> (PgPool, String) {
    let role = format!(
        "geo_pg_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    let pw = uuid::Uuid::new_v4().simple().to_string();
    common::exec(
        &db.pool,
        &format!("CREATE ROLE {role} LOGIN PASSWORD '{pw}' NOSUPERUSER NOCREATEDB NOCREATEROLE"),
    )
    .await;
    common::exec(&db.pool, &format!("GRANT USAGE ON SCHEMA public TO {role}")).await;
    let url = common::role_url(&db.url(), &role, &pw);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .unwrap();
    if !grants.is_empty() {
        common::exec(
            &db.pool,
            &format!("GRANT {grants} ON public.ro_t TO {role}"),
        )
        .await;
    }
    (pool, role)
}

/// Role layer alone (no READ ONLY transaction, no guard): a SELECT-only login role cannot write.
#[tokio::test]
async fn role_layer_alone_refuses_writes_and_drops() {
    let db = db().await;
    common::exec(&db.pool, "CREATE TABLE public.ro_t (a int)").await;
    common::exec(&db.pool, "INSERT INTO public.ro_t VALUES (1)").await;
    let (login, _role) = login_pool(&db, "SELECT").await;

    pg::probe_role_only(&login, 5000, "SELECT count(*) FROM public.ro_t")
        .await
        .expect("the role can read");
    for sql in [
        "INSERT INTO public.ro_t VALUES (2)",
        "UPDATE public.ro_t SET a = 3",
        "DELETE FROM public.ro_t",
        "DROP TABLE public.ro_t",
        "CREATE TABLE public.t2 (a int)",
    ] {
        match pg::probe_role_only(&login, 5000, sql).await {
            Err(QueryError::Rejected(m)) => {
                assert_eq!(m, "Permission denied for this query.", "{sql}")
            }
            other => panic!("expected the role to refuse {sql:?}, got {other:?}"),
        }
    }
    login.close().await;
    db.drop().await;
}

/// Transaction layer alone (no guard, no SET ROLE): the login role owns a throwaway table and can
/// write it, so only READ ONLY stops the writes.
#[tokio::test]
async fn read_only_transaction_alone_refuses_writes_and_drops() {
    let db = db().await;
    let (login, role) = login_pool(&db, "").await;
    common::exec(&db.pool, "CREATE TABLE public.rw_t (a int)").await;
    common::exec(
        &db.pool,
        &format!("ALTER TABLE public.rw_t OWNER TO {role}"),
    )
    .await;

    for sql in [
        "INSERT INTO public.rw_t VALUES (1)",
        "DROP TABLE public.rw_t",
    ] {
        match pg::probe(&login, 5000, sql, pg::Role::Login).await {
            Err(QueryError::Rejected(m)) => {
                assert_eq!(m, "Only read-only queries are allowed.", "{sql}")
            }
            other => panic!("expected READ ONLY to refuse {sql:?}, got {other:?}"),
        }
    }
    // Control: without the transaction the same role can write, so the refusal above is the transaction's.
    pg::probe_role_only(&login, 5000, "INSERT INTO public.rw_t VALUES (1)")
        .await
        .expect("the role can write without READ ONLY");
    login.close().await;
    db.drop().await;
}

#[tokio::test]
async fn pg_sleep_times_out() {
    let db = db().await;
    let t = std::time::Instant::now();
    match pg::probe(&db.pool, 300, "SELECT pg_sleep(30)", pg::Role::GeoQueryRo).await {
        Err(QueryError::Timeout(300)) => {}
        other => panic!("expected timeout, got {other:?}"),
    }
    assert!(t.elapsed().as_secs() < 5);
    db.drop().await;
}
