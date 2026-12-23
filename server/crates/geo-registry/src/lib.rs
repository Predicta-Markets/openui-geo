//! Dataset registry: records, per-host visibility, expiry and tiered briefs.
//!
//! This crate runs fixed queries against the registry tables only. It never runs SQL
//! that came from a request (that is `geo-query`'s job), and it never reads dataset rows:
//! brief inputs are stored on the record at registration.

pub mod boundary;
pub mod boundary_fetch;
pub mod boundary_ingest;
pub mod boundary_register;
pub mod brief;
pub mod crosswalk;
pub mod crosswalk_area;
pub mod geomatch;
pub mod jobs;
pub mod s3;

pub use s3::{MANAGED_PREFIX, S3FileStore, S3Settings};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

pub use boundary::{Boundary, BoundarySpec, CodeRow, NewBoundary};

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    /// The request is not valid; the message says what to change. Maps to 400.
    #[error("{0}")]
    Invalid(String),
    /// The change clashes with existing state. Maps to 409.
    #[error("{0}")]
    Conflict(String),
    /// A referenced record does not exist or is not visible to the caller. Maps to 404.
    #[error("{0}")]
    NotFound(String),
    /// A file is larger than the configured limit. Maps to 413.
    #[error("{0}")]
    TooLarge(String),
    /// A dependency is not configured or did not answer in time. Maps to 503.
    #[error("{0}")]
    Unavailable(String),
    /// Managed storage failed. The message is for logs, not for callers.
    #[error("managed storage: {0}")]
    Store(String),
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
    /// Live PostGIS sources: the server-configured connection the dataset is read through.
    pub connection: Option<String>,
    /// Live PostGIS sources: seconds a tile may be cached, when set on the dataset.
    pub max_age: Option<i32>,
    pub created_at: String,
}

impl Dataset {
    /// A PostGIS tile function (OUG-23), as opposed to a table. Recorded in `provenance`.
    pub fn is_postgis_function(&self) -> bool {
        self.provenance
            .get("postgis_object")
            .and_then(Value::as_str)
            == Some("function")
    }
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

/// The dataset columns, optionally qualified with a table alias such as `d.`.
fn columns_of(t: &str) -> String {
    format!(
        "{t}id, {t}kind, {t}source, {t}name, {t}location, {t}tiles_path, {t}geometry_ref, \
         {t}crs_source, {t}schema, {t}provenance, {t}owner_host, \
         to_char({t}expires_at AT TIME ZONE 'UTC', {TS}) AS expires_at, \
         {t}pinned, {t}managed, {t}row_count, {t}extent, {t}stats, {t}connection, {t}max_age, \
         to_char({t}created_at AT TIME ZONE 'UTC', {TS}) AS created_at"
    )
}

fn columns() -> String {
    columns_of("")
}

/// The visibility rule: a host sees datasets it owns and datasets granted to it. Every list
/// and every read goes through this predicate (`d` is the datasets alias, `$1` the host).
pub(crate) const VISIBLE_TO_HOST: &str = "(d.owner_host = $1 OR EXISTS \
     (SELECT 1 FROM dataset_grants g WHERE g.dataset_id = d.id AND g.host = $1))";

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
        connection: r.try_get("connection")?,
        max_age: r.try_get("max_age")?,
        created_at: r.try_get("created_at")?,
    })
}

/// The insert of one dataset row, inside a transaction the caller owns.
pub(crate) async fn insert_row(
    conn: &mut sqlx::PgConnection,
    d: &NewDataset,
) -> Result<Dataset, RegistryError> {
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
        .fetch_one(conn)
        .await?;
    Ok(from_row(&row)?)
}

/// The extra columns of a live PostGIS source (OUG-23).
#[derive(Debug, Clone)]
pub struct LiveSource {
    pub connection: String,
    pub max_age: Option<i32>,
}

/// Register a live PostGIS source. Its `geometry_ref` names the geometry column
/// (`{"column": "geom"}`), not a boundary join, so the join check in `insert` does not apply.
pub async fn insert_live(
    pool: &PgPool,
    d: &NewDataset,
    live: &LiveSource,
) -> Result<Dataset, RegistryError> {
    let mut tx = pool.begin().await?;
    insert_row(&mut tx, d).await?;
    let sql = format!(
        "UPDATE datasets SET connection = $2, max_age = $3 WHERE id = $1 RETURNING {}",
        columns()
    );
    let row = sqlx::query(&sql)
        .bind(&d.id)
        .bind(&live.connection)
        .bind(live.max_age)
        .fetch_one(&mut *tx)
        .await?;
    let out = from_row(&row)?;
    tx.commit().await?;
    Ok(out)
}

