//! Crosswalk registry: weights that move values from one boundary to another (OUG-31).
//!
//! A crosswalk is a set of `(from_code, to_code, weight, overlap)` rows between two boundaries.
//! `weight` is the share of the source code that lands in the target code (the source is the
//! normaliser, as in HUD ZIP-to-ZCTA files). `overlap` is the intersection area and is present for
//! area crosswalks only; `mean` reaggregation needs it. Every query here is fixed SQL with bound
//! parameters (rule 3): no request text reaches SQL.
//!
//! Crosswalks are owned by the host that registered them. A crosswalk is readable by its owner only.

use serde::Serialize;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use std::collections::{BTreeMap, HashSet};

use crate::RegistryError;
use crate::boundary::LIST_LIMIT;

pub const WEIGHTS: [&str; 3] = ["area", "population", "custom"];
/// Most weight rows one crosswalk may hold.
pub const MAX_ROWS: usize = 500_000;
/// A source code's weights may sum to at most this (float slack included).
pub const SUM_TOLERANCE: f64 = 1e-6;
const ID_MAX: usize = 100;

const GET_SQL: &str = "SELECT id, owner_host, from_boundary, to_boundary, weights, approximate, zoom, \
     to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at \
     FROM crosswalks WHERE id = $1";
const FIND_LATEST_SQL: &str = "SELECT id, owner_host, from_boundary, to_boundary, weights, approximate, zoom, \
     to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at \
     FROM crosswalks WHERE owner_host = $1 AND from_boundary = $2 AND to_boundary = $3 AND weights = $4 \
     ORDER BY created_at DESC, id DESC LIMIT 1";
const WEIGHTS_SQL: &str = "SELECT from_code, to_code, weight, overlap FROM crosswalk_weights \
     WHERE crosswalk_id = $1 ORDER BY from_code, to_code LIMIT $2";
const KNOWN_CODES_SQL: &str =
    "SELECT code FROM boundary_codes WHERE boundary_id = $1 AND code = ANY($2)";
const INSERT_HEADER_SQL: &str = "INSERT INTO crosswalks \
     (id, owner_host, from_boundary, to_boundary, weights, approximate, zoom) \
     VALUES ($1, $2, $3, $4, $5, $6, $7)";
const INSERT_ROWS_SQL: &str = "INSERT INTO crosswalk_weights \
     (crosswalk_id, from_code, to_code, weight, overlap) \
     SELECT $1, * FROM UNNEST($2::text[], $3::text[], $4::float8[], $5::float8[])";

/// One registered crosswalk.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Crosswalk {
    pub id: String,
    pub owner_host: String,
    pub from_boundary: String,
    pub to_boundary: String,
    pub weights: String,
    pub approximate: bool,
    pub zoom: Option<i32>,
    pub created_at: String,
}

/// One weight row: the share of `from_code` that lands in `to_code`, and the overlap area if known.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightRow {
    pub from_code: String,
    pub to_code: String,
    pub weight: f64,
    pub overlap: Option<f64>,
}

/// What a caller supplies to register a crosswalk. `rows` are checked by [`insert`].
#[derive(Debug, Clone)]
pub struct NewCrosswalk {
    pub id: String,
    pub owner_host: String,
    pub from_boundary: String,
    pub to_boundary: String,
    pub weights: String,
    pub approximate: bool,
    pub zoom: Option<i32>,
    pub rows: Vec<WeightRow>,
}

/// The label a reaggregated layer carries, from the weighting. Labels are data, for the map to show.
pub fn label(weights: &str) -> &'static str {
    match weights {
        "population" => "Estimated (population-weighted)",
        "custom" => "Estimated (custom weights)",
        _ => "Estimated (area-weighted)",
    }
}

