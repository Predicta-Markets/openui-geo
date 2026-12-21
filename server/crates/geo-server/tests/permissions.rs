//! The permissions matrix (OUG-19): host isolation on every route, plus the access paths the route
//! table does not show (MCP tool calls, the LLM tool route, signed tile URLs).
//!
//! Host A (`levdex`) owns the fixtures. Host B (`other`) must get 403 or 404 on every resource row,
//! and A must succeed. Host B is always sent first, so a destructive row (DELETE) cannot hide a
//! leak behind a successful A call. Creation rows are the exception: each host may create, and the
//! created object must then be private to its creator.
//!
//! Completeness: every (method, path) in the route table must have a row here. A route added
//! without a row fails `every_declared_route_has_a_matrix_row`. The route table declares methods by
//! hand, so `every_declared_method_is_routed` sends each declared method and fails on a 405 or an
//! unknown-route 404: a declaration that drifts from the router cannot pass.
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use geo_registry::boundary::{self, BoundarySpec, CodeRow, NewBoundary};
use geo_registry::{Kind, NewDataset, Source};
use geo_server::app::{Router, route_methods};
use serde_json::{Value, json};

const A: &str = "tok-levdex";
const B: &str = "tok-other";
const SECRET: &[u8] = b"test-signing-secret";
const WARDS: &str = "bnd_ke_adm3_2022";
const COUNTIES: &str = "bnd_ke_adm2_2022";
/// The reaggregation pair (OUG-31): `ds_rg` is keyed to `OLD`, and a custom crosswalk links it to `NEW`.
const OLD: &str = "bnd_rg_old_2022";
const NEW: &str = "bnd_rg_new_2022";
/// Where the counties fixture is staged for URL registration (`s3://openui-geo/tests-matrix/`).
/// The projection file the fixture source serves (no network).
const PROJ_URL: &str = "https://projections.example.org/projection_sample.parquet";
const COUNTIES_URL: &str =
    "s3://openui-geo/test-fixtures/permissions-matrix/nairobi_counties_sample.geoparquet";

fn testdata(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata")
        .join(name);
    std::fs::canonicalize(p)
        .unwrap()
        .to_string_lossy()
        .to_string()
}

