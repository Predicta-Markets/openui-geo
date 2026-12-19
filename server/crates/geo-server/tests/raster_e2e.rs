//! End to end: geo-server in process, a real TiTiler sidecar on 127.0.0.1:8081, the fixture COG.
//!
//! Ignored by default because it needs the sidecar running. QA runs it with the sidecar started
//! from `server/raster` (`uv run python -m geo_raster`) with `GEO_RASTER_ALLOWED_PREFIXES` set to
//! the canonical path of `testdata/`, then `cargo test --test raster_e2e -- --ignored`.
mod common;

use std::path::PathBuf;

use axum::http::StatusCode;
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use serde_json::json;

const SIDECAR: &str = "http://127.0.0.1:8081";
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn fixture() -> PathBuf {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../testdata/rainfall_sample.tif");
    std::fs::canonicalize(&path).expect("testdata/rainfall_sample.tif exists")
}

/// The tile at `zoom` that contains a lon/lat point (slippy map arithmetic).
fn tile_for(lon: f64, lat: f64, zoom: u32) -> (u32, u32) {
    let n = f64::from(1u32 << zoom);
    let x = ((lon + 180.0) / 360.0 * n).floor();
    let lat_rad = lat.to_radians();
    let y = ((1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / std::f64::consts::PI) / 2.0 * n)
        .floor();
    (x as u32, y as u32)
}

#[tokio::test]
#[ignore = "needs the TiTiler sidecar on 127.0.0.1:8081 with GEO_RASTER_ALLOWED_PREFIXES=testdata; QA runs it with -- --ignored"]
async fn fixture_renders_through_geo_server() {
    let db = TestDb::new().await;
    let location = fixture().to_string_lossy().into_owned();
    let id = "ds_e2e_rainfall";
    geo_registry::insert(
        &db.pool,
        &NewDataset {
            id: id.into(),
            kind: Kind::Raster,
            source: Source::Titiler,
            name: "Rainfall sample".into(),
            location,
            tiles_path: None,
            geometry_ref: None,
            crs_source: Some("EPSG:4326".into()),
            schema: json!({}),
            provenance: json!({}),
            owner_host: "levdex".into(),
            expires_at: None,
            pinned: false,
            managed: false,
            row_count: None,
            extent: None,
            stats: None,
        },
    )
    .await
    .unwrap();
    let app = router_with_pool(
        config_with(&[
            ("GEO_RASTER_URL", SIDECAR),
            ("GEO_PUBLIC_URL", "http://localhost:8080"),
        ]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );

    let (res, body) = send(
        &app,
        get_with_token(&format!("/v1/tiles/{id}.json"), "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let tilejson = json(&body);
    let minzoom = tilejson["minzoom"].as_u64().expect("minzoom") as u32;
    let center = tilejson["center"].as_array().expect("center");
    let (lon, lat) = (center[0].as_f64().unwrap(), center[1].as_f64().unwrap());
    let (x, y) = tile_for(lon, lat, minzoom);

    let (res, body) = send(
        &app,
        get_with_token(
            &format!("/v1/tiles/{id}/{minzoom}/{x}/{y}?colormap=blues&rescale=0,100"),
            "tok-levdex",
        ),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(res.headers()["content-type"], "image/png");
    assert!(body.starts_with(PNG_SIGNATURE), "not a PNG");
    db.drop_db().await;
}