/// `cw_<name>`: lowercase letters, digits and underscores.
pub fn validate_id(id: &str) -> Result<(), RegistryError> {
    if !id.starts_with("cw_")
        || id.len() <= 3
        || id.len() > ID_MAX
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(RegistryError::Invalid(format!(
            "crosswalk id must start with cw_ and use lowercase letters, digits and underscores, got {id:?}"
        )));
    }
    Ok(())
}

/// A fresh crosswalk ID.
pub fn new_id() -> String {
    format!("cw_{}", uuid::Uuid::new_v4().simple())
}

/// The weighting names a crosswalk may carry.
pub fn validate_weights(weights: &str) -> Result<(), RegistryError> {
    if WEIGHTS.contains(&weights) {
        Ok(())
    } else {
        Err(RegistryError::Invalid(format!(
            "weights must be area, population or custom, got {weights:?}"
        )))
    }
}

/// Checks the rows without the database: finite, non-negative values, no repeated pair, and no
/// source whose weights sum above 1 (the server never normalises a host's file).
pub fn validate_rows(rows: &[WeightRow]) -> Result<(), RegistryError> {
    if rows.len() > MAX_ROWS {
        return Err(RegistryError::TooLarge(format!(
            "a crosswalk holds at most {MAX_ROWS} rows; this one has {}",
            rows.len()
        )));
    }
    let mut seen = HashSet::new();
    let mut sums: BTreeMap<&str, f64> = BTreeMap::new();
    for r in rows {
        if !r.weight.is_finite() || r.weight < 0.0 {
            return Err(RegistryError::Invalid(format!(
                "weight for {} -> {} must be a finite number of zero or more, got {}",
                r.from_code, r.to_code, r.weight
            )));
        }
        if let Some(o) = r.overlap
            && (!o.is_finite() || o < 0.0)
        {
            return Err(RegistryError::Invalid(format!(
                "overlap for {} -> {} must be a finite number of zero or more",
                r.from_code, r.to_code
            )));
        }
        if !seen.insert((r.from_code.as_str(), r.to_code.as_str())) {
            return Err(RegistryError::Invalid(format!(
                "the pair {} -> {} appears more than once",
                r.from_code, r.to_code
            )));
        }
        *sums.entry(r.from_code.as_str()).or_insert(0.0) += r.weight;
    }
    let over: Vec<String> = sums
        .iter()
        .filter(|(_, s)| **s > 1.0 + SUM_TOLERANCE)
        .take(LIST_LIMIT)
        .map(|(c, s)| format!("{c} ({s:.6})"))
        .collect();
    if !over.is_empty() {
        return Err(RegistryError::Invalid(format!(
            "weights of each source code must sum to at most 1; too large: {}",
            over.join(", ")
        )));
    }
    Ok(())
}

/// The codes in `codes` that are not in `boundary`, at most `LIST_LIMIT` of them.
pub async fn unknown_codes(
    pool: &PgPool,
    boundary: &str,
    codes: &[String],
) -> Result<Vec<String>, RegistryError> {
    let mut wanted: Vec<String> = codes.to_vec();
    wanted.sort();
    wanted.dedup();
    let known: HashSet<String> = sqlx::query_scalar(KNOWN_CODES_SQL)
        .bind(boundary)
        .bind(&wanted)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
    Ok(wanted
        .into_iter()
        .filter(|c| !known.contains(c))
        .take(LIST_LIMIT)
        .collect())
}

