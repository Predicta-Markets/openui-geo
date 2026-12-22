//! Ingest of one boundary file: load it into a scratch table, validate it with fixed SQL, repair
//! invalid geometries and build zoom-banded PMTiles with GDAL.
//!
//! The entry point takes a local path, so a later ingest path (OUG-8) can call it with its own
//! file. Only server-generated names reach SQL as identifiers: the scratch table, and the field
//! names read from the table's own columns. A field name from the request is never concatenated
//! into SQL; it must first be found in that list. The PostGIS password goes to GDAL through
//! `PGPASSWORD`, never on the command line.
//!
//! GDAL opens a file the host chose, with the server's database password in its environment, so
//! the input driver is pinned from the file's extension (`-if`) and never guessed from its
//! content: an OGR VRT (which can name a `PG:` source with its own SQL, or a `/vsicurl/` URL) is
//! never opened. As a second wall, every GDAL run has the VRT drivers skipped and network reads
//! switched off.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::{PgPool, Row};
use tokio::process::Command;

use crate::RegistryError;
use crate::boundary::{self, CodeRow, LIST_LIMIT};

/// Schema of the scratch tables. Created by the migration.
pub const SCRATCH_SCHEMA: &str = "bnd_scratch";
/// Scratch tables older than this are dropped on start-up.
pub const SCRATCH_MAX_AGE_SECS: i64 = 3600;
/// The geometry column of the scratch table. The zones file keeps this name, so the backfill reads it.
pub(crate) const GEOM: &str = "_geom";
const FID: &str = "_fid";

/// How to run GDAL and reach PostGIS.
#[derive(Debug, Clone)]
pub struct IngestConfig {
    /// The database URL the server uses. Its password is passed to GDAL in `PGPASSWORD`.
    pub database_url: String,
    /// The GDAL program, `ogr2ogr` by default. Tests replace it to exercise the timeout.
    pub ogr2ogr: String,
    /// Time allowed for each GDAL run.
    pub timeout: Duration,
}

/// What to check and build from one file.
#[derive(Debug, Clone)]
pub struct IngestSpec {
    pub code_field: String,
    pub name_field: Option<String>,
    /// The parent boundary's ID, and the column of this file that holds the parent's code.
    pub parent: Option<(String, String)>,
    pub min_zoom: i32,
    pub max_zoom: i32,
}

