//! Registering one boundary: check the metadata, take the file (by URL or from an upload), validate
//! and repair it, store the tiles, and commit the record.
//!
//! Order matters. The tiles are uploaded before the record is committed. If the commit fails, the
//! uploaded object is removed again (best effort; a failed removal is logged). A crash between
//! upload and commit can still leave one object behind: that is listed as a follow-up.

use std::path::{Path, PathBuf};

use serde_json::json;
use sqlx::PgPool;

use crate::boundary::{self, Boundary, NewBoundary};
use crate::boundary_fetch::{self, FetchConfig};
use crate::boundary_ingest::{self, GEOM, IngestConfig, IngestSpec};
use crate::{FileStore, Kind, RegistryError, Source};

/// Everything a registration needs from the server's configuration.
#[derive(Debug, Clone)]
pub struct RegisterConfig {
    pub ingest: IngestConfig,
    pub fetch: FetchConfig,
    /// Local directory for the GeoParquet copies that spatial joins read. A plain path with no
    /// scheme, never the managed store: DuckDB reads it directly.
    pub geometry_dir: PathBuf,
}

/// A name for one registration's geometry copy: `<id>-<32 hex>.parquet`. Each attempt writes its
/// own file, as with tiles.
pub fn geometry_file_name(id: &str) -> String {
    format!("{id}-{}.parquet", uuid::Uuid::new_v4().simple())
}

/// Copies the ingested GeoParquet into `dir` and returns its absolute path, the one the record
/// stores. A failure to write is reported with the directory, so the cause is clear.
pub fn store_geometry(src: &Path, dir: &Path, id: &str) -> Result<PathBuf, RegistryError> {
    let io = |e: std::io::Error| {
        RegistryError::Store(format!(
            "cannot write boundary geometry to {}: {e}",
            dir.display()
        ))
    };
    let dir = std::path::absolute(dir).map_err(io)?;
    std::fs::create_dir_all(&dir).map_err(io)?;
    let dest = dir.join(geometry_file_name(id));
    if let Err(e) = std::fs::copy(src, &dest) {
        let _ = std::fs::remove_file(&dest);
        return Err(io(e));
    }
    Ok(dest)
}

/// Removes a geometry copy by the path the record holds. A copy that is already gone counts as
/// removed; any other failure is returned, and the caller keeps the record.
pub fn remove_geometry(path: &str) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove boundary geometry {path}: {e}")),
    }
}

/// The extension GDAL needs to pick a driver (GeoParquet is only recognised by name), when the name
/// ends in one of the formats boundaries are supplied in. Anything else gives an empty string.
pub fn known_extension(name: &str) -> &'static str {
    let lower = name
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    const KNOWN: [&str; 8] = [
        ".geojson",
        ".json",
        ".geoparquet",
        ".parquet",
        ".gpkg",
        ".fgb",
        ".zip",
        ".kml",
    ];
    KNOWN
        .into_iter()
        .find(|ext| lower.ends_with(ext))
        .unwrap_or("")
}

/// The object key for one registration attempt's tiles: `boundaries/<id>-<32 hex>.pmtiles`.
/// Each attempt writes its own object, so two attempts for the same ID never overwrite each
/// other, and the loser's cleanup removes only what it wrote. A boundary ID has no `-`, so the
/// prefix `boundaries/<id>-` names one boundary's objects only.
pub fn tiles_key(id: &str) -> String {
    format!("boundaries/{id}-{}.pmtiles", uuid::Uuid::new_v4().simple())
}

/// The location of one boundary's zone polygons (GeoParquet), next to its tiles: the tiles
/// location with `.pmtiles` replaced by `.zones.parquet`. Boundaries registered before the zones
/// file existed have none; the stats endpoint refuses those until they are registered again.
/// Returns `None` when `tiles_location` does not end in `.pmtiles`.
pub fn zones_location(tiles_location: &str) -> Option<String> {
    tiles_location
        .strip_suffix(".pmtiles")
        .map(|base| format!("{base}.zones.parquet"))
}

/// Where the file comes from.
#[derive(Debug, Clone)]
pub enum Input {
    /// An http, https or s3 URL, fetched under the rules in `boundary_fetch`.
    Url(String),
    /// A file the caller already wrote (an upload) into the work directory.
    File(PathBuf),
}