fn dataset(id: &str, owner: &str, kind: Kind, source: Source, location: String) -> NewDataset {
    NewDataset {
        id: id.into(),
        kind,
        source,
        name: id.into(),
        location,
        geometry_ref: None,
        crs_source: Some("EPSG:4326".into()),
        schema: json!({"columns": [
            {"name": "ward_name", "type": "string"},
            {"name": "households", "type": "int"},
            {"name": "geometry", "type": "geometry"}
        ]}),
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

fn spec(level: &str, parent: Option<&str>) -> BoundarySpec {
    BoundarySpec {
        code_field: "pcode".into(),
        code_system: "pcode".into(),
        level: level.into(),
        parent: parent.map(str::to_string),
        parent_code_field: parent.map(|_| "parent_pcode".to_string()),
        vintage: "2022".into(),
        name_field: Some("name".into()),
        unit_label: None,
        source_name: "Host survey".into(),
        licence: "CC-BY-4.0".into(),
        min_zoom: None,
        max_zoom: None,
        repaired_count: 0,
        geometry_location: None,
    }
}

fn boundary_dataset(id: &str) -> NewDataset {
    NewDataset {
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        managed: true,
        location: format!("s3://openui-geo/boundaries/{id}.pmtiles"),
        ..dataset(id, "levdex", Kind::Boundary, Source::Pmtiles, String::new())
    }
}

/// The fixtures A owns: datasets, two boundaries with codes, a job, and the messy-ward column the
/// geography match reads.
async fn seed(pool: &sqlx::PgPool) {
    let pmtiles = testdata("wards_sample.pmtiles");
    let stages = testdata("stages_sample.geoparquet");
    let messy = testdata("messy_wards.geoparquet");
    for d in [
        dataset("ds_a", "levdex", Kind::Vector, Source::Pmtiles, pmtiles),
        dataset(
            "ds_stages",
            "levdex",
            Kind::Vector,
            Source::Duckdb,
            stages.clone(),
        ),
        dataset("ds_del", "levdex", Kind::Vector, Source::Duckdb, stages),
        dataset("ds_messy", "levdex", Kind::Vector, Source::Duckdb, messy),
        // The raster the statistics row reads; the fake sidecar answers for it.
        NewDataset {
            schema: json!({}),
            ..dataset(
                "ds_rain",
                "levdex",
                Kind::Raster,
                Source::Titiler,
                "s3://openui-geo/rasters/rain.tif".into(),
            )
        },
        // The geometry a projection names: wards keyed by `pcode`.
        NewDataset {
            schema: json!({"columns": [{"name": "pcode", "type": "string"}]}),
            ..dataset(
                "ds_wards",
                "levdex",
                Kind::Vector,
                Source::Duckdb,
                testdata("nairobi_wards_sample.geoparquet"),
            )
        },
    ] {
        geo_registry::insert(pool, &d).await.unwrap();
    }
    let counties = vec![
        CodeRow {
            code: "KE047A".into(),
            name: Some("County A".into()),
            parent_code: None,
        },
        CodeRow {
            code: "KE047B".into(),
            name: Some("County B".into()),
            parent_code: None,
        },
    ];
    boundary::insert(
        pool,
        &NewBoundary {
            dataset: boundary_dataset(COUNTIES),
            spec: spec("adm2", None),
        },
        &counties,
    )
    .await
    .unwrap();
    let wards = [
        ("KE047001", "Nairobi Central", "KE047A"),
        ("KE047002", "Embakasi North", "KE047B"),
        ("KE047003", "Langata", "KE047B"),
        ("KE047004", "Kawangware", "KE047A"),
        ("KE047005", "Westlands", "KE047A"),
        ("KE047006", "Kibera", "KE047A"),
    ]
    .iter()
    .map(|(c, n, p)| CodeRow {
        code: c.to_string(),
        name: Some(n.to_string()),
        parent_code: Some(p.to_string()),
    })
    .collect::<Vec<_>>();
    boundary::insert(
        pool,
        &NewBoundary {
            dataset: boundary_dataset(WARDS),
            spec: spec("adm3", Some(COUNTIES)),
        },
        &wards,
    )
    .await
    .unwrap();
    for (id, codes) in [(OLD, ["O1", "O2"]), (NEW, ["N1", "N2"])] {
        let rows = codes
            .iter()
            .map(|c| CodeRow {
                code: c.to_string(),
                name: None,
                parent_code: None,
            })
            .collect::<Vec<_>>();
        boundary::insert(
            pool,
            &NewBoundary {
                dataset: boundary_dataset(id),
                spec: spec("adm3", None),
            },
            &rows,
        )
        .await
        .unwrap();
    }
    // `pcode` O1 and O2 with counts in `people`: the table the reaggregate rows read.
    geo_registry::insert(
        pool,
        &NewDataset {
            geometry_ref: Some(json!({"boundary": OLD, "join_key": "pcode"})),
            schema: json!({"columns": [
                {"name": "pcode", "type": "varchar"},
                {"name": "people", "type": "bigint"},
                {"name": "rate", "type": "double"},
                {"name": "label", "type": "varchar"}
            ]}),
            row_count: Some(2),
            extent: None,
            ..dataset(
                "ds_rg",
                "levdex",
                Kind::Table,
                Source::Duckdb,
                testdata("reaggregate_sample.parquet"),
            )
        },
    )
    .await
    .unwrap();
    geo_registry::jobs::create(pool, "job_a", "levdex")
        .await
        .unwrap();
}

/// One request. `Upload` and `Boundary` are the bodies of the two creation routes; `Crosswalk` is
/// a multipart custom crosswalk from `OLD` to `NEW`.
#[derive(Clone)]
enum Payload {
    None,
    Json(Value),
    Upload,
    Boundary,
    Crosswalk,
}

fn multipart(boundary: &str, parts: &[(&str, Option<&str>, Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, filename, data) in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match filename {
            Some(f) => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            ),
        }
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn build(method: &str, path: &str, token: &str, payload: &Payload, host_id: &str) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"));
    let body = match payload {
        Payload::None => Body::empty(),
        Payload::Json(v) => {
            b = b.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        Payload::Upload => {
            let m = "matrixboundary";
            b = b.header("content-type", format!("multipart/form-data; boundary={m}"));
            Body::from(multipart(
                m,
                &[
                    ("kind", None, b"vector".to_vec()),
                    ("name", None, b"Matrix upload".to_vec()),
                    (
                        "file",
                        Some("parcels_sample.geojson"),
                        std::fs::read(testdata("parcels_sample.geojson")).unwrap(),
                    ),
                ],
            ))
        }
        Payload::Crosswalk => {
            let m = "matrixcrosswalk";
            b = b.header("content-type", format!("multipart/form-data; boundary={m}"));
            Body::from(multipart(
                m,
                &[
                    ("from", None, OLD.as_bytes().to_vec()),
                    ("to", None, NEW.as_bytes().to_vec()),
                    ("weights", None, b"custom".to_vec()),
                    (
                        "file",
                        Some("weights.csv"),
                        b"from_code,to_code,weight\nO1,N1,0.5\nO1,N2,0.5\nO2,N2,1\n".to_vec(),
                    ),
                ],
            ))
        }
        Payload::Boundary => {
            let id = format!("bnd_matrix_{host_id}_adm2_2022");
            b = b.header("content-type", "application/json");
            Body::from(
                json!({
                    "id": id, "level": "adm2", "vintage": "2022", "code_field": "pcode",
                    "code_system": "pcode", "name_field": "county_name", "source": "Test survey",
                    "licence": "CC-BY-4.0", "url": COUNTIES_URL,
                })
                .to_string(),
            )
        }
    };
    b.body(body).unwrap()
}

/// How a row is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// A succeeds (2xx). B gets 403 or 404 and never the resource.
    Own,
    /// Any token gets 2xx: a route that is not about one host's data.
    Open,
    /// A list: A's answer contains `seen`, B's does not.
    Filtered,
    /// Creation: A and B both succeed; the created object is then private to its creator.
    Create,
    /// A's request is well formed but the route refuses it with 422 (a refusal by design); B gets
    /// 403 or 404 and never the resource.
    Refused,
}

struct Row {
    method: &'static str,
    /// The route-table template, for the completeness check. `None` for access paths outside it.
    template: Option<&'static str>,
    /// The concrete path. `{join}` and `{created}` are filled from the earlier A response.
    path: &'static str,
    payload: Payload,
    expect: Expect,
    /// For `Filtered`: the id A's list must contain and B's must not.
    seen: Option<&'static str>,
    /// For `Create`: the JSON pointer into A's response that names the created object.
    capture: Option<&'static str>,
}

fn row(
    method: &'static str,
    template: &'static str,
    path: &'static str,
    payload: Payload,
    expect: Expect,
) -> Row {
    Row {
        method,
        template: Some(template),
        path,
        payload,
        expect,
        seen: None,
        capture: None,
    }
}

fn matrix() -> Vec<Row> {
    let mut m = vec![
        row("GET", "/health", "/health", Payload::None, Expect::Open),
        row(
            "GET",
            "/v1/version",
            "/v1/version",
            Payload::None,
            Expect::Open,
        ),
        Row {
            seen: Some("ds_a"),
            ..row(
                "GET",
                "/v1/datasets",
                "/v1/datasets",
                Payload::None,
                Expect::Filtered,
            )
        },
        Row {
            capture: Some("/id"),
            ..row(
                "POST",
                "/v1/datasets",
                "/v1/datasets",
                Payload::Upload,
                Expect::Create,
            )
        },
        row(
            "GET",
            "/v1/jobs/{id}",
            "/v1/jobs/job_a",
            Payload::None,
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/datasets/{id}",
            "/v1/datasets/ds_a",
            Payload::None,
            Expect::Own,
        ),
        // B first: the delete must be refused for B before A removes the dataset.
        row(
            "DELETE",
            "/v1/datasets/{id}",
            "/v1/datasets/ds_del",
            Payload::None,
            Expect::Own,
        ),
        row(
            "POST",
            "/v1/datasets/{id}/pin",
            "/v1/datasets/ds_a/pin",
            Payload::None,
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/datasets/{id}/brief",
            "/v1/datasets/ds_a/brief",
            Payload::None,
            Expect::Own,
        ),
        // B names A's geometry and is refused; A registers the projection.
        row(
            "POST",
            "/v1/projections",
            "/v1/projections",
            Payload::Json(json!({
                "url": PROJ_URL,
                "geometry_ref": {"dataset_id": "ds_wards"},
                "join_key": "pcode",
                "units": "people",
                "provenance": {
                    "method": "synthetic growth",
                    "parameters": {"growth": 0.04},
                    "input_dataset_versions": {"ds_wards": "v1"},
                    "run_reference": "run-123"
                }
            })),
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/tiles/{id}",
            "/v1/tiles/ds_a.json",
            Payload::None,
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/tiles/{id}/{z}/{x}/{y}",
            "/v1/tiles/ds_a/8/154/128",
            Payload::None,
            Expect::Own,
        ),
        row(
            "POST",
            "/v1/query",
            "/v1/query",
            Payload::Json(json!({"sql": "SELECT count(*) AS n FROM ds_stages"})),
            Expect::Own,
        ),
        // B is refused on A's raster; A's run reaches the fake sidecar and registers a table.
        row(
            "POST",
            "/v1/raster/{id}/stats",
            "/v1/raster/ds_rain/stats",
            Payload::Json(json!({"zones": "ds_wards", "stats": ["mean"]})),
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/llm/prompt",
            "/v1/llm/prompt?components=GeoMap",
            Payload::None,
            Expect::Open,
        ),
        row(
            "GET",
            "/v1/llm/tools",
            "/v1/llm/tools",
            Payload::None,
            Expect::Open,
        ),
        row(
            "POST",
            "/v1/llm/tools/{name}",
            "/v1/llm/tools/describe_dataset",
            Payload::Json(json!({"id": "ds_a"})),
            Expect::Own,
        ),
        Row {
            seen: Some(COUNTIES),
            ..row(
                "GET",
                "/v1/boundaries",
                "/v1/boundaries",
                Payload::None,
                Expect::Filtered,
            )
        },
        Row {
            // The boundary answer nests the dataset: `{ "dataset": { "id": .. }, "spec": .. }`.
            capture: Some("/dataset/id"),
            ..row(
                "POST",
                "/v1/boundaries",
                "/v1/boundaries",
                Payload::Boundary,
                Expect::Create,
            )
        },
        // After the boundary row: `{created}` is A's new boundary, registered with its geometry.
        row(
            "POST",
            "/v1/geographies/spatial-join",
            "/v1/geographies/spatial-join",
            Payload::Json(json!({"points": "ds_stages", "target": "{created}"})),
            Expect::Own,
        ),
        row(
            "POST",
            "/v1/llm/tools/{name}",
            "/v1/llm/tools/spatial_join",
            Payload::Json(json!({"points": "ds_stages", "target": "{created}"})),
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/boundaries/{id}/codes",
            "/v1/boundaries/bnd_ke_adm2_2022/codes",
            Payload::None,
            Expect::Own,
        ),
        // The reaggregate fixture is keyed to OLD, which does not descend from NEW: A is refused
        // with 422 before any row is written, and B sees no boundary at all.
        row(
            "POST",
            "/v1/boundaries/{id}/rollup",
            "/v1/boundaries/bnd_rg_new_2022/rollup",
            Payload::Json(json!({"dataset": "ds_rg", "from": OLD, "columns": ["people"]})),
            Expect::Refused,
        ),
        row(
            "POST",
            "/v1/geographies/match",
            "/v1/geographies/match",
            Payload::Json(json!({"dataset": "ds_messy", "column": "ward_name", "target": WARDS})),
            Expect::Own,
        ),
        row(
            "GET",
            "/v1/geographies/match/{join_id}",
            "/v1/geographies/match/{join}",
            Payload::None,
            Expect::Own,
        ),
        row(
            "PATCH",
            "/v1/geographies/match/{join_id}",
            "/v1/geographies/match/{join}",
            // `westlands` is a raw value of the messy fixture, so the join holds it.
            Payload::Json(json!({"action": "leave_out", "value": "westlands"})),
            Expect::Own,
        ),
        // B cannot read A's boundaries, so it cannot link them; A's crosswalk names `{crosswalk}`.
        row(
            "POST",
            "/v1/crosswalks",
            "/v1/crosswalks",
            Payload::Crosswalk,
            Expect::Own,
        ),
        row(
            "POST",
            "/v1/geographies/reaggregate",
            "/v1/geographies/reaggregate",
            Payload::Json(json!({
                "dataset": "ds_rg", "from": OLD, "to": NEW,
                "crosswalk": "{crosswalk}", "method": "sum"
            })),
            Expect::Own,
        ),
        row(
            "POST",
            "/v1/llm/tools/{name}",
            "/v1/llm/tools/reaggregate",
            Payload::Json(json!({
                "dataset": "ds_rg", "from": OLD, "to": NEW,
                "crosswalk": "{crosswalk}", "method": "sum"
            })),
            Expect::Own,
        ),
        row(
            "GET",
            "/openapi.json",
            "/openapi.json",
            Payload::None,
            Expect::Open,
        ),
        row("GET", "/docs", "/docs", Payload::None, Expect::Open),
    ];
    // Access paths outside the route table: a second `/v1/llm/tools/{name}` tool on A's data.
    m.push(Row {
        method: "POST",
        template: Some("/v1/llm/tools/{name}"),
        path: "/v1/llm/tools/run_sql",
        payload: Payload::Json(json!({"sql": "SELECT count(*) AS n FROM ds_stages"})),
        expect: Expect::Own,
        seen: None,
        capture: None,
    });
    m
}

/// Replace the placeholders of a path with the ids captured from A's earlier answers.
fn fill(path: &str, vars: &BTreeMap<&'static str, String>) -> String {
    let mut p = path.to_string();
    for (k, v) in vars {
        p = p.replace(&format!("{{{k}}}"), v);
    }
    p
}

/// The same for a JSON body: placeholders in its strings are filled.
fn fill_payload(payload: &Payload, vars: &BTreeMap<&'static str, String>) -> Payload {
    match payload {
        Payload::Json(v) => {
            Payload::Json(serde_json::from_str(&fill(&v.to_string(), vars)).unwrap())
        }
        other => other.clone(),
    }
}

/// A raster sidecar that answers every statistics run with the wards fixture as its GeoParquet,
/// so the statistics row runs end to end without the real sidecar.
async fn fake_stats_sidecar() -> String {
    use axum::routing::any;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let file = std::fs::read(testdata("nairobi_wards_sample.geoparquet")).unwrap();
    let summary =
        json!({"zone_count": 12, "code_field": "pcode", "columns": ["pcode", "mean", "geometry"]})
            .to_string();
    let app = axum::Router::new().fallback(any(move || {
        let (file, summary) = (file.clone(), summary.clone());
        async move {
            axum::http::Response::builder()
                .status(200)
                .header("content-type", "application/vnd.apache.parquet")
                .header("x-geo-raster-summary", summary)
                .body(Body::from(file))
                .unwrap()
        }
    }));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

async fn body_of(app: &Router, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let (res, body) = send(app, req).await;
    (res.status(), body)
}

fn assert_refused(status: StatusCode, what: &str) {
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{what}: host B got {status}, expected 403 or 404"
    );
}

/// A's create, then B must not see the created object (GET for datasets, codes for boundaries).
async fn creator_keeps_it(app: &Router, template: &str, created: &str) {
    if template == "/v1/datasets" {
        let (status, body) = body_of(
            app,
            build(
                "GET",
                &format!("/v1/datasets/{created}"),
                B,
                &Payload::None,
                "b",
            ),
        )
        .await;
        assert_refused(status, "B reading A's new dataset");
        let _ = body;
    } else {
        let (status, _) = body_of(
            app,
            build(
                "GET",
                &format!("/v1/boundaries/{created}/codes"),
                B,
                &Payload::None,
                "b",
            ),
        )
        .await;
        assert_refused(status, "B reading A's new boundary");
    }
}

#[tokio::test]
async fn host_isolation_holds_on_every_route() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    // Uploads and boundary registrations store files, so the run's S3 store is used, as in the
    // ingest and boundary tests.
    let dir =
        std::fs::canonicalize(format!("{}/../../../testdata", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let geometry = tempfile::tempdir().unwrap();
    let sidecar = fake_stats_sidecar().await;
    let prefixes = format!(
        "{}/,s3://openui-geo/test-fixtures/permissions-matrix/",
        dir.display()
    );
    let config = config_with(&[
        // The boundary conversion runs against this database, so it is the test's own.
        ("GEO_DATABASE_URL", db.url.as_str()),
        (
            "GEO_QUERY_DERIVED_DIR",
            std::env::temp_dir().to_str().unwrap(),
        ),
        ("GEO_PUBLIC_URL", "http://geo.test"),
        ("GEO_RASTER_URL", sidecar.as_str()),
        ("GEO_ALLOWED_SOURCE_PREFIXES", prefixes.as_str()),
        // Projections read their geometry from local files under this root.
        ("GEO_LOCAL_DATA_DIR", dir.to_str().unwrap()),
        // Boundary registration writes the geometry copy the spatial-join rows read.
        (
            "GEO_BOUNDARY_GEOMETRY_DIR",
            geometry.path().to_str().unwrap(),
        ),
    ]);
    let store = std::sync::Arc::new(s3_store(&config));
    {
        use geo_registry::FileStore;
        let path = PathBuf::from(testdata("nairobi_counties_sample.geoparquet"));
        store
            .put(
                "test-fixtures/permissions-matrix/nairobi_counties_sample.geoparquet",
                &path,
            )
            .await
            .unwrap();
    }
    let projections = FixtureSource {
        files: [(
            PROJ_URL.to_string(),
            std::fs::read(testdata("projection_sample.parquet")).unwrap(),
        )]
        .into(),
    };
    let app = router_with_sources(
        config,
        db.pool.clone(),
        store,
        std::sync::Arc::new(projections),
    );
    let mut vars: BTreeMap<&'static str, String> = BTreeMap::new();
    for r in matrix() {
        let path = fill(r.path, &vars);
        let payload = fill_payload(&r.payload, &vars);
        let what = format!("{} {}", r.method, path);
        match r.expect {
            Expect::Own => {
                let (b_status, b_body) =
                    body_of(&app, build(r.method, &path, B, &payload, "b")).await;
                assert_refused(b_status, &what);
                // A refused answer is an error envelope, never data (the status check above).
                let _ = b_body;
                let (a_status, a_body) =
                    body_of(&app, build(r.method, &path, A, &payload, "a")).await;
                assert!(
                    a_status.is_success(),
                    "{what}: host A got {a_status}: {}",
                    String::from_utf8_lossy(&a_body)
                );
                if let Some(key) = join_key(&r) {
                    let v: Value = serde_json::from_slice(&a_body).unwrap();
                    vars.insert(key, v[field_for(key)].as_str().unwrap().to_string());
                }
            }
            Expect::Refused => {
                let (b_status, b_body) =
                    body_of(&app, build(r.method, &path, B, &payload, "b")).await;
                assert_refused(b_status, &what);
                let _ = b_body;
                let (a_status, a_body) =
                    body_of(&app, build(r.method, &path, A, &payload, "a")).await;
                assert_eq!(
                    a_status,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "{what}: host A got {a_status}: {}",
                    String::from_utf8_lossy(&a_body)
                );
            }
            Expect::Open => {
                for token in [A, B] {
                    let (status, _) =
                        body_of(&app, build(r.method, &path, token, &payload, "x")).await;
                    assert!(status.is_success(), "{what}: got {status}");
                }
            }
            Expect::Filtered => {
                let seen = r.seen.unwrap();
                let (a_status, a_body) =
                    body_of(&app, build(r.method, &path, A, &payload, "a")).await;
                assert_eq!(a_status, StatusCode::OK, "{what}");
                assert!(
                    String::from_utf8_lossy(&a_body).contains(seen),
                    "{what}: host A cannot see {seen}"
                );
                let (b_status, b_body) =
                    body_of(&app, build(r.method, &path, B, &payload, "b")).await;
                assert_eq!(b_status, StatusCode::OK, "{what}");
                assert!(
                    !String::from_utf8_lossy(&b_body).contains(seen),
                    "{what}: host B sees {seen}"
                );
            }
            Expect::Create => {
                let (b_status, b_body) =
                    body_of(&app, build(r.method, &path, B, &payload, "b")).await;
                assert!(
                    b_status.is_success(),
                    "{what}: host B got {b_status}: {}",
                    String::from_utf8_lossy(&b_body)
                );
                let (a_status, a_body) =
                    body_of(&app, build(r.method, &path, A, &payload, "a")).await;
                assert!(
                    a_status.is_success(),
                    "{what}: host A got {a_status}: {}",
                    String::from_utf8_lossy(&a_body)
                );
                let pointer = r.capture.unwrap();
                let v: Value = serde_json::from_slice(&a_body).unwrap();
                let created = v
                    .pointer(pointer)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{what}: no {pointer} in {v}"))
                    .to_string();
                creator_keeps_it(&app, r.template.unwrap(), &created).await;
                vars.insert("created", created);
            }
        }
    }
    db.drop_db().await;
}

/// Rows whose A response names a join or a crosswalk, which later rows address.
fn join_key(r: &Row) -> Option<&'static str> {
    match (r.method, r.path) {
        ("POST", "/v1/geographies/match") => Some("join"),
        ("POST", "/v1/crosswalks") => Some("crosswalk"),
        _ => None,
    }
}

fn field_for(key: &str) -> &'static str {
    match key {
        "join" => "join",
        _ => "id",
    }
}

/// Every (method, path) in the route table has a matrix row, so a new route cannot ship untested.
#[test]
fn every_declared_route_has_a_matrix_row() {
    let declared: BTreeSet<(String, String)> = route_methods()
        .into_iter()
        .map(|(m, p)| (m.to_string(), p.to_string()))
        .collect();
    let covered: BTreeSet<(String, String)> = matrix()
        .iter()
        .filter_map(|r| r.template.map(|t| (r.method.to_string(), t.to_string())))
        .collect();
    let missing: Vec<_> = declared.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "routes without a matrix row: {missing:?}"
    );
}