pub async fn insert(pool: &PgPool, d: &NewDataset) -> Result<Dataset, RegistryError> {
    let mut tx = pool.begin().await?;
    if let Some(geometry_ref) = &d.geometry_ref {
        boundary::validate_join(&mut tx, geometry_ref, d.kind, &d.schema, &d.owner_host).await?;
    }
    let out = insert_row(&mut tx, d).await?;
    tx.commit().await?;
    Ok(out)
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
        "SELECT {} FROM datasets d WHERE {VISIBLE_TO_HOST} \
         AND ($2::text IS NULL OR d.kind = $2) AND ($3::text IS NULL OR d.owner_host = $3) \
         ORDER BY d.created_at, d.id",
        columns_of("d.")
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

/// Managed file storage: writes the files of a registration, reads registered `s3://` sources,
/// and removes files on delete or expiry. Stores that keep no files use the defaults, which refuse.
#[async_trait::async_trait]
pub trait FileStore: Send + Sync {
    /// Removes the stored files of a managed dataset (`location` and `tiles_path`, when set).
    async fn remove(&self, dataset: &Dataset) -> Result<(), String>;

    /// Stores the local file at `path` under `key` and returns its `s3://` location.
    async fn put(&self, _key: &str, _path: &std::path::Path) -> Result<String, RegistryError> {
        Err(RegistryError::Unavailable(NOT_CONFIGURED.into()))
    }

    /// Copies the object named by an `s3://` location to `dest`.
    async fn fetch(&self, _location: &str, _dest: &std::path::Path) -> Result<(), RegistryError> {
        Err(RegistryError::Unavailable(NOT_CONFIGURED.into()))
    }

    /// As [`FileStore::fetch`], but stops and answers [`RegistryError::TooLarge`] as soon as the object
    /// is over `max_bytes`, leaving no file at `dest`. The default fetches first and checks after.
    async fn fetch_capped(
        &self,
        location: &str,
        dest: &std::path::Path,
        max_bytes: u64,
    ) -> Result<(), RegistryError> {
        self.fetch(location, dest).await?;
        let len = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        if len > max_bytes {
            let _ = std::fs::remove_file(dest);
            return Err(RegistryError::TooLarge(format!(
                "{location} is larger than {max_bytes} bytes"
            )));
        }
        Ok(())
    }

    /// Deletes an object stored by `put`, named by its location.
    async fn remove_location(&self, _location: &str) -> Result<(), RegistryError> {
        Err(RegistryError::Unavailable(NOT_CONFIGURED.into()))
    }

    /// Stores a dataset file under `key`, which must start with [`MANAGED_PREFIX`].
    async fn put_file(&self, _key: &str, _path: &std::path::Path) -> Result<String, String> {
        Err(NO_FILE_STORE.into())
    }

    /// Removes objects by `s3://` location (used to undo a failed registration).
    async fn remove_locations(&self, _locations: &[String]) -> Result<(), String> {
        Ok(())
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

/// Said when a registration needs managed storage that is not configured.
/// What a store that keeps no files answers to `put_file`.
pub const NO_FILE_STORE: &str = "this file store keeps no files";

pub const NOT_CONFIGURED: &str = "managed storage is not configured: set GEO_S3_ENDPOINT_URL, GEO_S3_BUCKET, AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY";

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

/// What `remove` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    /// No such dataset, or (for expiry) it is not expired or is pinned.
    Missing,
    /// A dependent record still needs it; nothing was removed.
    Blocked(Blocker),
}

/// Why a dataset cannot be removed yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    /// A boundary has child boundaries that name it as their parent.
    Children,
    /// A dataset's `geometry_ref` names this boundary.
    Referenced,
}

/// Remove a dataset: its managed file first, then its record, in one transaction.
///
/// The row is locked (`FOR UPDATE`) before the dependency checks, so a child boundary or a
/// new reference cannot land between the check and the delete. The file is removed inside the
/// transaction: if removal fails, the record stays and the caller can retry. With
/// `expired_only`, the row must still be expired and unpinned when it is locked.
pub async fn remove(
    pool: &PgPool,
    store: &dyn FileStore,
    id: &str,
    expired_only: bool,
) -> Result<Removal, RegistryError> {
    let mut tx = pool.begin().await?;
    let cond = if expired_only {
        " AND expires_at IS NOT NULL AND expires_at < now() AND NOT pinned"
    } else {
        ""
    };
    let sql = format!(
        "SELECT {} FROM datasets WHERE id = $1{cond} FOR UPDATE",
        columns()
    );
    let Some(d) = sqlx::query(&sql)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .as_ref()
        .map(from_row)
        .transpose()?
    else {
        return Ok(Removal::Missing);
    };
    let mut geometry: Option<String> = None;
    if d.kind == Kind::Boundary {
        if boundary::has_children(&mut tx, id).await? {
            return Ok(Removal::Blocked(Blocker::Children));
        }
        if !boundary::referenced_by(&mut tx, id).await?.is_empty() {
            return Ok(Removal::Blocked(Blocker::Referenced));
        }
        geometry = sqlx::query_scalar("SELECT geometry_location FROM boundaries WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .flatten();
    }
    if d.managed {
        store.remove(&d).await.map_err(RegistryError::Store)?;
    }
    // The local GeoParquet copy goes after the managed file, inside the transaction: if it cannot
    // be removed, the record stays and the caller can retry.
    if let Some(path) = geometry {
        boundary_register::remove_geometry(&path).map_err(RegistryError::Store)?;
    }
    // A geography join's table goes with its record, in the same transaction; its match rows
    // follow through ON DELETE CASCADE.
    if geomatch::store::is_join(&d) {
        geomatch::store::drop_table(&mut tx, &d).await?;
    }
    sqlx::query("DELETE FROM datasets WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Removal::Removed)
}

/// Remove expired, unpinned datasets. Files are removed only for `managed` rows; if a file
/// cannot be removed the record stays, so the next run retries. Returns the removed IDs.
pub async fn purge_expired(
    pool: &PgPool,
    store: &dyn FileStore,
) -> Result<Vec<String>, RegistryError> {
    let mut removed = Vec::new();
    for id in expired_ids(pool).await? {
        match remove(pool, store, &id, true).await {
            Ok(Removal::Removed) => removed.push(id),
            Ok(Removal::Blocked(b)) => {
                tracing::info!(id = %id, blocker = ?b, "expired dataset still needed; keeping it");
            }
            Ok(Removal::Missing) => {}
            Err(RegistryError::Store(e)) => {
                tracing::warn!(id = %id, error = %e, "could not remove managed file; keeping record");
            }
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}