/// Register a crosswalk and its rows in one transaction. The codes must exist in their boundaries
/// and the rows must pass [`validate_rows`]. The boundaries must already be visible to the caller
/// (checked by the server).
pub async fn insert(pool: &PgPool, nc: &NewCrosswalk) -> Result<Crosswalk, RegistryError> {
    validate_id(&nc.id)?;
    validate_weights(&nc.weights)?;
    validate_rows(&nc.rows)?;
    if let Some(z) = nc.zoom
        && !(0..=22).contains(&z)
    {
        return Err(RegistryError::Invalid(format!(
            "zoom must be between 0 and 22, got {z}"
        )));
    }
    let from_codes: Vec<String> = nc.rows.iter().map(|r| r.from_code.clone()).collect();
    let to_codes: Vec<String> = nc.rows.iter().map(|r| r.to_code.clone()).collect();
    let missing_from = unknown_codes(pool, &nc.from_boundary, &from_codes).await?;
    if !missing_from.is_empty() {
        return Err(RegistryError::Invalid(format!(
            "source codes are not in {}: {}",
            nc.from_boundary,
            missing_from.join(", ")
        )));
    }
    let missing_to = unknown_codes(pool, &nc.to_boundary, &to_codes).await?;
    if !missing_to.is_empty() {
        return Err(RegistryError::Invalid(format!(
            "target codes are not in {}: {}",
            nc.to_boundary,
            missing_to.join(", ")
        )));
    }

    let mut tx = pool.begin().await?;
    sqlx::query(INSERT_HEADER_SQL)
        .bind(&nc.id)
        .bind(&nc.owner_host)
        .bind(&nc.from_boundary)
        .bind(&nc.to_boundary)
        .bind(&nc.weights)
        .bind(nc.approximate)
        .bind(nc.zoom)
        .execute(&mut *tx)
        .await?;
    if !nc.rows.is_empty() {
        let weights: Vec<f64> = nc.rows.iter().map(|r| r.weight).collect();
        let overlaps: Vec<Option<f64>> = nc.rows.iter().map(|r| r.overlap).collect();
        sqlx::query(INSERT_ROWS_SQL)
            .bind(&nc.id)
            .bind(&from_codes)
            .bind(&to_codes)
            .bind(&weights)
            .bind(&overlaps)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    get(pool, &nc.id)
        .await?
        .ok_or_else(|| RegistryError::Store("crosswalk vanished after insert".into()))
}

fn from_row(r: &PgRow) -> Result<Crosswalk, sqlx::Error> {
    Ok(Crosswalk {
        id: r.try_get("id")?,
        owner_host: r.try_get("owner_host")?,
        from_boundary: r.try_get("from_boundary")?,
        to_boundary: r.try_get("to_boundary")?,
        weights: r.try_get("weights")?,
        approximate: r.try_get("approximate")?,
        zoom: r.try_get("zoom")?,
        created_at: r.try_get("created_at")?,
    })
}

/// One crosswalk, with no visibility check. Callers must check [`can_read`].
pub async fn get(pool: &PgPool, id: &str) -> Result<Option<Crosswalk>, RegistryError> {
    let row = sqlx::query(GET_SQL).bind(id).fetch_optional(pool).await?;
    Ok(row.as_ref().map(from_row).transpose()?)
}

/// The newest crosswalk `owner` registered for this boundary pair and weighting, if any.
pub async fn find_latest(
    pool: &PgPool,
    owner: &str,
    from: &str,
    to: &str,
    weights: &str,
) -> Result<Option<Crosswalk>, RegistryError> {
    let row = sqlx::query(FIND_LATEST_SQL)
        .bind(owner)
        .bind(from)
        .bind(to)
        .bind(weights)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(from_row).transpose()?)
}

/// Up to `limit` weight rows of one crosswalk, in code order.
pub async fn weights_of(
    pool: &PgPool,
    id: &str,
    limit: i64,
) -> Result<Vec<WeightRow>, RegistryError> {
    let rows = sqlx::query(WEIGHTS_SQL)
        .bind(id)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    rows.iter()
        .map(|r| {
            Ok(WeightRow {
                from_code: r.try_get("from_code")?,
                to_code: r.try_get("to_code")?,
                weight: r.try_get("weight")?,
                overlap: r.try_get("overlap")?,
            })
        })
        .collect::<Result<_, sqlx::Error>>()
        .map_err(RegistryError::from)
}

/// A crosswalk is readable by the host that registered it.
pub fn can_read(cw: &Crosswalk, host: &str) -> bool {
    cw.owner_host == host
}