/// Each declared method is routed: a method the router answers with 405 (or an unknown route)
/// fails, so the hand-written method list cannot drift from the router.
#[tokio::test]
async fn every_declared_method_is_routed() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    let app = router_with_pool(
        config_with(&[]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    for (method, path) in route_methods() {
        let concrete = path
            .replace("{id}", "ds_missing")
            .replace("{join_id}", "join_missing")
            .replace("{name}", "describe_dataset")
            .replace("{z}", "0")
            .replace("{x}", "0")
            .replace("{y}", "0");
        let (status, body) = body_of(&app, build(method, &concrete, A, &Payload::None, "a")).await;
        assert_ne!(
            status,
            StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path} is declared but not routed"
        );
        // Some routes answer HTML or plain text; only an error envelope has a message.
        let message = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or_default();
        assert_ne!(
            message, "No such route.",
            "{method} {path} is declared but not routed"
        );
    }
    db.drop_db().await;
}

/// The access paths outside the route table: MCP tool calls with the other host's token, and a
/// tile URL signed for the other host.
#[tokio::test]
async fn mcp_and_signed_tile_urls_keep_hosts_apart() {
    let db = TestDb::new().await;
    seed(&db.pool).await;
    // The seeded local sources live under testdata/, which must be an allowed prefix.
    let dir =
        std::fs::canonicalize(format!("{}/../../../testdata", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let app = router_with_pool(
        config_with(&[
            ("GEO_PUBLIC_URL", "http://geo.test"),
            (
                "GEO_ALLOWED_SOURCE_PREFIXES",
                &format!("{}/", dir.display()),
            ),
        ]),
        db.pool.clone(),
        std::sync::Arc::new(geo_registry::LoggingFileStore),
    );
    // MCP, as a host: its own dataset answers.
    for (token, tool, args, owner_ok) in [
        (A, "describe_dataset", json!({"id": "ds_a"}), true),
        (B, "describe_dataset", json!({"id": "ds_a"}), false),
        (
            B,
            "run_sql",
            json!({"sql": "SELECT count(*) FROM ds_stages"}),
            false,
        ),
        (
            A,
            "run_sql",
            json!({"sql": "SELECT count(*) FROM ds_stages"}),
            true,
        ),
    ] {
        let v = mcp_call(&app, token, tool, args).await;
        let refused = v.get("error").is_some() || v["result"]["isError"] == json!(true);
        assert_eq!(!refused, owner_ok, "MCP {tool} for {token}: {v}");
    }
    // A signed tile: the signature names the host, so B's signature reads A's data only through
    // the same check, which refuses it.
    let exp = u64::MAX / 2;
    for (host, want_ok) in [("levdex", true), ("other", false)] {
        let sig = geo_server::sign::sign(SECRET, "ds_a", exp, host);
        let uri = format!("/v1/tiles/ds_a/8/154/128?exp={exp}&host={host}&sig={sig}");
        let (status, _) = body_of(
            &app,
            Request::builder().uri(uri).body(Body::empty()).unwrap(),
        )
        .await;
        if want_ok {
            assert_eq!(status, StatusCode::OK, "signed for {host}");
        } else {
            assert_refused(status, "signed tile for another host");
        }
    }
    db.drop_db().await;
}

/// One MCP `tools/call`, returning the whole JSON-RPC answer whatever it holds.
async fn mcp_call(app: &Router, token: &str, tool: &str, args: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args}})
    .to_string();
    let req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body))
        .unwrap();
    let (_, bytes) = send(app, req).await;
    if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
        return v;
    }
    let text = String::from_utf8_lossy(&bytes);
    let data = text
        .lines()
        .find_map(|l| l.strip_prefix("data:"))
        .unwrap_or("{}");
    serde_json::from_str(data.trim()).unwrap_or(json!({}))
}
