mod common;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use geo_registry::boundary::{self, BoundarySpec, NewBoundary};
use geo_registry::boundary_fetch::FetchConfig;
use geo_registry::boundary_ingest::{self, IngestConfig, IngestSpec};
use geo_registry::boundary_register::{
    Input, Outcome, RegisterConfig, backfill_all, backfill_geometry, register, tiles_key,
    zones_location,
};
use geo_registry::{Dataset, FileStore, Kind, NewDataset, RegistryError, S3FileStore, Source};
use object_store::ObjectStore;
use object_store::path::Path as ObjectPath;
use serde_json::{Value, json};

const MIB: u64 = 1024 * 1024;

/// A directory of this test's own, so geometry copies never collide between tests.
fn geometry_dir(_db: &TestDb) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("geo-geometry-{}", common::unique()))
}

fn reg_config(db: &TestDb, timeout: Duration) -> RegisterConfig {
    RegisterConfig {
        ingest: IngestConfig {
            database_url: db.url.clone(),
            ogr2ogr: "ogr2ogr".into(),
            timeout,
        },
        fetch: FetchConfig {
            allowed_prefixes: vec!["s3://openui-geo/".into(), "http://rustfs:9000/".into()],
            // rustfs resolves to a private address in compose, so it is listed as a private source.
            allow_private: geo_net::PrivateSources::parse(["rustfs:9000"]).unwrap(),
            s3: Some(s3_settings()),
            max_bytes: 256 * MIB,
            timeout: Duration::from_secs(60),
        },
        geometry_dir: geometry_dir(db),
    }
}

fn boundary(
    id: &str,
    level: &str,
    code: &str,
    name: Option<&str>,
    parent: Option<(&str, &str)>,
) -> NewBoundary {
    NewBoundary {
        dataset: NewDataset {
            kind: Kind::Boundary,
            source: Source::Pmtiles,
            location: String::new(),
            managed: true,
            ..new_dataset(id, Kind::Boundary, "levdex")
        },
        spec: BoundarySpec {
            code_field: code.into(),
            code_system: "pcode".into(),
            level: level.into(),
            parent: parent.map(|(p, _)| p.to_string()),
            parent_code_field: parent.map(|(_, f)| f.to_string()),
            vintage: "2022".into(),
            name_field: name.map(str::to_string),
            unit_label: Some("ward".into()),
            source_name: "Test survey".into(),
            licence: "CC-BY-4.0".into(),
            min_zoom: Some(8),
            max_zoom: Some(12),
            repaired_count: 0,
            geometry_location: None,
        },
    }
}

fn ingest_spec(code: &str) -> IngestSpec {
    IngestSpec {
        code_field: code.into(),
        name_field: None,
        parent: None,
        min_zoom: 8,
        max_zoom: 12,
    }
}

async fn scratch_tables(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables WHERE table_schema = 'bnd_scratch'",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// One feature: code, name, parent code and the ring of its polygon.
type Feature<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Vec<[f64; 2]>);

/// A GeoJSON file with the fixture's field names. `ring` is the polygon of each feature.
fn write_geojson(dir: &Path, features: Vec<Feature<'_>>, crs: Option<&str>) -> PathBuf {
    let mut doc = json!({
        "type": "FeatureCollection",
        "features": features.into_iter().map(|(code, name, parent, ring)| json!({
            "type": "Feature",
            "properties": {"pcode": code, "ward_name": name, "parent_pcode": parent},
            "geometry": {"type": "Polygon", "coordinates": [ring]},
        })).collect::<Vec<Value>>(),
    });
    if let Some(name) = crs {
        doc["crs"] = json!({"type": "name", "properties": {"name": name}});
    }
    let path = dir.join("upload.geojson");
    std::fs::write(&path, doc.to_string()).unwrap();
    path
}

fn square(x: f64, y: f64) -> Vec<[f64; 2]> {
    vec![
        [x, y],
        [x + 0.1, y],
        [x + 0.1, y + 0.1],
        [x, y + 0.1],
        [x, y],
    ]
}

