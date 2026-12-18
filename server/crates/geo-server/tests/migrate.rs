//! Runs against the run's PostGIS in a throwaway database; never touches the `geo` schema.

use geo_server::db;
use sqlx::{Connection, PgConnection, postgres::PgPoolOptions};

fn swap_database(url: &str, name: &str) -> String {
    let (base, _) = url.rsplit_once('/').expect("database url has a path");
    format!("{base}/{name}")
}

#[tokio::test]
async fn migrate_is_idempotent_and_enables_postgis() {
    let admin_url = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
    let name = format!("geo_test_{}", uuid::Uuid::new_v4().simple());
    let mut admin = PgConnection::connect(&admin_url).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&mut admin)
        .await
        .unwrap();

    let result = async {
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect(&swap_database(&admin_url, &name))
            .await
            .unwrap();
        db::migrate(&pool).await.unwrap();
        db::migrate(&pool).await.unwrap();
        let version: String = sqlx::query_scalar("SELECT postgis_version()")
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        version
    }
    .await;

    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&mut admin)
        .await
        .unwrap();
    assert!(!result.is_empty());
}

#[tokio::test]
async fn live_source_columns_exist_and_are_nullable() {
    let admin_url = std::env::var("GEO_DATABASE_URL").expect("GEO_DATABASE_URL is set");
    let name = format!("geo_test_{}", uuid::Uuid::new_v4().simple());
    let mut admin = PgConnection::connect(&admin_url).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&mut admin)
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&swap_database(&admin_url, &name))
        .await
        .unwrap();
    db::migrate(&pool).await.unwrap();
    let cols: Vec<(String, String)> = sqlx::query_as(
        "SELECT column_name::text, is_nullable::text FROM information_schema.columns \
         WHERE table_name = 'datasets' AND column_name IN ('connection', 'max_age') ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    pool.close().await;
    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&mut admin)
        .await
        .unwrap();
    assert_eq!(
        cols,
        vec![
            ("connection".to_string(), "YES".to_string()),
            ("max_age".to_string(), "YES".to_string()),
        ]
    );
}
