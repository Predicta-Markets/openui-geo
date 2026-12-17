//! Dataset registry: records, per-host visibility, expiry and tiered briefs.
//!
//! This crate runs fixed queries against the registry tables only. It never runs SQL
//! that came from a request (that is `geo-query`'s job), and it never reads dataset rows:
//! brief inputs are stored on the record at registration.

pub mod brief;
pub mod jobs;
pub mod s3;

pub use s3::{MANAGED_PREFIX, S3FileStore};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Vector,
    Points,
    Raster,
    Table,
    Projection,
    Boundary,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Vector => "vector",
            Kind::Points => "points",
            Kind::Raster => "raster",
            Kind::Table => "table",
            Kind::Projection => "projection",
            Kind::Boundary => "boundary",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "vector" => Kind::Vector,
            "points" => Kind::Points,
            "raster" => Kind::Raster,
            "table" => Kind::Table,
            "projection" => Kind::Projection,
            "boundary" => Kind::Boundary,
            _ => return None,
        })
    }
    /// The ID prefix a dataset of this kind must have.
    pub fn id_prefix(self) -> &'static str {
        match self {
            Kind::Projection => "proj_",
            Kind::Boundary => "bnd_",
            _ => "ds_",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Duckdb,
    Postgis,
    Titiler,
    Pmtiles,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Duckdb => "duckdb",
            Source::Postgis => "postgis",
            Source::Titiler => "titiler",
            Source::Pmtiles => "pmtiles",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "duckdb" => Source::Duckdb,
            "postgis" => Source::Postgis,
            "titiler" => Source::Titiler,
            "pmtiles" => Source::Pmtiles,
            _ => return None,
        })
    }
}

/// One registered dataset. Timestamps are RFC 3339 strings in UTC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    pub id: String,
    pub kind: Kind,
    pub source: Source,
    pub name: String,
    pub location: String,
    /// Stored PMTiles companion (drawing tiles) of a converted vector dataset.
    pub tiles_path: Option<String>,
    pub geometry_ref: Option<Value>,
    pub crs_source: Option<String>,
    pub schema: Value,
    pub provenance: Value,
    pub owner_host: String,
    pub expires_at: Option<String>,
    pub pinned: bool,
    pub managed: bool,
    pub row_count: Option<i64>,
    pub extent: Option<Vec<f64>>,
    pub stats: Option<Value>,
    pub created_at: String,
}

/// What a caller supplies to register a dataset.
#[derive(Debug, Clone)]
pub struct NewDataset {
    pub id: String,
    pub kind: Kind,
    pub source: Source,
    pub name: String,
    pub location: String,
    pub tiles_path: Option<String>,
    pub geometry_ref: Option<Value>,
    pub crs_source: Option<String>,
    pub schema: Value,
    pub provenance: Value,
    pub owner_host: String,
    /// RFC 3339 timestamp.
    pub expires_at: Option<String>,
    pub pinned: bool,
    pub managed: bool,
    pub row_count: Option<i64>,
    pub extent: Option<Vec<f64>>,
    pub stats: Option<Value>,
}

const TS: &str = r#"'YYYY-MM-DD"T"HH24:MI:SS"Z"'"#;

fn columns() -> String {
    format!(
        "id, kind, source, name, location, tiles_path, geometry_ref, crs_source, schema, provenance, \
         owner_host, to_char(expires_at AT TIME ZONE 'UTC', {TS}) AS expires_at, pinned, managed, \
         row_count, extent, stats, to_char(created_at AT TIME ZONE 'UTC', {TS}) AS created_at"
    )
}