/// Registers one boundary. `nb.dataset` is the record the host asked for, with its ID and owner;
/// `work` is a directory the caller owns and removes afterwards.
pub async fn register(
    pool: &PgPool,
    store: &dyn FileStore,
    cfg: &RegisterConfig,
    nb: NewBoundary,
    input: Input,
    work: &Path,
) -> Result<Boundary, RegistryError> {
    let id = nb.dataset.id.clone();
    let host = nb.dataset.owner_host.clone();
    let mut spec = nb.spec.clone();
    // Checked before any bytes move: metadata, licence and the ID.
    boundary::validate_spec(&id, &mut spec)?;
    if boundary::get(pool, &id).await?.is_some() {
        return Err(RegistryError::Conflict(format!(
            "{id} is already registered"
        )));
    }
    if let Some(parent) = spec.parent.as_deref() {
        // A parent the host cannot see is reported as missing, so its existence is not leaked.
        let p = boundary::get(pool, parent)
            .await?
            .ok_or_else(|| RegistryError::NotFound("no such boundary".into()))?;
        let granted = crate::is_granted(pool, parent, &host).await?;
        if !crate::can_read(&p.dataset, &host, granted) {
            return Err(RegistryError::NotFound("no such boundary".into()));
        }
    }

    let origin = match &input {
        Input::Url(_) => "url",
        Input::File(_) => "upload",
    };
    let path = match input {
        Input::Url(url) => {
            let dest = work.join(format!("source{}", known_extension(&url)));
            // Refused before any byte is fetched when the URL names no known format.
            boundary_ingest::input_driver(&dest)?;
            boundary_fetch::fetch_to(&url, &cfg.fetch, &dest).await?;
            dest
        }
        Input::File(path) => path,
    };

    let ingest_spec = IngestSpec {
        code_field: spec.code_field.clone(),
        name_field: spec.name_field.clone(),
        parent: spec.parent.clone().zip(spec.parent_code_field.clone()),
        min_zoom: spec.min_zoom.unwrap_or(boundary::DEFAULT_MIN_ZOOM),
        max_zoom: spec.max_zoom.unwrap_or(boundary::DEFAULT_MAX_ZOOM),
    };
    let got = boundary_ingest::ingest(pool, &cfg.ingest, &path, &ingest_spec, work).await?;
    spec.repaired_count = got.repaired_count;

    let geometry = store_geometry(&got.geometry, &cfg.geometry_dir, &id)?;
    let geometry_location = geometry.to_string_lossy().into_owned();
    spec.geometry_location = Some(geometry_location.clone());

    let outcome = commit(pool, store, nb.dataset, spec, got, origin, &id).await;
    if outcome.is_err() {
        // The record was not written, so the copy must not outlive it.
        if let Err(e) = remove_geometry(&geometry_location) {
            tracing::warn!(id = %id, error = %e, "could not remove the geometry copy after a failed registration");
        }
    }
    outcome
}

/// Uploads the tiles and commits the record. A failed commit removes the uploaded tiles.
async fn commit(
    pool: &PgPool,
    store: &dyn FileStore,
    dataset_in: crate::NewDataset,
    spec: crate::boundary::BoundarySpec,
    got: boundary_ingest::Ingested,
    origin: &str,
    id: &str,
) -> Result<Boundary, RegistryError> {
    let key = tiles_key(id);
    let location = store.put(&key, &got.tiles).await?;
    // The zones file is stored under this attempt's key too, so a failed attempt removes only
    // its own objects.
    let zones = match store.put(&zones_key(&key), &got.zones).await {
        Ok(loc) => loc,
        Err(e) => {
            remove_quietly(store, &location, id).await;
            return Err(e);
        }
    };

    let mut columns: Vec<serde_json::Value> = got
        .columns
        .iter()
        .map(|(name, ty)| json!({"name": name, "type": ty}))
        .collect();
    columns.push(json!({"name": "geometry", "type": "geometry"}));
    let dataset = crate::NewDataset {
        kind: Kind::Boundary,
        source: Source::Pmtiles,
        location: location.clone(),
        crs_source: got.crs_source.clone(),
        schema: json!({ "columns": columns }),
        provenance: json!({
            "source": spec.source_name,
            "licence": spec.licence,
            "origin": origin,
        }),
        managed: true,
        row_count: Some(got.feature_count),
        extent: got.extent.clone(),
        ..dataset_in
    };
    let record = NewBoundary { dataset, spec };
    match boundary::insert(pool, &record, &got.codes).await {
        Ok(b) => Ok(b),
        Err(e) => {
            remove_quietly(store, &location, id).await;
            remove_quietly(store, &zones, id).await;
            Err(e)
        }
    }
}

/// The key of the zones file for a tiles key: `boundaries/<id>-<hex>.zones.parquet`.
fn zones_key(tiles_key: &str) -> String {
    format!("{}.zones.parquet", tiles_key.trim_end_matches(".pmtiles"))
}

async fn remove_quietly(store: &dyn FileStore, location: &str, id: &str) {
    if let Err(clean) = store.remove_location(location).await {
        tracing::warn!(id = %id, location = %location, error = %clean, "could not remove the uploaded boundary files after a failed commit");
    }
}

/// What the backfill did to one boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The copy was built from the zones file and recorded.
    Filled,
    /// The record had a copy by the time the backfill recorded its own; the new file was removed.
    AlreadyHad,
    /// No zones file to build from (registered before zones existed, or the tiles location is not
    /// a `.pmtiles`). Such a boundary still needs registering again to join.
    NoZones,
    /// The boundary was deleted while the copy was being built; the new file was removed.
    Gone,
    /// The copy could not be built or recorded. The record is unchanged; the reason is given.
    Failed(String),
}

