mod common;
use std::io::Read;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::{Kind, NewDataset, Source};
use geo_server::sign;
use serde_json::json;

const SECRET: &[u8] = b"test-signing-secret";

fn testdata() -> String {
    let d =
        std::fs::canonicalize(format!("{}/../../../testdata", env!("CARGO_MANIFEST_DIR"))).unwrap();
    format!("{}/", d.display())
}

fn wards(id: &str, owner: &str) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind: Kind::Vector,
        source: Source::Pmtiles,
        name: "Nairobi wards".into(),
        location: format!("{}wards_sample.pmtiles", testdata()),
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": []}),
        provenance: json!({}),
        owner_host: owner.into(),
        expires_at: None,
        pinned: false,
        managed: false,
        row_count: Some(12),
        extent: Some(vec![36.65, -1.40, 36.95, -1.20]),
        stats: None,
        tiles_path: None,
    }
}

async fn setup() -> (TestDb, geo_server::app::Router) {
    let db = TestDb::new().await;
    geo_registry::insert(&db.pool, &wards("ds_a", "levdex"))
        .await
        .unwrap();
    geo_registry::insert(&db.pool, &wards("ds_b", "other"))
        .await
        .unwrap();
    let mut csv = wards("ds_csv", "levdex");
    csv.source = Source::Duckdb;
    geo_registry::insert(&db.pool, &csv).await.unwrap();
    // A managed upload: a DuckDB dataset of kind vector whose PMTiles were made at registration.
    let mut upload = wards("ds_upload", "levdex");
    upload.source = Source::Duckdb;
    upload.tiles_path = Some(format!("{}wards_sample.pmtiles", testdata()));
    geo_registry::insert(&db.pool, &upload).await.unwrap();
    let cfg = config_with(&[
        ("GEO_ALLOWED_SOURCE_PREFIXES", &testdata()),
        ("GEO_PUBLIC_URL", "http://geo.test"),
    ]);
    let app = router_with_pool(
        cfg,
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    (db, app)
}

const TILE: &str = "/v1/tiles/ds_a/8/154/128";

fn signed(id: &str, host: &str, exp: u64) -> String {
    let sig = sign::sign(SECRET, id, exp, host);
    format!("exp={exp}&host={host}&sig={sig}")
}

fn gunzip(b: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    flate2::read::GzDecoder::new(b)
        .read_to_end(&mut out)
        .unwrap();
    out
}

#[tokio::test]
async fn tilejson_is_valid_and_urls_are_signed() {
    let (db, app) = setup().await;
    let (res, body) = send(&app, get_with_token("/v1/tiles/ds_a.json", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let tj = json(&body);
    assert_eq!(tj["tilejson"], "3.0.0");
    assert_eq!(
        (tj["minzoom"].as_u64(), tj["maxzoom"].as_u64()),
        (Some(8), Some(12))
    );
    assert_eq!(tj["bounds"].as_array().unwrap().len(), 4);
    assert_eq!(tj["vector_layers"][0]["id"], "wards");
    let url = tj["tiles"][0].as_str().unwrap();
    assert!(
        url.starts_with("http://geo.test/v1/tiles/ds_a/{z}/{x}/{y}?exp="),
        "{url}"
    );
    assert!(url.contains("&host=levdex&sig="));

    // The URL works without a token.
    let path = url
        .strip_prefix("http://geo.test")
        .unwrap()
        .replace("{z}/{x}/{y}", "8/154/128");
    let (res, _) = send(&app, get(&path)).await;
    assert_eq!(res.status(), StatusCode::OK);

    // A signed request to TileJSON gets the same signature back, not a fresh one.
    let (res, body) = send(
        &app,
        get(&format!(
            "/v1/tiles/ds_a.json?{}",
            url.split_once('?').unwrap().1
        )),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(&body)["tiles"][0], url);
    db.drop_db().await;
}

#[tokio::test]
async fn tile_is_gzip_mvt_with_etag_and_304() {
    let (db, app) = setup().await;
    let (res, body) = send(&app, get_with_token(TILE, "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()["content-type"],
        "application/vnd.mapbox-vector-tile"
    );
    assert_eq!(res.headers()["content-encoding"], "gzip");
    assert!(
        res.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("max-age")
    );
    let etag = res.headers()["etag"].to_str().unwrap().to_string();
    let mvt = gunzip(&body);
    assert!(
        mvt.windows(5).any(|w| w == b"wards"),
        "layer name in the tile"
    );

    let req = Request::builder()
        .uri(TILE)
        .header("authorization", "Bearer tok-levdex")
        .header("if-none-match", &etag)
        .body(Body::empty())
        .unwrap();
    let (res, body) = send(&app, req).await;
    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(res.headers()["etag"], etag.as_str());
    assert!(body.is_empty());

    let (res, _) = send(&app, get_with_token("/v1/tiles/ds_a/3/4/3", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (res, body) = send(&app, get_with_token("/v1/tiles/ds_a/x/1/1", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "bad_request");
    db.drop_db().await;
}

#[tokio::test]
async fn permissions_and_unknown_datasets() {
    let (db, app) = setup().await;
    for path in [TILE, "/v1/tiles/ds_a.json"] {
        let (res, body) = send(&app, get_with_token(path, "tok-other")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path}");
        assert_error_shape(&body, "forbidden");
    }
    let (res, _) = send(
        &app,
        get_with_token("/v1/tiles/ds_nope/8/1/1", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let (res, _) = send(&app, get_with_token("/v1/tiles/ds_csv/8/1/1", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let (res, _) = send(&app, get(TILE)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    db.drop_db().await;
}

#[tokio::test]
async fn a_managed_vector_upload_is_served_from_its_registration_tiles() {
    let (db, app) = setup().await;
    let (res, body) = send(
        &app,
        get_with_token("/v1/tiles/ds_upload.json", "tok-levdex"),
    )
    .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let (res, _) = send(
        &app,
        get_with_token("/v1/tiles/ds_upload/8/154/128", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-encoding"], "gzip");
    db.drop_db().await;
}

#[tokio::test]
async fn bad_signatures_are_401_and_signed_host_is_checked() {
    let (db, app) = setup().await;
    let future = sign::now() + 600;
    let ok = signed("ds_a", "levdex", future);
    let (res, _) = send(&app, get(&format!("{TILE}?{ok}"))).await;
    assert_eq!(res.status(), StatusCode::OK);

    let cases = [
        ("expired", signed("ds_a", "levdex", sign::now() - 5)),
        ("other dataset", signed("ds_b", "levdex", future)),
        (
            "tampered expiry",
            ok.replace(&format!("exp={future}"), &format!("exp={}", future + 1)),
        ),
        ("tampered host", ok.replace("host=levdex", "host=other")),
        ("unknown host", signed("ds_a", "nobody", future)),
        ("no signature", format!("exp={future}&host=levdex")),
        ("bad hex", format!("exp={future}&host=levdex&sig=zz")),
    ];
    for (what, q) in cases {
        let (res, body) = send(&app, get(&format!("{TILE}?{q}"))).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{what}");
        assert_error_shape(&body, "unauthorized");
    }
    // A valid signature for a host that may not read the dataset is 403.
    let (res, _) = send(
        &app,
        get(&format!("{TILE}?{}", signed("ds_a", "other", future))),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // A wrong bearer is not rescued by a valid signature.
    let req = Request::builder()
        .uri(format!("{TILE}?{ok}"))
        .header("authorization", "Bearer wrong")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, req).await.0.status(), StatusCode::UNAUTHORIZED);
    // The bearer still works on its own.
    assert_eq!(
        send(&app, get_with_token(TILE, "tok-levdex"))
            .await
            .0
            .status(),
        StatusCode::OK
    );
    db.drop_db().await;
}

#[tokio::test]
async fn signature_opens_only_tile_paths() {
    let (db, app) = setup().await;
    let future = sign::now() + 600;
    let q = signed("ds_a", "levdex", future);
    for path in [
        "/v1/datasets/ds_a",
        "/v1/datasets",
        "/v1/version",
        "/v1/datasets/ds_a/brief",
        "/v1/tiles",
        "/v1/tiles/",
        "/v1/tiles/ds_a",
    ] {
        let (res, _) = send(&app, get(&format!("{path}?{q}"))).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    db.drop_db().await;
}

#[tokio::test]
async fn postgis_table_tiles() {
    let (db, app) = setup().await;
    sqlx::query(
        "CREATE TABLE public.wards_live (id int, ward_name text, geom geometry(Polygon, 4326))",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO public.wards_live VALUES (1, 'Live ward', ST_MakeEnvelope(36.7, -1.35, 36.8, -1.25, 4326))",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let mut pg = wards("ds_pg", "levdex");
    pg.source = Source::Postgis;
    pg.location = "public.wards_live".into();
    geo_registry::insert(&db.pool, &pg).await.unwrap();
    let mut evil = wards("ds_evil", "levdex");
    evil.source = Source::Postgis;
    evil.location = "public.datasets".into(); // no geometry column registered
    geo_registry::insert(&db.pool, &evil).await.unwrap();
    let mut evil2 = wards("ds_evil2", "levdex");
    evil2.source = Source::Postgis;
    evil2.location = "public.wards_live; DROP TABLE datasets".into();
    geo_registry::insert(&db.pool, &evil2).await.unwrap();

    let (res, body) = send(&app, get_with_token("/v1/tiles/ds_pg.json", "tok-levdex")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let tj = json(&body);
    assert_eq!(tj["vector_layers"][0]["id"], "wards_live");
    assert_eq!(tj["vector_layers"][0]["fields"]["ward_name"], "String");

    let (res, body) = send(
        &app,
        get_with_token("/v1/tiles/ds_pg/8/154/128", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-encoding"], "gzip");
    let mvt = gunzip(&body);
    assert!(mvt.windows(10).any(|w| w == b"wards_live"));
    assert!(mvt.windows(9).any(|w| w == b"Live ward"));
    let (res, _) = send(
        &app,
        get_with_token("/v1/tiles/ds_pg/8/10/10", "tok-levdex"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    for id in ["ds_evil", "ds_evil2"] {
        let (res, _) = send(
            &app,
            get_with_token(&format!("/v1/tiles/{id}/8/154/128"), "tok-levdex"),
        )
        .await;
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR, "{id}");
    }
    sqlx::query("SELECT 1 FROM public.datasets")
        .execute(&db.pool)
        .await
        .unwrap();
    db.drop_db().await;
}