#[tokio::test]
async fn register_two_level_hierarchy_from_files() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let ward = format!("bnd_ke_{u}_adm3_2022");
    let work = tempfile::tempdir().unwrap();

    let c = register(
        &db.pool,
        &store,
        &cfg,
        boundary(&county, "adm2", "pcode", Some("county_name"), None),
        Input::File(testdata("nairobi_counties_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap();
    assert_eq!(c.dataset.row_count, Some(2));
    let prefix = format!("s3://openui-geo/boundaries/{county}-");
    assert!(
        c.dataset.location.starts_with(&prefix) && c.dataset.location.ends_with(".pmtiles"),
        "{}",
        c.dataset.location
    );
    assert_eq!(c.dataset.crs_source, None, "the fixture declares no CRS");
    let extent = c.dataset.extent.clone().expect("extent");
    assert!(
        (extent[0] - 36.65).abs() < 1e-6 && (extent[3] + 1.1999).abs() < 1e-3,
        "{extent:?}"
    );

    let w = register(
        &db.pool,
        &store,
        &cfg,
        boundary(
            &ward,
            "adm3",
            "pcode",
            Some("ward_name"),
            Some((&county, "parent_pcode")),
        ),
        Input::File(testdata("nairobi_wards_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap();
    assert_eq!(w.dataset.row_count, Some(12));
    assert_eq!(w.spec.parent.as_deref(), Some(county.as_str()));
    assert_eq!(boundary::codes_of(&db.pool, &ward).await.unwrap().len(), 12);
    assert_eq!(
        scratch_tables(&db.pool).await,
        0,
        "scratch tables are dropped"
    );

    for location in [&c.dataset.location, &w.dataset.location] {
        store.remove_location(location).await.unwrap();
    }
    db.drop().await;
}

#[tokio::test]
async fn uploaded_tiles_are_read_back_with_the_name_attribute() {
    let db = TestDb::new().await;
    let settings = s3_settings();
    let store = S3FileStore::new(settings.clone()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    let work = tempfile::tempdir().unwrap();
    let b = register(
        &db.pool,
        &store,
        &cfg,
        boundary(&id, "adm3", "pcode", Some("ward_name"), None),
        Input::File(testdata("nairobi_wards_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap();

    let (_, key) = geo_registry::s3::split_s3_url(&b.dataset.location).unwrap();
    let client = geo_registry::s3::client(&settings, "openui-geo").unwrap();
    let bytes = client
        .get(&ObjectPath::from(key))
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let read_back = work.path().join("read-back.pmtiles");
    std::fs::write(&read_back, &bytes).unwrap();
    let out = std::process::Command::new("ogrinfo")
        .args(["-al", "-limit", "1"])
        .arg(&read_back)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(text.contains("ward_name"), "{text}");
    assert!(text.contains("Sample ward"), "{text}");
    assert!(
        !text.contains("parent_pcode"),
        "only code and name are tiled: {text}"
    );
    client.delete(&ObjectPath::from(key)).await.unwrap();
    db.drop().await;
}

#[tokio::test]
async fn duplicate_codes_are_named_and_leave_no_scratch_table() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    let file = write_geojson(
        dir.path(),
        vec![
            ("KE047001", Some("A"), None, square(36.7, -1.3)),
            ("KE047002", Some("B"), None, square(36.8, -1.3)),
            ("KE047001", Some("C"), None, square(36.9, -1.3)),
        ],
        None,
    );
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;
    let err = boundary_ingest::ingest(&db.pool, &cfg, &file, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap_err();
    let RegistryError::Invalid(m) = err else {
        panic!("expected Invalid, got {err:?}")
    };
    assert!(m.contains("KE047001") && m.contains("repeats"), "{m}");
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

#[tokio::test]
async fn unresolved_parent_codes_are_named_at_ingest() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let u = unique();
    let county = format!("bnd_ke_{u}_adm2_2022");
    let work = tempfile::tempdir().unwrap();
    let c = register(
        &db.pool,
        &store,
        &cfg,
        boundary(&county, "adm2", "pcode", None, None),
        Input::File(testdata("nairobi_counties_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap();
    let file = write_geojson(
        work.path(),
        vec![("KE047001", None, Some("KE047Z"), square(36.7, -1.3))],
        None,
    );
    let spec = IngestSpec {
        parent: Some((county.clone(), "parent_pcode".into())),
        ..ingest_spec("pcode")
    };
    let err = boundary_ingest::ingest(&db.pool, &cfg.ingest, &file, &spec, work.path())
        .await
        .unwrap_err();
    let RegistryError::Invalid(m) = err else {
        panic!("expected Invalid, got {err:?}")
    };
    assert!(m.contains("KE047Z") && m.contains("do not resolve"), "{m}");
    store.remove_location(&c.dataset.location).await.unwrap();
    db.drop().await;
}

#[tokio::test]
async fn bow_tie_polygon_is_repaired_and_counted() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    // A self-intersecting ring, and one valid square.
    let bow_tie = vec![
        [36.7, -1.3],
        [36.8, -1.2],
        [36.8, -1.3],
        [36.7, -1.2],
        [36.7, -1.3],
    ];
    let file = write_geojson(
        dir.path(),
        vec![
            ("KE047001", None, None, bow_tie),
            ("KE047002", None, None, square(36.9, -1.3)),
        ],
        None,
    );
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;
    let got = boundary_ingest::ingest(&db.pool, &cfg, &file, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap();
    assert_eq!(got.repaired_count, 1);
    assert_eq!(got.feature_count, 2);
    assert_eq!(got.codes.len(), 2);
    assert!(got.tiles.exists());
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

#[tokio::test]
async fn hostile_field_name_is_refused_before_any_query_runs() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    let file = write_geojson(
        dir.path(),
        vec![("KE047001", None, None, square(36.7, -1.3))],
        None,
    );
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;
    let hostile = r#"pcode"; drop table datasets; --"#;
    let err = boundary_ingest::ingest(&db.pool, &cfg, &file, &ingest_spec(hostile), dir.path())
        .await
        .unwrap_err();
    let RegistryError::Invalid(m) = err else {
        panic!("expected Invalid, got {err:?}")
    };
    assert!(m.contains("is not a column of the file"), "{m}");
    // The registry table is still there, and the scratch table was dropped.
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM datasets")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

#[tokio::test]
async fn projected_files_are_moved_to_wgs84_and_non_polygon_files_are_refused() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;

    // Web Mercator metres: the geometry is moved to WGS 84 and the CRS is kept as metadata.
    let metres = write_geojson(
        dir.path(),
        vec![(
            "KE047001",
            None,
            None,
            vec![
                [4_000_000.0, 0.0],
                [4_000_100.0, 0.0],
                [4_000_100.0, 100.0],
                [4_000_000.0, 0.0],
            ],
        )],
        Some("urn:ogc:def:crs:EPSG::3857"),
    );
    let out = boundary_ingest::ingest(&db.pool, &cfg, &metres, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap();
    assert_eq!(out.crs_source.as_deref(), Some("EPSG:3857"));
    let extent = out.extent.expect("an extent");
    assert!((extent[0] - 35.93).abs() < 0.01, "{extent:?}");
    assert!(extent[1].abs() < 0.01, "{extent:?}");
    assert_eq!(scratch_tables(&db.pool).await, 0);

    let points = dir.path().join("points.geojson");
    std::fs::write(
        &points,
        json!({"type": "FeatureCollection", "features": [{"type": "Feature", "properties": {"pcode": "KE047001"}, "geometry": {"type": "Point", "coordinates": [36.7, -1.3]}}]}).to_string(),
    )
    .unwrap();
    let err = boundary_ingest::ingest(&db.pool, &cfg, &points, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap_err();
    let RegistryError::Invalid(m) = err else {
        panic!("expected Invalid, got {err:?}")
    };
    assert!(m.contains("must be polygons"), "{m}");
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

#[tokio::test]
async fn a_zipped_shapefile_in_utm_is_read_and_moved_to_wgs84() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;
    // Three parcels in UTM 37S (EPSG:32737), as a zip of .shp, .shx, .dbf and .prj.
    let file = dir.path().join("parcels.zip");
    std::fs::copy(testdata("parcels_utm37s.zip"), &file).unwrap();
    let out = boundary_ingest::ingest(&db.pool, &cfg, &file, &ingest_spec("parcel_id"), dir.path())
        .await
        .unwrap();
    assert_eq!(out.feature_count, 3);
    assert_eq!(out.crs_source.as_deref(), Some("EPSG:32737"));
    let extent = out.extent.expect("an extent");
    // Dar es Salaam: longitude about 39.2, latitude about -6.8 (UTM metres would be far larger).
    assert!(extent[0] > 39.0 && extent[2] < 39.5, "{extent:?}");
    assert!(extent[1] > -7.0 && extent[3] < -6.5, "{extent:?}");
    assert!(out.columns.iter().any(|(c, _)| c == "area_name"));
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

#[tokio::test]
async fn a_kml_file_is_read() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;
    let file = dir.path().join("wards.kml");
    std::fs::write(
        &file,
        r##"<?xml version="1.0" encoding="UTF-8"?>
<kml xmlns="http://www.opengis.net/kml/2.2"><Document><Schema name="wards" id="wards">
<SimpleField name="pcode" type="string"/></Schema><Folder><name>wards</name>
<Placemark><name>Kilimani</name><ExtendedData><SchemaData schemaUrl="#wards">
<SimpleData name="pcode">KE047001</SimpleData></SchemaData></ExtendedData>
<Polygon><outerBoundaryIs><LinearRing><coordinates>36.7,-1.3 36.8,-1.3 36.8,-1.2 36.7,-1.3</coordinates></LinearRing></outerBoundaryIs></Polygon>
</Placemark></Folder></Document></kml>"##,
    )
    .unwrap();
    let out = boundary_ingest::ingest(&db.pool, &cfg, &file, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap();
    assert_eq!(out.feature_count, 1);
    assert_eq!(out.codes[0].code, "KE047001");
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

/// An OGR VRT that, if GDAL opened it, would run its own SQL on the server's database with the
/// server's credentials. The SQL bumps a sequence, so the test can tell whether it ran.
fn hostile_vrt(db: &TestDb) -> String {
    let url = reqwest::Url::parse(&db.url).unwrap();
    let dsn = format!(
        "PG:host={} port={} dbname={} user={}",
        url.host_str().unwrap(),
        url.port().unwrap_or(5432),
        url.path().trim_start_matches('/'),
        url.username()
    );
    format!(
        r#"<OGRVRTDataSource><OGRVRTLayer name="leak"><SrcDataSource>{dsn}</SrcDataSource><SrcSQL>SELECT nextval('vrt_marker')::text AS pcode, ST_GeomFromText('POLYGON((0 0,1 0,1 1,0 1,0 0))', 4326) AS geom</SrcSQL></OGRVRTLayer></OGRVRTDataSource>"#
    )
}

#[tokio::test]
async fn an_uploaded_vrt_that_queries_postgis_is_refused_and_runs_no_sql() {
    let db = TestDb::new().await;
    sqlx::query("CREATE SEQUENCE vrt_marker")
        .execute(&db.pool)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300)).ingest;
    let vrt = hostile_vrt(&db);

    // Saved with no extension (an upload whose name is not a known format): refused unopened.
    let bare = dir.path().join("upload");
    std::fs::write(&bare, &vrt).unwrap();
    let err = boundary_ingest::ingest(&db.pool, &cfg, &bare, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap_err();
    let RegistryError::Invalid(m) = err else {
        panic!("expected Invalid, got {err:?}")
    };
    assert!(m.contains("boundary files must be"), "{m}");

    // Named as GeoJSON: GDAL reads it as GeoJSON only, and it is not valid GeoJSON.
    for name in [
        "upload.geojson",
        "upload.gpkg",
        "upload.fgb",
        "upload.parquet",
    ] {
        let disguised = dir.path().join(name);
        std::fs::write(&disguised, &vrt).unwrap();
        let err = boundary_ingest::ingest(
            &db.pool,
            &cfg,
            &disguised,
            &ingest_spec("pcode"),
            dir.path(),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, RegistryError::Invalid(_)), "{name}: {err:?}");
    }

    // The VRT's SQL never ran: the sequence was never advanced.
    let called: bool = sqlx::query_scalar("SELECT is_called FROM vrt_marker")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(!called, "GDAL ran the VRT's SQL");
    assert_eq!(scratch_tables(&db.pool).await, 0);
    db.drop().await;
}

#[tokio::test]
async fn a_slow_gdal_run_is_stopped_at_the_timeout() {
    let db = TestDb::new().await;
    let dir = tempfile::tempdir().unwrap();
    let file = write_geojson(
        dir.path(),
        vec![("KE047001", None, None, square(36.7, -1.3))],
        None,
    );
    // A stand-in for ogr2ogr that never finishes.
    let fake = dir.path().join("fake-ogr2ogr");
    std::fs::write(&fake, "#!/bin/sh\nexec sleep 60\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = IngestConfig {
        database_url: db.url.clone(),
        ogr2ogr: fake.to_string_lossy().into_owned(),
        timeout: Duration::from_secs(1),
    };
    let started = std::time::Instant::now();
    let err = boundary_ingest::ingest(&db.pool, &cfg, &file, &ingest_spec("pcode"), dir.path())
        .await
        .unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "the run was not stopped"
    );
    let RegistryError::Unavailable(m) = err else {
        panic!("expected Unavailable, got {err:?}")
    };
    assert!(m.contains("took longer than 1 seconds"), "{m}");
    db.drop().await;
}

/// A store that lets the upload happen, then makes the record commit fail with a clash: between
/// this attempt's upload and its commit, a competing registration of the same ID uploads its own
/// tiles and commits a record that points at them.
struct Clash {
    inner: Arc<S3FileStore>,
    pool: sqlx::PgPool,
    id: String,
    /// Locations written: the losing attempt's, then the winner's.
    loser: std::sync::Mutex<Option<String>>,
    winner: std::sync::Mutex<Option<String>>,
}

#[async_trait::async_trait]
impl FileStore for Clash {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.inner.remove(d).await
    }
    async fn put(&self, key: &str, path: &Path) -> Result<String, RegistryError> {
        // The zones file is uploaded after the tiles; only the tiles upload is the clash.
        if key.ends_with(".zones.parquet") {
            return self.inner.put(key, path).await;
        }
        let location = self.inner.put(key, path).await?;
        *self.loser.lock().unwrap() = Some(location.clone());
        // The winner uploads under a key of its own and commits first.
        let winner = self.inner.put(&tiles_key(&self.id), path).await?;
        geo_registry::insert(
            &self.pool,
            &NewDataset {
                source: Source::Pmtiles,
                location: winner.clone(),
                managed: true,
                ..new_dataset(&self.id, Kind::Boundary, "levdex")
            },
        )
        .await?;
        *self.winner.lock().unwrap() = Some(winner);
        Ok(location)
    }
    async fn remove_location(&self, location: &str) -> Result<(), RegistryError> {
        self.inner.remove_location(location).await
    }
}

#[tokio::test]
async fn failed_commit_removes_only_its_own_tiles() {
    let db = TestDb::new().await;
    let settings = s3_settings();
    let inner = Arc::new(S3FileStore::new(settings.clone()).unwrap());
    let id = format!("bnd_ke_{}_adm2_2022", unique());
    let store = Clash {
        inner: inner.clone(),
        pool: db.pool.clone(),
        id: id.clone(),
        loser: Default::default(),
        winner: Default::default(),
    };
    let cfg = reg_config(&db, Duration::from_secs(300));
    let work = tempfile::tempdir().unwrap();
    let err = register(
        &db.pool,
        &store,
        &cfg,
        boundary(&id, "adm2", "pcode", None, None),
        Input::File(testdata("nairobi_counties_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, RegistryError::Conflict(_)), "{err:?}");

    let loser = store.loser.lock().unwrap().clone().expect("loser uploaded");
    let winner = store
        .winner
        .lock()
        .unwrap()
        .clone()
        .expect("winner uploaded");
    assert_ne!(loser, winner, "each attempt writes its own object");
    let client = geo_registry::s3::client(&settings, "openui-geo").unwrap();
    let head = |location: &str| {
        let (_, key) = geo_registry::s3::split_s3_url(location).unwrap();
        let path = ObjectPath::from(key);
        let client = client.clone();
        async move { client.head(&path).await }
    };
    assert!(
        matches!(
            head(&loser).await,
            Err(object_store::Error::NotFound { .. })
        ),
        "the failed attempt's object must be removed"
    );
    // The loser's zones file goes with its tiles; the winner's objects are untouched.
    let loser_zones = geo_registry::boundary_register::zones_location(&loser).unwrap();
    assert!(
        matches!(
            head(&loser_zones).await,
            Err(object_store::Error::NotFound { .. })
        ),
        "the failed attempt's zones file must be removed"
    );
    assert!(
        head(&winner).await.is_ok(),
        "the committed record's object must survive the loser's cleanup"
    );
    let stored = geo_registry::get(&db.pool, &id).await.unwrap().unwrap();
    assert_eq!(stored.location, winner);
    inner.remove_location(&winner).await.unwrap();
    db.drop().await;
}

#[tokio::test]
async fn sweep_drops_stale_scratch_tables_and_keeps_fresh_ones() {
    let db = TestDb::new().await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let stale = format!("t{}_{}", now - 7200, unique_hex());
    let fresh = format!("t{}_{}", now, unique_hex());
    for t in [&stale, &fresh] {
        sqlx::query(&format!("CREATE TABLE bnd_scratch.\"{t}\" (x int)"))
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let dropped = boundary_ingest::sweep_scratch(&db.pool).await.unwrap();
    assert_eq!(dropped, vec![stale.clone()]);
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'bnd_scratch'",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(left, [fresh]);
    db.drop().await;
}

fn unique_hex() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Feature count of a vector file, read by GDAL's `ogrinfo` (the same GDAL the server uses).
fn feature_count(path: &Path) -> i64 {
    let out = std::process::Command::new("ogrinfo")
        .args(["-so", "-al"])
        .arg(path)
        .output()
        .expect("ogrinfo runs");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.trim().strip_prefix("Feature Count: "))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("no feature count in ogrinfo output for {}", path.display()))
}

/// The geometry copies left in a directory for one boundary ID.
fn geometry_files_for(dir: &Path, id: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{id}-")) && n.ends_with(".parquet"))
        })
        .collect()
}

#[tokio::test]
async fn registration_records_a_readable_geometry_copy_and_removal_deletes_it() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    let work = tempfile::tempdir().unwrap();
    let source = testdata("nairobi_wards_sample.geoparquet");

    let b = register(
        &db.pool,
        &store,
        &cfg,
        boundary(&id, "adm3", "pcode", None, None),
        Input::File(source.clone()),
        work.path(),
    )
    .await
    .unwrap();

    let location = b
        .spec
        .geometry_location
        .clone()
        .expect("registration records the geometry copy");
    let path = PathBuf::from(&location);
    assert!(path.is_absolute(), "{location}");
    assert_eq!(feature_count(&path), feature_count(&source));
    assert_eq!(feature_count(&path), b.dataset.row_count.unwrap());

    // The record stores what geo-server wrote; removing the boundary removes the copy with it.
    assert_eq!(
        geo_registry::remove(&db.pool, &store, &id, false)
            .await
            .unwrap(),
        geo_registry::Removal::Removed
    );
    assert!(!path.exists(), "the geometry copy must be removed");
    db.drop().await;
}

#[tokio::test]
async fn failed_commit_leaves_no_geometry_copy_behind() {
    let db = TestDb::new().await;
    let settings = s3_settings();
    let inner = Arc::new(S3FileStore::new(settings).unwrap());
    let id = format!("bnd_ke_{}_adm2_2022", unique());
    let store = Clash {
        inner: inner.clone(),
        pool: db.pool.clone(),
        id: id.clone(),
        loser: Default::default(),
        winner: Default::default(),
    };
    let cfg = reg_config(&db, Duration::from_secs(300));
    let work = tempfile::tempdir().unwrap();
    let err = register(
        &db.pool,
        &store,
        &cfg,
        boundary(&id, "adm2", "pcode", None, None),
        Input::File(testdata("nairobi_counties_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, RegistryError::Conflict(_)), "{err:?}");
    assert!(
        geometry_files_for(&cfg.geometry_dir, &id).is_empty(),
        "a failed registration must not leave its geometry copy"
    );
    let winner = store
        .winner
        .lock()
        .unwrap()
        .clone()
        .expect("winner uploaded");
    inner.remove_location(&winner).await.unwrap();
    db.drop().await;
}

/// Registers a boundary for real, then makes it look like one registered before the copy existed:
/// the column is cleared and the copy file removed. Its zones file stays, as it did then.
async fn register_legacy(db: &TestDb, store: &dyn FileStore, cfg: &RegisterConfig, id: &str) {
    let work = tempfile::tempdir().unwrap();
    let b = register(
        &db.pool,
        store,
        cfg,
        boundary(id, "adm3", "pcode", None, None),
        Input::File(testdata("nairobi_wards_sample.geoparquet")),
        work.path(),
    )
    .await
    .unwrap();
    let old = PathBuf::from(
        b.spec
            .geometry_location
            .expect("registration records a copy"),
    );
    sqlx::query("UPDATE boundaries SET geometry_location = NULL WHERE id = $1")
        .bind(id)
        .execute(&db.pool)
        .await
        .unwrap();
    std::fs::remove_file(old).unwrap();
}

/// The column types and the `code` values of a GeoParquet file, as GDAL's `ogrinfo` reads them.
fn ogr_codes(path: &Path) -> (String, Vec<String>) {
    let out = std::process::Command::new("ogrinfo")
        .arg("-al")
        .arg(path)
        .output()
        .expect("ogrinfo runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let codes = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("code (String) = "))
        .map(str::to_string)
        .collect();
    (text, codes)
}

#[tokio::test]
async fn a_boundary_registered_before_the_copy_gets_a_joinable_one() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    let legacy = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    assert!(legacy.spec.geometry_location.is_none());

    let report = backfill_all(&db.pool, &store, &cfg).await.unwrap();
    assert_eq!(report, vec![(id.clone(), Outcome::Filled)]);

    let b = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    let copy = PathBuf::from(
        b.spec
            .geometry_location
            .clone()
            .expect("the copy is recorded"),
    );
    assert!(copy.is_absolute() && copy.exists(), "{copy:?}");
    assert_eq!(feature_count(&copy), b.dataset.row_count.unwrap());
    let (text, mut codes) = ogr_codes(&copy);
    assert!(
        text.contains("code: String"),
        "code must be a string column:\n{text}"
    );
    assert!(text.contains("Geometry Column = geometry"), "{text}");
    let mut expected = boundary::codes_of(&db.pool, &id).await.unwrap();
    expected.sort();
    codes.sort();
    assert_eq!(codes, expected);
    db.drop().await;
}

#[tokio::test]
async fn a_second_backfill_finds_nothing_to_do() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    backfill_all(&db.pool, &store, &cfg).await.unwrap();
    let before = geometry_files_for(&cfg.geometry_dir, &id);
    assert_eq!(before.len(), 1);

    assert!(
        backfill_all(&db.pool, &store, &cfg)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        backfill_geometry(&db.pool, &store, &cfg, &id).await,
        Outcome::AlreadyHad
    );
    assert_eq!(geometry_files_for(&cfg.geometry_dir, &id), before);
    db.drop().await;
}

#[tokio::test]
async fn a_boundary_without_a_zones_file_is_reported_and_stays_unjoinable() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    let b = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    store
        .remove_location(&zones_location(&b.dataset.location).unwrap())
        .await
        .unwrap();

    assert_eq!(
        backfill_geometry(&db.pool, &store, &cfg, &id).await,
        Outcome::NoZones
    );
    let b = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    assert!(b.spec.geometry_location.is_none());
    assert!(geometry_files_for(&cfg.geometry_dir, &id).is_empty());
    db.drop().await;
}

#[tokio::test]
async fn a_location_that_is_not_pmtiles_has_no_zones_file_to_read() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    sqlx::query(
        "UPDATE datasets SET location = 's3://openui-geo/not-tiles.geoparquet' WHERE id = $1",
    )
    .bind(&id)
    .execute(&db.pool)
    .await
    .unwrap();

    assert_eq!(
        backfill_geometry(&db.pool, &store, &cfg, &id).await,
        Outcome::NoZones
    );
    db.drop().await;
}

#[tokio::test]
async fn a_zones_file_that_is_not_geoparquet_fails_and_changes_nothing() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    let b = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    let zones = zones_location(&b.dataset.location).unwrap();
    let key = zones
        .strip_prefix("s3://")
        .unwrap()
        .split_once('/')
        .unwrap()
        .1;
    let junk = tempfile::tempdir().unwrap();
    let junk_file = junk.path().join("junk.parquet");
    std::fs::write(&junk_file, b"not a parquet file").unwrap();
    store.put(key, &junk_file).await.unwrap();

    let outcome = backfill_geometry(&db.pool, &store, &cfg, &id).await;
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    let b = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    assert!(b.spec.geometry_location.is_none());
    assert!(geometry_files_for(&cfg.geometry_dir, &id).is_empty());
    db.drop().await;
}

/// Passes reads through, then records a copy for the boundary, as a re-registration would while
/// the zones file is being read. The backfill must keep that copy and remove its own file.
struct RecordOnFetch {
    inner: S3FileStore,
    pool: sqlx::PgPool,
    id: String,
    path: String,
}

#[async_trait::async_trait]
impl FileStore for RecordOnFetch {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.inner.remove(d).await
    }
    async fn fetch(&self, location: &str, dest: &Path) -> Result<(), RegistryError> {
        self.inner.fetch(location, dest).await?;
        sqlx::query("UPDATE boundaries SET geometry_location = $2 WHERE id = $1")
            .bind(&self.id)
            .bind(&self.path)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
    async fn remove_location(&self, location: &str) -> Result<(), RegistryError> {
        self.inner.remove_location(location).await
    }
}

/// Passes reads through, then deletes the boundary, as a delete would while the zones file is
/// being read.
struct DeleteOnFetch {
    inner: S3FileStore,
    pool: sqlx::PgPool,
    id: String,
}

#[async_trait::async_trait]
impl FileStore for DeleteOnFetch {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.inner.remove(d).await
    }
    async fn fetch(&self, location: &str, dest: &Path) -> Result<(), RegistryError> {
        self.inner.fetch(location, dest).await?;
        geo_registry::remove(&self.pool, self, &self.id, false).await?;
        Ok(())
    }
    async fn remove_location(&self, location: &str) -> Result<(), RegistryError> {
        self.inner.remove_location(location).await
    }
}

#[tokio::test]
async fn a_copy_recorded_during_the_backfill_is_kept_and_the_new_file_removed() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    let racing = RecordOnFetch {
        inner: S3FileStore::new(s3_settings()).unwrap(),
        pool: db.pool.clone(),
        id: id.clone(),
        path: "/elsewhere/recorded-first.parquet".into(),
    };

    assert_eq!(
        backfill_geometry(&db.pool, &racing, &cfg, &id).await,
        Outcome::AlreadyHad
    );
    let b = boundary::get(&db.pool, &id).await.unwrap().unwrap();
    assert_eq!(
        b.spec.geometry_location.as_deref(),
        Some("/elsewhere/recorded-first.parquet")
    );
    assert!(
        geometry_files_for(&cfg.geometry_dir, &id).is_empty(),
        "the new file must be removed"
    );
    db.drop().await;
}

#[tokio::test]
async fn a_boundary_deleted_during_the_backfill_leaves_no_file_or_row() {
    let db = TestDb::new().await;
    let store = S3FileStore::new(s3_settings()).unwrap();
    let cfg = reg_config(&db, Duration::from_secs(300));
    let id = format!("bnd_ke_{}_adm3_2022", unique());
    register_legacy(&db, &store, &cfg, &id).await;
    let deleting = DeleteOnFetch {
        inner: S3FileStore::new(s3_settings()).unwrap(),
        pool: db.pool.clone(),
        id: id.clone(),
    };

    assert_eq!(
        backfill_geometry(&db.pool, &deleting, &cfg, &id).await,
        Outcome::Gone
    );
    assert!(
        geometry_files_for(&cfg.geometry_dir, &id).is_empty(),
        "the new file must be removed"
    );
    assert!(boundary::get(&db.pool, &id).await.unwrap().is_none());
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM datasets WHERE id = $1")
        .bind(&id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    db.drop().await;
}