/// The validated file: its codes, its counts and the tiles.
#[derive(Debug, Clone)]
pub struct Ingested {
    pub codes: Vec<CodeRow>,
    pub feature_count: i64,
    pub repaired_count: i32,
    /// The file's own CRS (`EPSG:4326`, or for example `EPSG:32737`, whose geometry was moved to
    /// EPSG:4326), or `None` when the file declares no CRS (WGS 84 is assumed, as for GeoJSON
    /// and GeoParquet files without a CRS).
    pub crs_source: Option<String>,
    /// `[west, south, east, north]` in EPSG:4326.
    pub extent: Option<Vec<f64>>,
    /// The file's non-geometry columns: name and PostgreSQL type.
    pub columns: Vec<(String, String)>,
    /// PMTiles with the code and name attributes, in the work directory.
    pub tiles: PathBuf,
    /// GeoParquet with the code and name attributes and the zone geometry (EPSG:4326), in the
    /// work directory. The stats endpoint reads zone polygons from it.
    pub zones: PathBuf,
    /// GeoParquet with the code (as `code`) and the polygons (as `geometry`), in the work
    /// directory. The joinable copy: DuckDB cannot read the PMTiles.
    pub geometry: PathBuf,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// `t<unix seconds>_<32 hex digits>`: the seconds say when the table was made, for the sweep.
pub fn scratch_table_name(now: i64) -> String {
    format!("t{now}_{}", uuid::Uuid::new_v4().simple())
}

/// The creation time in the name of a scratch table, or `None` for any other name.
pub fn scratch_created_at(name: &str) -> Option<i64> {
    let (secs, hex) = name.strip_prefix('t')?.split_once('_')?;
    let well_formed = hex.len() == 32
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !well_formed || secs.is_empty() || !secs.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    secs.parse().ok()
}

/// A per-request directory, removed when dropped.
#[derive(Debug)]
pub struct WorkDir {
    path: PathBuf,
}

impl WorkDir {
    pub fn create(base: &Path) -> Result<Self, RegistryError> {
        let path = base.join(format!("req-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&path)
            .map_err(|e| RegistryError::Store(format!("creating {}: {e}", path.display())))?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The scratch table, dropped when the ingest ends by any route: success, error, or a cancelled
/// request (the drop spawns the cleanup). A crash skips this; `sweep_scratch` catches those.
struct Scratch {
    pool: PgPool,
    table: String,
    armed: bool,
}

impl Scratch {
    async fn drop_now(mut self) {
        self.armed = false;
        drop_table(&self.pool, &self.table).await;
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.armed
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            let (pool, table) = (self.pool.clone(), self.table.clone());
            handle.spawn(async move { drop_table(&pool, &table).await });
        }
    }
}

async fn drop_table(pool: &PgPool, table: &str) {
    // The name was made by `scratch_table_name`, so quoting it is only a formality.
    let sql = format!("DROP TABLE IF EXISTS {SCRATCH_SCHEMA}.{}", ident(table));
    if let Err(e) = sqlx::query(&sql).execute(pool).await {
        tracing::warn!(table = %table, error = %e, "could not drop scratch table");
    }
}

/// Quotes an identifier. Only used on names that are already known to be real columns.
fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The GDAL connection string and the password, from the database URL.
struct PgTarget {
    dsn: String,
    password: Option<String>,
}

fn pg_target(database_url: &str) -> Result<PgTarget, RegistryError> {
    let url = reqwest::Url::parse(database_url)
        .map_err(|e| RegistryError::Unavailable(format!("database URL: {e}")))?;
    let host = url.host_str().unwrap_or("localhost");
    let port = url.port().unwrap_or(5432);
    let db = url.path().trim_start_matches('/');
    let user = url.username();
    Ok(PgTarget {
        dsn: format!("PG:host={host} port={port} dbname={db} user={user}"),
        password: url.password().map(str::to_string),
    })
}

fn tail_of(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no message");
    line.chars().take(300).collect()
}

/// The GDAL input driver for a boundary file, chosen from its extension only. A file whose
/// extension is not one of these is refused before GDAL sees it.
pub fn input_driver(file: &Path) -> Result<&'static str, RegistryError> {
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "geojson" | "json" => Ok("GeoJSON"),
        "geoparquet" | "parquet" => Ok("Parquet"),
        "gpkg" => Ok("GPKG"),
        "fgb" => Ok("FlatGeobuf"),
        "zip" => Ok("ESRI Shapefile"),
        "kml" => Ok("LIBKML"),
        _ => Err(RegistryError::Invalid(
            "boundary files must be GeoJSON (.geojson, .json), GeoParquet (.parquet, \
             .geoparquet), GeoPackage (.gpkg), FlatGeobuf (.fgb), a zipped Shapefile (.zip) or \
             KML (.kml); name the file with its extension"
                .into(),
        )),
    }
}

/// The path GDAL opens for a boundary file: a zipped Shapefile is read inside the archive.
pub fn input_path(file: &Path) -> String {
    let zipped = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if zipped {
        format!("/vsizip/{}", file.display())
    } else {
        file.to_string_lossy().into_owned()
    }
}

/// Settings for every GDAL run: no VRT drivers, and no reads over the network. geo-server's
/// dataset ingest applies the same settings.
pub const GDAL_ENV: &[(&str, &str)] = &[
    ("GDAL_SKIP", "VRT OGR_VRT"),
    // No extension matches, so `/vsicurl/` and friends refuse every URL.
    ("CPL_VSIL_CURL_ALLOWED_EXTENSIONS", ".openui-geo-no-network"),
    ("GDAL_HTTP_MAX_RETRY", "0"),
    ("GDAL_HTTP_TIMEOUT", "1"),
    ("GDAL_HTTP_CONNECTTIMEOUT", "1"),
    ("OGR_SQLITE_ALLOW_EXTERNAL_ACCESS", "NO"),
];

/// Runs GDAL with a timeout. A run that is too slow is killed (`kill_on_drop`) and reported.
pub(crate) async fn run_ogr(
    cfg: &IngestConfig,
    args: Vec<String>,
    password: Option<&str>,
    what: &str,
    failed: fn(String) -> RegistryError,
) -> Result<(), RegistryError> {
    let mut cmd = Command::new(&cfg.ogr2ogr);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .envs(GDAL_ENV.iter().copied());
    if let Some(pw) = password {
        cmd.env("PGPASSWORD", pw);
    }
    let child = cmd
        .spawn()
        .map_err(|e| RegistryError::Unavailable(format!("cannot start {}: {e}", cfg.ogr2ogr)))?;
    let out = tokio::time::timeout(cfg.timeout, child.wait_with_output())
        .await
        .map_err(|_| {
            RegistryError::Unavailable(format!(
                "{what} took longer than {} seconds and was stopped",
                cfg.timeout.as_secs()
            ))
        })?
        .map_err(|e| RegistryError::Unavailable(format!("{what}: {e}")))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(failed(format!("{what} failed: {}", tail_of(&out.stderr))))
    }
}

fn check_field(label: &str, name: &str, columns: &[(String, String)]) -> Result<(), RegistryError> {
    if columns.iter().any(|(c, _)| c == name) {
        Ok(())
    } else {
        Err(RegistryError::Invalid(format!(
            "field {name:?} is not a column of the file ({label})"
        )))
    }
}

fn list(values: &[String]) -> String {
    values.join(", ")
}

/// Loads one boundary's PMTiles (written by `ingest`) at `zoom` into the scratch table `table`, with
/// the code column and the geometry as in the tiles. Returns the feature count. A GDAL failure is
/// `Unavailable` (503), not a bad request: the file was ours, and the reader is what is missing.
/// The caller drops the table.
pub async fn load_tiles(
    pool: &PgPool,
    cfg: &IngestConfig,
    tiles: &Path,
    table: &str,
    zoom: i32,
) -> Result<i64, RegistryError> {
    let pg = pg_target(&cfg.database_url)?;
    run_ogr(
        cfg,
        vec![
            "-if".into(),
            "PMTiles".into(),
            "-oo".into(),
            format!("ZOOM_LEVEL={zoom}"),
            "-f".into(),
            "PostgreSQL".into(),
            pg.dsn.clone(),
            tiles.to_string_lossy().into_owned(),
            "boundary".into(),
            "-lco".into(),
            format!("SCHEMA={SCRATCH_SCHEMA}"),
            "-nln".into(),
            table.into(),
            "-lco".into(),
            format!("GEOMETRY_NAME={GEOM}"),
            "-lco".into(),
            format!("FID={FID}"),
            "-nlt".into(),
            "PROMOTE_TO_MULTI".into(),
            "-overwrite".into(),
        ],
        pg.password.as_deref(),
        "reading the boundary tiles",
        RegistryError::Unavailable,
    )
    .await?;
    let n: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM {SCRATCH_SCHEMA}.{}",
        ident(table)
    ))
    .fetch_one(pool)
    .await?;
    Ok(n)
}