/// The zones file as the backfill names it locally. Its stem is the layer name in the SQL below.
const FETCHED_ZONES: &str = "zones.parquet";
const ZONES_LAYER: &str = "zones";

/// A scratch directory for one boundary's backfill, removed when dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, RegistryError> {
        let dir =
            std::env::temp_dir().join(format!("geo-backfill-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| RegistryError::Store(format!("cannot create {}: {e}", dir.display())))?;
        Ok(Self(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds the joinable copy (`code`, `geometry`) of one boundary registered before it existed,
/// from its zones file, and records it. Every failure is reported as an [`Outcome`], so a batch
/// can carry on past one boundary.
///
/// The record is updated only if it still has no copy, under the same dataset lock `remove`
/// takes. A delete that runs first leaves no row (`Gone`); one that runs after finds the copy
/// and removes it. Either way no file is left behind.
pub async fn backfill_geometry(
    pool: &PgPool,
    store: &dyn FileStore,
    cfg: &RegisterConfig,
    id: &str,
) -> Outcome {
    match rebuild(pool, store, cfg, id).await {
        Ok(outcome) => outcome,
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

async fn rebuild(
    pool: &PgPool,
    store: &dyn FileStore,
    cfg: &RegisterConfig,
    id: &str,
) -> Result<Outcome, RegistryError> {
    let Some(b) = boundary::get(pool, id).await? else {
        return Ok(Outcome::Gone);
    };
    if b.spec.geometry_location.is_some() {
        return Ok(Outcome::AlreadyHad);
    }
    let Some(zones_at) = zones_location(&b.dataset.location) else {
        return Ok(Outcome::NoZones);
    };
    let work = WorkDir::new()?;
    let fetched = work.0.join(FETCHED_ZONES);
    match store.fetch(&zones_at, &fetched).await {
        Ok(()) => {}
        Err(RegistryError::NotFound(_)) => return Ok(Outcome::NoZones),
        Err(e) => return Err(e),
    }

    let rebuilt = work.0.join("boundary-geometry.parquet");
    // The zones file keeps the scratch table's geometry column name (`_geom`), not `geometry`.
    let sql = format!(
        "SELECT CAST({code} AS TEXT) AS code, {GEOM} AS geometry FROM {layer}",
        code = quoted(&b.spec.code_field),
        layer = quoted(ZONES_LAYER),
    );
    boundary_ingest::run_ogr(
        &cfg.ingest,
        vec![
            "-f".into(),
            "Parquet".into(),
            "-dialect".into(),
            "SQLite".into(),
            "-sql".into(),
            sql,
            "-lco".into(),
            "GEOMETRY_ENCODING=WKB".into(),
            "-lco".into(),
            "GEOMETRY_NAME=geometry".into(),
            "-a_srs".into(),
            "EPSG:4326".into(),
            rebuilt.to_string_lossy().into_owned(),
            fetched.to_string_lossy().into_owned(),
        ],
        None,
        "rewriting the zones file as a geometry copy",
        RegistryError::Store,
    )
    .await?;

    let geometry = store_geometry(&rebuilt, &cfg.geometry_dir, id)?;
    let location = geometry.to_string_lossy().into_owned();
    let outcome = match record(pool, id, &location).await {
        Ok(outcome) => outcome,
        Err(e) => Outcome::Failed(e.to_string()),
    };
    if outcome != Outcome::Filled
        && let Err(e) = remove_geometry(&location)
    {
        tracing::warn!(id = %id, error = %e, "could not remove the geometry copy of an unused backfill");
    }
    Ok(outcome)
}

/// Records `location` as the boundary's copy, if it has none, under the dataset row lock.
async fn record(pool: &PgPool, id: &str, location: &str) -> Result<Outcome, RegistryError> {
    let mut tx = pool.begin().await?;
    let locked = sqlx::query("SELECT 1 FROM datasets WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    if locked.is_none() {
        tx.rollback().await?;
        return Ok(Outcome::Gone);
    }
    if !boundary::set_geometry_location(&mut tx, id, location).await? {
        tx.rollback().await?;
        return Ok(Outcome::AlreadyHad);
    }
    tx.commit().await?;
    Ok(Outcome::Filled)
}

/// Backfills every boundary with no copy, one at a time, and reports each outcome. Per-boundary
/// failures are returned as `Failed`; only a failure to list the boundaries is an error.
pub async fn backfill_all(
    pool: &PgPool,
    store: &dyn FileStore,
    cfg: &RegisterConfig,
) -> Result<Vec<(String, Outcome)>, RegistryError> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM boundaries WHERE geometry_location IS NULL ORDER BY id")
            .fetch_all(pool)
            .await?;
    let mut report = Vec::with_capacity(ids.len());
    for id in ids {
        let outcome = backfill_geometry(pool, store, cfg, &id).await;
        report.push((id, outcome));
    }
    Ok(report)
}

/// A SQL identifier, quoted for the GDAL SQLite dialect.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