fn from_row(r: &PgRow) -> Result<Dataset, sqlx::Error> {
    let bad = |what: &str, v: String| sqlx::Error::Decode(format!("unknown {what} {v:?}").into());
    let kind: String = r.try_get("kind")?;
    let source: String = r.try_get("source")?;
    Ok(Dataset {
        id: r.try_get("id")?,
        kind: Kind::parse(&kind).ok_or_else(|| bad("kind", kind))?,
        source: Source::parse(&source).ok_or_else(|| bad("source", source))?,
        name: r.try_get("name")?,
        location: r.try_get("location")?,
        tiles_path: r.try_get("tiles_path")?,
        geometry_ref: r.try_get("geometry_ref")?,
        crs_source: r.try_get("crs_source")?,
        schema: r.try_get("schema")?,
        provenance: r.try_get("provenance")?,
        owner_host: r.try_get("owner_host")?,
        expires_at: r.try_get("expires_at")?,
        pinned: r.try_get("pinned")?,
        managed: r.try_get("managed")?,
        row_count: r.try_get("row_count")?,
        extent: r.try_get("extent")?,
        stats: r.try_get("stats")?,
        created_at: r.try_get("created_at")?,
    })
}

pub async fn insert(pool: &PgPool, d: &NewDataset) -> Result<Dataset, RegistryError> {
    if !d.id.starts_with(d.kind.id_prefix()) {
        return Err(RegistryError::Invalid(format!(
            "a {} dataset id must start with {}",
            d.kind.as_str(),
            d.kind.id_prefix()
        )));
    }
    let sql = format!(
        "INSERT INTO datasets (id, kind, source, name, location, tiles_path, geometry_ref, crs_source, schema, \
         provenance, owner_host, expires_at, pinned, managed, row_count, extent, stats) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::timestamptz,$13,$14,$15,$16,$17) RETURNING {}",
        columns()
    );
    let row = sqlx::query(&sql)
        .bind(&d.id)
        .bind(d.kind.as_str())
        .bind(d.source.as_str())
        .bind(&d.name)
        .bind(&d.location)
        .bind(&d.tiles_path)
        .bind(&d.geometry_ref)
        .bind(&d.crs_source)
        .bind(&d.schema)
        .bind(&d.provenance)
        .bind(&d.owner_host)
        .bind(&d.expires_at)
        .bind(d.pinned)
        .bind(d.managed)
        .bind(d.row_count)
        .bind(&d.extent)
        .bind(&d.stats)
        .fetch_one(pool)
        .await?;
    Ok(from_row(&row)?)
}

/// Fetch a record without any visibility check. Callers must check `can_read`.
pub async fn get(pool: &PgPool, id: &str) -> Result<Option<Dataset>, RegistryError> {
    let sql = format!("SELECT {} FROM datasets WHERE id = $1", columns());
    let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
    Ok(row.as_ref().map(from_row).transpose()?)
}

/// Datasets `host` owns or has been granted. `owner` narrows to one owning host.
pub async fn list(
    pool: &PgPool,
    host: &str,
    kind: Option<Kind>,
    owner: Option<&str>,
) -> Result<Vec<Dataset>, RegistryError> {
    let sql = format!(
        "SELECT {} FROM datasets d WHERE (d.owner_host = $1 OR EXISTS \
         (SELECT 1 FROM dataset_grants g WHERE g.dataset_id = d.id AND g.host = $1)) \
         AND ($2::text IS NULL OR d.kind = $2) AND ($3::text IS NULL OR d.owner_host = $3) \
         ORDER BY d.created_at, d.id",
        columns()
    );
    let rows = sqlx::query(&sql)
        .bind(host)
        .bind(kind.map(Kind::as_str))
        .bind(owner)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(from_row).collect::<Result<_, _>>()?)
}

/// True when `host` owns the dataset or has a grant on it.
pub fn can_read(d: &Dataset, host: &str, granted: bool) -> bool {
    d.owner_host == host || granted
}

pub async fn is_granted(pool: &PgPool, id: &str, host: &str) -> Result<bool, RegistryError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM dataset_grants WHERE dataset_id = $1 AND host = $2)",
    )
    .bind(id)
    .bind(host)
    .fetch_one(pool)
    .await?)
}