/// Loads, validates, repairs and tiles one boundary file. The scratch table is dropped on the
/// way out, whatever the outcome. The tiles are left in `work` for the caller to store.
pub async fn ingest(
    pool: &PgPool,
    cfg: &IngestConfig,
    file: &Path,
    spec: &IngestSpec,
    work: &Path,
) -> Result<Ingested, RegistryError> {
    let table = scratch_table_name(now_secs());
    let scratch = Scratch {
        pool: pool.clone(),
        table: table.clone(),
        armed: true,
    };
    let out = ingest_into(pool, cfg, file, spec, work, &table).await;
    scratch.drop_now().await;
    out
}

async fn ingest_into(
    pool: &PgPool,
    cfg: &IngestConfig,
    file: &Path,
    spec: &IngestSpec,
    work: &Path,
    table: &str,
) -> Result<Ingested, RegistryError> {
    let driver = input_driver(file)?;
    let pg = pg_target(&cfg.database_url)?;
    let file_arg = input_path(file);
    run_ogr(
        cfg,
        vec![
            "-if".into(),
            driver.into(),
            "-f".into(),
            "PostgreSQL".into(),
            pg.dsn.clone(),
            file_arg,
            "-lco".into(),
            format!("SCHEMA={SCRATCH_SCHEMA}"),
            "-nln".into(),
            table.into(),
            "-lco".into(),
            format!("GEOMETRY_NAME={GEOM}"),
            "-lco".into(),
            format!("FID={FID}"),
            "-nlt".into(),
            "PROMOTE_TO_MULTI".into(),
        ],
        pg.password.as_deref(),
        "reading the file",
        RegistryError::Invalid,
    )
    .await?;

    let columns: Vec<(String, String)> = sqlx::query(
        "SELECT column_name::text AS name, data_type::text AS ty FROM information_schema.columns \
         WHERE table_schema = $1 AND table_name = $2 AND column_name NOT IN ($3, $4) \
         ORDER BY ordinal_position",
    )
    .bind(SCRATCH_SCHEMA)
    .bind(table)
    .bind(FID)
    .bind(GEOM)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Ok((r.try_get("name")?, r.try_get("ty")?)))
    .collect::<Result<_, sqlx::Error>>()?;

    // Field names come from the request: each must be one of the file's own columns.
    let code = spec.code_field.as_str();
    check_field("code_field", code, &columns)?;
    if let Some(n) = spec.name_field.as_deref() {
        check_field("name_field", n, &columns)?;
    }
    let parent_field = match &spec.parent {
        Some((_, f)) => {
            check_field("parent_code_field", f, &columns)?;
            Some(f.as_str())
        }
        None => None,
    };

    let scratch_table = format!("{SCRATCH_SCHEMA}.{}", ident(table));
    let mut conn = pool.acquire().await?;
    let features: i64 = scalar(&mut conn, &format!("SELECT count(*) FROM {scratch_table}")).await?;
    if features == 0 {
        return Err(RegistryError::Invalid("the file has no features".into()));
    }
    let no_geom: i64 = scalar(
        &mut conn,
        &format!("SELECT count(*) FROM {scratch_table} WHERE {GEOM} IS NULL"),
    )
    .await?;
    if no_geom > 0 {
        return Err(RegistryError::Invalid(format!(
            "{no_geom} features have no geometry"
        )));
    }
    let types: Vec<String> = sqlx::query_scalar(&format!(
        "SELECT DISTINCT GeometryType({GEOM})::text FROM {scratch_table} ORDER BY 1"
    ))
    .fetch_all(&mut *conn)
    .await?;
    if let Some(t) = types
        .iter()
        .find(|t| *t != "POLYGON" && *t != "MULTIPOLYGON")
    {
        return Err(RegistryError::Invalid(format!(
            "boundary geometries must be polygons or multipolygons, found {t}"
        )));
    }
    let srid: Option<i32> = sqlx::query_scalar(
        "SELECT srid FROM geometry_columns WHERE f_table_schema = $1 AND f_table_name = $2 AND f_geometry_column = $3",
    )
    .bind(SCRATCH_SCHEMA)
    .bind(table)
    .bind(GEOM)
    .fetch_optional(&mut *conn)
    .await?;
    let crs_source = match srid.unwrap_or(0) {
        0 => None,
        4326 => Some("EPSG:4326".to_string()),
        other => {
            // Shapefiles and GeoPackages are often in a projected CRS (UTM, Web Mercator):
            // the geometry is moved to WGS 84 here, and the original CRS is kept as metadata.
            sqlx::query(&format!(
                "ALTER TABLE {scratch_table} ALTER COLUMN {g} TYPE geometry(Geometry, 4326) \
                 USING ST_Transform({g}, 4326)",
                g = ident(GEOM)
            ))
            .execute(&mut *conn)
            .await
            .map_err(|e| {
                RegistryError::Invalid(format!(
                    "the boundary file is in EPSG:{other} and could not be moved to EPSG:4326: {e}"
                ))
            })?;
            Some(format!("EPSG:{other}"))
        }
    };

    let blank_codes: i64 = scalar(
        &mut conn,
        &format!(
            "SELECT count(*) FROM {scratch_table} WHERE {c} IS NULL OR btrim({c}::text) = ''",
            c = ident(code)
        ),
    )
    .await?;
    if blank_codes > 0 {
        return Err(RegistryError::Invalid(format!(
            "{blank_codes} features have no value in {code}"
        )));
    }
    let repeated: Vec<String> = sqlx::query_scalar(&format!(
        "SELECT ({c})::text FROM {scratch_table} WHERE {c} IS NOT NULL \
         GROUP BY 1 HAVING count(*) > 1 ORDER BY 1 LIMIT {LIST_LIMIT}",
        c = ident(code)
    ))
    .fetch_all(&mut *conn)
    .await?;
    if !repeated.is_empty() {
        return Err(RegistryError::Invalid(format!(
            "codes must be unique within a boundary; {code} repeats {}",
            list(&repeated)
        )));
    }

    if let (Some((parent_id, _)), Some(pf)) = (&spec.parent, parent_field) {
        let blank_parents: i64 = scalar(
            &mut conn,
            &format!(
                "SELECT count(*) FROM {scratch_table} WHERE {} IS NULL",
                ident(pf)
            ),
        )
        .await?;
        if blank_parents > 0 {
            return Err(RegistryError::Invalid(format!(
                "{blank_parents} features have no value in {pf}, the parent code"
            )));
        }
        let parent_codes: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT DISTINCT ({})::text FROM {scratch_table} WHERE {} IS NOT NULL",
            ident(pf),
            ident(pf)
        ))
        .fetch_all(&mut *conn)
        .await?;
        let missing =
            boundary::unresolved_parent_codes(&mut conn, parent_id, &parent_codes).await?;
        if !missing.is_empty() {
            return Err(RegistryError::Invalid(format!(
                "parent codes do not resolve in {parent_id}: {}",
                list(&missing)
            )));
        }
    }

    // Repair: ST_MakeValid, keeping the polygonal part so the layer stays polygonal.
    let invalid: i64 = scalar(
        &mut conn,
        &format!("SELECT count(*) FROM {scratch_table} WHERE NOT ST_IsValid({GEOM})"),
    )
    .await?;
    if invalid > 0 {
        sqlx::query(&format!(
            "UPDATE {scratch_table} SET {GEOM} = ST_Multi(ST_CollectionExtract(ST_MakeValid({GEOM}), 3)) \
             WHERE NOT ST_IsValid({GEOM})"
        ))
        .execute(&mut *conn)
        .await?;
        let emptied: i64 = scalar(
            &mut conn,
            &format!("SELECT count(*) FROM {scratch_table} WHERE ST_IsEmpty({GEOM})"),
        )
        .await?;
        if emptied > 0 {
            return Err(RegistryError::Invalid(format!(
                "{emptied} features have no area once their geometry is repaired"
            )));
        }
    }
    let repaired_count = i32::try_from(invalid).unwrap_or(i32::MAX);

    let extent_row = sqlx::query(&format!(
        "SELECT ST_XMin(e), ST_YMin(e), ST_XMax(e), ST_YMax(e) FROM (SELECT ST_Extent({GEOM}) AS e FROM {scratch_table}) s"
    ))
    .fetch_one(&mut *conn)
    .await?;
    // All four are NULL when the table is empty, which was ruled out above.
    let extent: Option<Vec<f64>> = (0..4)
        .map(|i| extent_row.try_get::<Option<f64>, _>(i).ok().flatten())
        .collect();

    let name_expr = match spec.name_field.as_deref() {
        Some(n) => format!("({})::text", ident(n)),
        None => "NULL::text".to_string(),
    };
    let parent_expr = match parent_field {
        Some(f) => format!("({})::text", ident(f)),
        None => "NULL::text".to_string(),
    };
    let rows = sqlx::query(&format!(
        "SELECT ({c})::text AS code, {name_expr} AS name, {parent_expr} AS parent_code \
         FROM {scratch_table} ORDER BY 1",
        c = ident(code)
    ))
    .fetch_all(&mut *conn)
    .await?;
    let codes = rows
        .iter()
        .map(|r| {
            Ok(CodeRow {
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                parent_code: r.try_get("parent_code")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    drop(conn);

    // Tiles come from the repaired scratch table, so they match the registered rows.
    let tiles = work.join("boundary.pmtiles");
    let mut select = vec![code.to_string()];
    if let Some(n) = spec.name_field.as_deref() {
        select.push(n.to_string());
    }
    run_ogr(
        cfg,
        vec![
            "-f".into(),
            "PMTiles".into(),
            tiles.to_string_lossy().into_owned(),
            pg.dsn.clone(),
            format!("{SCRATCH_SCHEMA}.{table}"),
            "-nln".into(),
            "boundary".into(),
            // A file without a CRS writes empty tiles unless it is told the CRS (checked above).
            "-a_srs".into(),
            "EPSG:4326".into(),
            "-select".into(),
            select.join(","),
            "-dsco".into(),
            format!("MINZOOM={}", spec.min_zoom),
            "-dsco".into(),
            format!("MAXZOOM={}", spec.max_zoom),
        ],
        pg.password.as_deref(),
        "building the tiles",
        RegistryError::Store,
    )
    .await?;

    // The GeoParquet copy comes from the same repaired scratch table, so it matches the codes.
    let geometry = work.join("boundary-geometry.parquet");
    run_ogr(
        cfg,
        vec![
            "-f".into(),
            "Parquet".into(),
            geometry.to_string_lossy().into_owned(),
            pg.dsn.clone(),
            "-sql".into(),
            format!(
                "SELECT ({c})::text AS code, {GEOM} AS geometry FROM {scratch_table}",
                c = ident(code)
            ),
            "-a_srs".into(),
            "EPSG:4326".into(),
        ],
        pg.password.as_deref(),
        "writing the geometry copy",
        RegistryError::Store,
    )
    .await?;

    // The zone polygons for zonal statistics, from the same repaired table.
    let zones = work.join("zones.parquet");
    run_ogr(
        cfg,
        vec![
            "-f".into(),
            "Parquet".into(),
            zones.to_string_lossy().into_owned(),
            pg.dsn.clone(),
            format!("{SCRATCH_SCHEMA}.{table}"),
            "-nln".into(),
            "boundary".into(),
            "-a_srs".into(),
            "EPSG:4326".into(),
            "-select".into(),
            select.join(","),
        ],
        pg.password.as_deref(),
        "writing the zone geometry",
        RegistryError::Store,
    )
    .await?;

    Ok(Ingested {
        codes,
        feature_count: features,
        repaired_count,
        crs_source,
        extent,
        columns,
        tiles,
        geometry,
        zones,
    })
}

async fn scalar<T>(conn: &mut sqlx::PgConnection, sql: &str) -> Result<T, RegistryError>
where
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Send + Unpin,
{
    Ok(sqlx::query_scalar(sql).fetch_one(conn).await?)
}

/// Drops scratch tables that a crash left behind: any `t<seconds>_<hex>` table older than
/// `SCRATCH_MAX_AGE_SECS`. Returns the names dropped. Runs at start-up, before the listener binds.
pub async fn sweep_scratch(pool: &PgPool) -> Result<Vec<String>, RegistryError> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = $1",
    )
    .bind(SCRATCH_SCHEMA)
    .fetch_all(pool)
    .await?;
    let cutoff = now_secs() - SCRATCH_MAX_AGE_SECS;
    let mut dropped = Vec::new();
    for name in names {
        if scratch_created_at(&name).is_some_and(|created| created < cutoff) {
            drop_table(pool, &name).await;
            dropped.push(name);
        }
    }
    Ok(dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_names_carry_their_creation_time() {
        let name = scratch_table_name(1_700_000_000);
        assert_eq!(scratch_created_at(&name), Some(1_700_000_000));
        assert_eq!(
            scratch_created_at("t1_0123456789abcdef0123456789abcdef"),
            Some(1)
        );
        assert_eq!(scratch_created_at("pcode"), None);
        assert_eq!(
            scratch_created_at("t12_NOTHEX0123456789abcdef0123456789"),
            None
        );
        assert_eq!(
            scratch_created_at("tx_0123456789abcdef0123456789abcdef"),
            None
        );
        assert_eq!(scratch_created_at("t12_0123"), None);
    }

    #[test]
    fn database_url_becomes_a_dsn_without_the_password() {
        let t = pg_target("postgres://geo:s3cret@postgis:5432/geo").unwrap();
        assert_eq!(t.dsn, "PG:host=postgis port=5432 dbname=geo user=geo");
        assert!(!t.dsn.contains("s3cret"));
        assert_eq!(t.password.as_deref(), Some("s3cret"));
    }

    #[test]
    fn the_input_driver_comes_from_the_extension_only() {
        assert_eq!(
            input_driver(Path::new("w/upload.geojson")).unwrap(),
            "GeoJSON"
        );
        assert_eq!(input_driver(Path::new("w/source.JSON")).unwrap(), "GeoJSON");
        assert_eq!(input_driver(Path::new("w/a.parquet")).unwrap(), "Parquet");
        assert_eq!(
            input_driver(Path::new("w/a.geoparquet")).unwrap(),
            "Parquet"
        );
        assert_eq!(input_driver(Path::new("w/a.gpkg")).unwrap(), "GPKG");
        assert_eq!(input_driver(Path::new("w/a.fgb")).unwrap(), "FlatGeobuf");
        assert_eq!(
            input_driver(Path::new("w/a.ZIP")).unwrap(),
            "ESRI Shapefile"
        );
        assert_eq!(input_driver(Path::new("w/a.kml")).unwrap(), "LIBKML");
        for refused in [
            "w/upload",
            "w/a.vrt",
            "w/a.shp",
            "w/a.csv",
            "w/a.sqlite",
            "w/a.kmz",
        ] {
            assert!(input_driver(Path::new(refused)).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_zipped_shapefile_is_read_inside_the_archive() {
        assert_eq!(
            input_path(Path::new("/w/source.zip")),
            "/vsizip//w/source.zip"
        );
        assert_eq!(input_path(Path::new("/w/source.kml")), "/w/source.kml");
    }

    #[test]
    fn identifiers_are_quoted_and_checked_against_the_columns() {
        assert_eq!(ident(r#"pcode"; drop"#), r#""pcode""; drop""#);
        let cols = vec![("pcode".to_string(), "text".to_string())];
        assert!(check_field("code_field", "pcode", &cols).is_ok());
        let m = check_field("code_field", r#"pcode"; drop table datasets; --"#, &cols)
            .unwrap_err()
            .to_string();
        assert!(m.contains("is not a column of the file"), "{m}");
    }
}
