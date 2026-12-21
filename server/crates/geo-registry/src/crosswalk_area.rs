//! Area-weighted crosswalks from two boundaries' tiles (OUG-31).
//!
//! Each boundary's PMTiles are read by GDAL at the boundary's max zoom into scratch tables. Tile
//! clipping returns one code as several overlapping pieces, so each code is one union of its
//! pieces. Both sides are reprojected to EPSG:6933 (metres) and intersected. For a pair,
//! `overlap` is the intersection area and `weight = overlap / area of the source code`.
//!
//! Only server-generated scratch table names reach SQL through `format!`; they are never taken from
//! a request. Boundary IDs and codes are not spliced into SQL here: codes are read back as rows and
//! written through `crosswalk::insert`, which binds them. The scratch tables are dropped on every
//! path. Results are approximate: the tiles are quantised to the zoom they were read at.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::{PgPool, Row};

use crate::boundary::{self, Boundary};
use crate::boundary_ingest::{self, IngestConfig, SCRATCH_SCHEMA};
use crate::crosswalk::WeightRow;
use crate::{FileStore, RegistryError};

/// Most features one boundary may hold for an area crosswalk. Larger pairs are refused.
pub const MAX_FEATURES: i64 = 20_000;
/// Time allowed for the intersection SQL.
pub const STATEMENT_TIMEOUT_MS: u64 = 60_000;
/// The projection of PMTiles coordinates as GDAL reads them (Web Mercator, metres).
pub const TILE_SRID: u32 = 3857;
/// The equal-area projection used for all areas (metres).
pub const EQUAL_AREA_SRID: u32 = 6933;

/// One side of a pair: the boundary and its tiles on local disk.
pub struct Side<'a> {
    pub boundary: &'a Boundary,
    pub tiles: &'a Path,
}

/// The weights of one pair and the zoom they were read at (the lower of the two max zooms).
#[derive(Debug)]
pub struct Area {
    pub rows: Vec<WeightRow>,
    pub zoom: i32,
}

/// Puts a boundary's tiles on local disk: an `s3://` location is downloaded to `dest` through the
/// store; a local path (tests) is used as it is. The caller's work directory removes `dest`.
pub async fn fetch_tiles(
    store: &dyn FileStore,
    location: &str,
    dest: &Path,
) -> Result<PathBuf, RegistryError> {
    if location.contains("://") {
        // A missing tiles object is a store problem here, not a missing boundary: keep it 503.
        store
            .fetch(location, dest)
            .await
            .map_err(|e| match e {
                RegistryError::NotFound(m) => RegistryError::Unavailable(m),
                other => other,
            })?;
        Ok(dest.to_path_buf())
    } else {
        Ok(PathBuf::from(location))
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Computes the area crosswalk from `from` to `to`. Fails with `Unavailable` when GDAL cannot read
/// the tiles, and with `Invalid` when a side is over [`MAX_FEATURES`].
pub async fn build(
    pool: &PgPool,
    cfg: &IngestConfig,
    from: Side<'_>,
    to: Side<'_>,
) -> Result<Area, RegistryError> {
    let zoom_from = from
        .boundary
        .spec
        .max_zoom
        .unwrap_or(boundary::DEFAULT_MAX_ZOOM);
    let zoom_to = to
        .boundary
        .spec
        .max_zoom
        .unwrap_or(boundary::DEFAULT_MAX_ZOOM);
    let zoom = zoom_from.min(zoom_to);

    let now = now_secs();
    let raw_a = boundary_ingest::scratch_table_name(now);
    let raw_b = boundary_ingest::scratch_table_name(now);
    let units_a = boundary_ingest::scratch_table_name(now);
    let units_b = boundary_ingest::scratch_table_name(now);
    let names = [&raw_a, &raw_b, &units_a, &units_b];

    let out: Result<Vec<WeightRow>, RegistryError> = async {
        let n_a = boundary_ingest::load_tiles(pool, cfg, from.tiles, &raw_a, zoom_from).await?;
        let n_b = boundary_ingest::load_tiles(pool, cfg, to.tiles, &raw_b, zoom_to).await?;
        for (side, n) in [("from", n_a), ("to", n_b)] {
            if n > MAX_FEATURES {
                return Err(RegistryError::Invalid(format!(
                    "the {side} boundary has {n} features; area crosswalks are capped at {MAX_FEATURES} for now"
                )));
            }
        }
        intersect(
            pool,
            &raw_a,
            &raw_b,
            &units_a,
            &units_b,
            from.boundary.spec.code_field.as_str(),
            to.boundary.spec.code_field.as_str(),
        )
        .await
    }
    .await;

    for name in names {
        drop_table(pool, name).await;
    }
    let rows = out?;
    Ok(Area { rows, zoom })
}

async fn drop_table(pool: &PgPool, name: &str) {
    let sql = format!("DROP TABLE IF EXISTS {SCRATCH_SCHEMA}.{}", ident(name));
    if let Err(e) = sqlx::query(&sql).execute(pool).await {
        tracing::warn!(table = %name, error = %e, "could not drop crosswalk scratch table");
    }
}

/// Builds one unit per code from the raw pieces, then the pairwise intersections with their areas.
async fn intersect(
    pool: &PgPool,
    raw_a: &str,
    raw_b: &str,
    units_a: &str,
    units_b: &str,
    code_a: &str,
    code_b: &str,
) -> Result<Vec<WeightRow>, RegistryError> {
    let mut tx = pool.begin().await?;
    sqlx::query(&format!(
        "SET LOCAL statement_timeout = {STATEMENT_TIMEOUT_MS}"
    ))
    .execute(&mut *tx)
    .await?;
    for (raw, units, code) in [(raw_a, units_a, code_a), (raw_b, units_b, code_b)] {
        let sql = format!(
            "CREATE TABLE {SCRATCH_SCHEMA}.{u} AS \
             SELECT ({c})::text AS code, \
                    ST_Union(ST_MakeValid(ST_Transform(ST_SetSRID(_geom, {TILE_SRID}), {EQUAL_AREA_SRID}))) AS geom \
             FROM {SCRATCH_SCHEMA}.{r} GROUP BY 1",
            u = ident(units),
            r = ident(raw),
            c = ident(code),
        );
        sqlx::query(&sql).execute(&mut *tx).await?;
    }
    let sql = format!(
        "SELECT a.code AS from_code, b.code AS to_code, \
                ST_Area(a.geom) AS from_area, \
                ST_Area(ST_Intersection(a.geom, b.geom)) AS overlap \
         FROM {SCRATCH_SCHEMA}.{ua} a JOIN {SCRATCH_SCHEMA}.{ub} b ON ST_Intersects(a.geom, b.geom)",
        ua = ident(units_a),
        ub = ident(units_b),
    );
    let rows = sqlx::query(&sql).fetch_all(&mut *tx).await?;
    tx.commit().await?;

    let mut out = Vec::new();
    for r in rows {
        let from_area: f64 = r.try_get("from_area")?;
        let overlap: f64 = r.try_get("overlap")?;
        // Skip zero, negative and NaN areas (a NaN compares false, so it fails the test too).
        let positive = |v: f64| v.partial_cmp(&0.0) == Some(std::cmp::Ordering::Greater);
        if !positive(from_area) || !positive(overlap) {
            continue;
        }
        out.push(WeightRow {
            from_code: r.try_get("from_code")?,
            to_code: r.try_get("to_code")?,
            weight: overlap / from_area,
            overlap: Some(overlap),
        });
    }
    Ok(out)
}