pub async fn grant(pool: &PgPool, id: &str, host: &str) -> Result<(), RegistryError> {
    sqlx::query(
        "INSERT INTO dataset_grants (dataset_id, host) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(host)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete(pool: &PgPool, id: &str) -> Result<bool, RegistryError> {
    let r = sqlx::query("DELETE FROM datasets WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(r.rows_affected() > 0)
}

pub async fn set_pinned(
    pool: &PgPool,
    id: &str,
    pinned: bool,
) -> Result<Option<Dataset>, RegistryError> {
    let sql = format!(
        "UPDATE datasets SET pinned = $2 WHERE id = $1 RETURNING {}",
        columns()
    );
    let row = sqlx::query(&sql)
        .bind(id)
        .bind(pinned)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(from_row).transpose()?)
}

/// Why a remote object could not be copied to a local file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetError {
    /// The object is larger than the caller's byte cap.
    TooLarge,
    Failed(String),
}

/// Stored files of managed datasets: removal on delete and expiry, and the object writes and reads
/// that registration needs. Stores that keep no files use the defaults, which refuse.
#[async_trait::async_trait]
pub trait FileStore: Send + Sync {
    /// Remove the managed files of a dataset (`location` and `tiles_path`, when set).
    async fn remove(&self, dataset: &Dataset) -> Result<(), String>;

    /// Store the local file at `path` under `key` and return its `s3://` location.
    /// Remove objects by `s3://` location (used to undo a failed registration).
    async fn remove_locations(&self, _locations: &[String]) -> Result<(), String> {
        Ok(())
    }

    async fn put_file(&self, _key: &str, _path: &std::path::Path) -> Result<String, String> {
        Err("this file store keeps no files".into())
    }

    /// Copy the object at `location` (an `s3://` URL) into `path`. Fails when it is larger than
    /// `max_bytes`; the partial file is then removed by the caller's temp directory.
    async fn get_to_file(
        &self,
        _location: &str,
        _path: &std::path::Path,
        _max_bytes: u64,
    ) -> Result<u64, GetError> {
        Err(GetError::Failed(
            "this file store cannot read objects".into(),
        ))
    }
}

/// A store that only logs, used until managed storage exists.
pub struct LoggingFileStore;

#[async_trait::async_trait]
impl FileStore for LoggingFileStore {
    async fn remove(&self, dataset: &Dataset) -> Result<(), String> {
        tracing::info!(id = %dataset.id, location = %dataset.location, "managed file removal requested");
        Ok(())
    }
}

/// An RFC 3339 UTC timestamp `days` from now, computed by the database clock.
pub async fn expires_in_days(pool: &PgPool, days: u32) -> Result<String, RegistryError> {
    Ok(sqlx::query_scalar(&format!(
        "SELECT to_char((now() + make_interval(days => $1)) AT TIME ZONE 'UTC', {TS})"
    ))
    .bind(days as i32)
    .fetch_one(pool)
    .await?)
}

/// IDs of unpinned datasets whose `expires_at` is in the past.
pub async fn expired_ids(pool: &PgPool) -> Result<Vec<String>, RegistryError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM datasets WHERE expires_at IS NOT NULL AND expires_at < now() AND NOT pinned ORDER BY id",
    )
    .fetch_all(pool)
    .await?)
}

/// Remove expired, unpinned datasets. Files are removed only for `managed` rows; if a file
/// cannot be removed the record stays, so the next run retries. Returns the removed IDs.
pub async fn purge_expired(
    pool: &PgPool,
    store: &dyn FileStore,
) -> Result<Vec<String>, RegistryError> {
    let mut removed = Vec::new();
    for id in expired_ids(pool).await? {
        let Some(d) = get(pool, &id).await? else {
            continue;
        };
        if d.managed
            && let Err(e) = store.remove(&d).await
        {
            tracing::warn!(id = %id, error = %e, "could not remove managed file; keeping record");
            continue;
        }
        // Re-check in the delete: a pin may have landed since the select.
        let r =
            sqlx::query("DELETE FROM datasets WHERE id = $1 AND NOT pinned AND expires_at < now()")
                .bind(&id)
                .execute(pool)
                .await?;
        if r.rows_affected() > 0 {
            removed.push(id);
        }
    }
    Ok(removed)
}
