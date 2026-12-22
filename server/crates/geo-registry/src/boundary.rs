//! Boundary catalog: reference geographies (ADM levels, ZCTAs, census tracts, H3) with standard codes.
//!
//! A boundary is a dataset of kind `boundary` with one row in `boundaries` and one row per code in
//! `boundary_codes`, so codes are unique within one boundary set. Hosts supply the data; this module
//! validates the metadata and writes the registration. Every query here is fixed SQL (rule 3).

use std::collections::BTreeSet;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};

use crate::{Dataset, Kind, NewDataset, RegistryError, Source, VISIBLE_TO_HOST};

pub const CODE_SYSTEMS: [&str; 4] = ["pcode", "geoid", "h3", "custom"];
pub const DEFAULT_MIN_ZOOM: i32 = 0;
pub const DEFAULT_MAX_ZOOM: i32 = 12;
pub const MAX_ZOOM: i32 = 22;
/// Most offending values listed in one error message.
pub const LIST_LIMIT: usize = 20;
const ID_MAX: usize = 100;
const FIELD_MAX: usize = 63;
const TEXT_MAX: usize = 200;
const UNIT_MAX: usize = 32;
const BRIEF_MAX: usize = 300;

/// The boundary-specific columns of one registration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoundarySpec {
    /// The column that holds the code, for example `pcode`.
    pub code_field: String,
    /// `pcode`, `geoid`, `h3` or `custom`.
    pub code_system: String,
    /// `adm0` to `adm5`, `zcta`, `tract`, `h3:<resolution>` or `custom`.
    pub level: String,
    /// The parent boundary ID, when this geography sits inside another.
    pub parent: Option<String>,
    /// The column in this file that holds the parent's code.
    pub parent_code_field: Option<String>,
    /// The version of the boundary, also the suffix of the ID (`bnd_ke_adm3_2022` has 2022).
    pub vintage: String,
    /// The column that holds the display name, for labels.
    pub name_field: Option<String>,
    /// Singular noun for one unit, for example `ward`. Briefs say `units` when unset.
    pub unit_label: Option<String>,
    /// Who published the data, for attribution.
    pub source_name: String,
    /// The licence the data is published under. Required.
    pub licence: String,
    pub min_zoom: Option<i32>,
    pub max_zoom: Option<i32>,
    /// Invalid geometries repaired with `ST_MakeValid` at registration.
    pub repaired_count: i32,
    /// Local GeoParquet copy of the polygons (code and geometry), used by spatial joins. Set by
    /// geo-server at registration; a request cannot supply it. `None` for boundaries registered
    /// before the copy existed.
    #[serde(default, skip_deserializing)]
    pub geometry_location: Option<String>,
}

/// One registered boundary: the dataset record plus its boundary columns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Boundary {
    pub dataset: Dataset,
    pub spec: BoundarySpec,
}

/// What a caller supplies to register a boundary. `dataset.kind` must be `Boundary` and its
/// source `Pmtiles`; `dataset.managed` is true because geo-server stores the tiles.
#[derive(Debug, Clone)]
pub struct NewBoundary {
    pub dataset: NewDataset,
    pub spec: BoundarySpec,
}

/// One code of a boundary: the code, its display name and its parent's code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRow {
    pub code: String,
    pub name: Option<String>,
    pub parent_code: Option<String>,
}

/// The GADM message. GADM's licence allows non-commercial use only.
pub const GADM_MESSAGE: &str = "GADM data is licensed for non-commercial use only, so geo-server \
does not register it. Use a boundary set published under a licence that allows commercial use.";

pub fn validate_vintage(vintage: &str) -> Result<(), RegistryError> {
    if vintage.is_empty()
        || vintage.len() > 16
        || !vintage
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err(RegistryError::Invalid(format!(
            "vintage must be 1 to 16 lowercase letters or digits, for example 2022; got {vintage:?}"
        )));
    }
    Ok(())
}

/// `bnd_<name>_<vintage>`: lowercase letters, digits and underscores, ending in the vintage.
pub fn validate_id(id: &str, vintage: &str) -> Result<(), RegistryError> {
    if !id.starts_with("bnd_") {
        return Err(RegistryError::Invalid(format!(
            "boundary id must start with bnd_, got {id:?}"
        )));
    }
    if id.len() > ID_MAX
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(RegistryError::Invalid(format!(
            "boundary id may use only lowercase letters, digits and underscores (up to {ID_MAX} characters), got {id:?}"
        )));
    }
    let suffix = format!("_{vintage}");
    if !id.ends_with(&suffix) || id.len() <= "bnd_".len() + suffix.len() {
        return Err(RegistryError::Invalid(format!(
            "boundary id must end with _{vintage}, its vintage, for example bnd_ke_adm3_{vintage}; got {id:?}"
        )));
    }
    Ok(())
}

/// Normalise a level to `adm0`..`adm5`, `zcta`, `tract`, `h3:<resolution>` or `custom`.
pub fn normalise_level(raw: &str) -> Result<String, RegistryError> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(n) = s.strip_prefix("adm")
        && n.len() == 1
        && n.bytes().all(|b| (b'0'..=b'5').contains(&b))
    {
        return Ok(s);
    }
    if matches!(s.as_str(), "zcta" | "tract" | "custom") {
        return Ok(s);
    }
    if let Some(res) = s.strip_prefix("h3:")
        && let Ok(r) = res.parse::<u8>()
        && r <= 15
    {
        return Ok(format!("h3:{r}"));
    }
    Err(RegistryError::Invalid(format!(
        "level must be adm0 to adm5, zcta, tract, h3:<resolution> or custom, got {raw:?}"
    )))
}

/// True when the text mentions GADM, ignoring case, spaces and punctuation (`G-A-D-M`, `gadm .org`).
fn mentions_gadm(s: &str) -> bool {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
        .contains("gadm")
}

/// Refuses GADM in either the source or the licence, and a missing licence. GADM is checked
/// first, so a GADM source with no licence gets the GADM message.
pub fn reject_licence(source: &str, licence: &str) -> Result<(), RegistryError> {
    if mentions_gadm(source) || mentions_gadm(licence) {
        return Err(RegistryError::Invalid(GADM_MESSAGE.into()));
    }
    if licence.trim().is_empty() {
        return Err(RegistryError::Invalid(
            "licence is required: name the licence the boundary data is published under, for example CC-BY-4.0."
                .into(),
        ));
    }
    Ok(())
}

fn validate_field(label: &str, name: &str) -> Result<(), RegistryError> {
    if name.is_empty() || name.len() > FIELD_MAX || name.chars().any(char::is_control) {
        return Err(RegistryError::Invalid(format!(
            "{label} must be a field name of 1 to {FIELD_MAX} characters, got {name:?}"
        )));
    }
    Ok(())
}

fn validate_text(label: &str, value: &str) -> Result<(), RegistryError> {
    if value.trim().is_empty() {
        return Err(RegistryError::Invalid(format!("{label} is required")));
    }
    if value.chars().count() > TEXT_MAX {
        return Err(RegistryError::Invalid(format!(
            "{label} must be at most {TEXT_MAX} characters"
        )));
    }
    Ok(())
}

fn validate_unit_label(unit: &str) -> Result<(), RegistryError> {
    let ok = !unit.is_empty()
        && unit.len() <= UNIT_MAX
        && unit.starts_with(|c: char| c.is_ascii_alphabetic())
        && unit
            .chars()
            .all(|c| c.is_ascii_alphabetic() || c == ' ' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(RegistryError::Invalid(format!(
            "unit_label must be a short singular noun such as ward, got {unit:?}"
        )))
    }
}

/// Check and normalise the metadata of one boundary. Fills in the zoom defaults.
pub fn validate_spec(id: &str, spec: &mut BoundarySpec) -> Result<(), RegistryError> {
    validate_vintage(&spec.vintage)?;
    validate_id(id, &spec.vintage)?;
    spec.level = normalise_level(&spec.level)?;
    if !CODE_SYSTEMS.contains(&spec.code_system.as_str()) {
        return Err(RegistryError::Invalid(format!(
            "code_system must be one of {}, got {:?}",
            CODE_SYSTEMS.join(", "),
            spec.code_system
        )));
    }
    validate_field("code_field", &spec.code_field)?;
    if let Some(f) = spec.name_field.as_deref() {
        validate_field("name_field", f)?;
    }
    match (&spec.parent, &spec.parent_code_field) {
        (Some(p), Some(f)) => {
            if !p.starts_with("bnd_") {
                return Err(RegistryError::Invalid(format!(
                    "parent must be a boundary id starting with bnd_, got {p:?}"
                )));
            }
            validate_field("parent_code_field", f)?;
        }
        (Some(_), None) => {
            return Err(RegistryError::Invalid(
                "parent_code_field is required when a parent boundary is set".into(),
            ));
        }
        (None, Some(_)) => {
            return Err(RegistryError::Invalid(
                "parent_code_field needs a parent boundary".into(),
            ));
        }
        (None, None) => {}
    }
    if let Some(u) = spec.unit_label.as_deref() {
        validate_unit_label(u)?;
    }
    reject_licence(&spec.source_name, &spec.licence)?;
    validate_text("source", &spec.source_name)?;
    validate_text("licence", &spec.licence)?;
    let min = *spec.min_zoom.get_or_insert(DEFAULT_MIN_ZOOM);
    let max = *spec.max_zoom.get_or_insert(DEFAULT_MAX_ZOOM);
    if !(0..=MAX_ZOOM).contains(&min) || !(0..=MAX_ZOOM).contains(&max) || min > max {
        return Err(RegistryError::Invalid(format!(
            "zoom must be 0 to {MAX_ZOOM}, and min_zoom must not exceed max_zoom; got {min} to {max}"
        )));
    }
    Ok(())
}

/// Codes that appear more than once, sorted, at most `LIST_LIMIT`.
pub fn duplicate_codes(codes: &[CodeRow]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut dup = BTreeSet::new();
    for c in codes {
        if !seen.insert(c.code.as_str()) {
            dup.insert(c.code.clone());
        }
    }
    dup.into_iter().take(LIST_LIMIT).collect()
}

/// Parent codes that are not codes of `parent`, sorted, at most `LIST_LIMIT`.
pub async fn unresolved_parent_codes(
    conn: &mut PgConnection,
    parent: &str,
    parent_codes: &[String],
) -> Result<Vec<String>, RegistryError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT p.code FROM unnest($2::text[]) AS p(code) \
         WHERE NOT EXISTS (SELECT 1 FROM boundary_codes bc WHERE bc.boundary_id = $1 AND bc.code = p.code) \
         ORDER BY p.code LIMIT $3",
    )
    .bind(parent)
    .bind(parent_codes)
    .bind(LIST_LIMIT as i64)
    .fetch_all(conn)
    .await?)
}

/// Checks a dataset's `geometry_ref` (`{"boundary": "<id>", "join_key": "<column>"}`) against the
/// boundary catalog. Structural only: no data value is read (value matching is a follow-up).
///
/// Projections follow the projection contract: their own join column is always `feature_id`, and
/// `join_key` names the boundary's code field. A projection may instead join to a vector or points
/// dataset (`{"dataset_id": "<id>", "join_key": "<column>"}`); `POST /v1/projections` has already
/// matched every `feature_id` against that dataset's file, so there is nothing to check here.
///
/// The boundary's row is locked `FOR SHARE` for the rest of the caller's transaction, so a
/// concurrent removal of the boundary waits for this registration, and cannot slip in between.
pub async fn validate_join(
    conn: &mut PgConnection,
    geometry_ref: &serde_json::Value,
    kind: Kind,
    schema: &serde_json::Value,
    owner_host: &str,
) -> Result<(), RegistryError> {
    if kind == Kind::Projection
        && geometry_ref.get("boundary").is_none()
        && geometry_ref
            .get("dataset_id")
            .is_some_and(|v| v.is_string())
        && geometry_ref.get("join_key").is_some_and(|v| v.is_string())
    {
        return Ok(());
    }
    let (Some(boundary_id), Some(join_key)) = (
        geometry_ref.get("boundary").and_then(|v| v.as_str()),
        geometry_ref.get("join_key").and_then(|v| v.as_str()),
    ) else {
        return Err(RegistryError::Invalid(
            "geometry_ref must be {\"boundary\": \"<boundary id>\", \"join_key\": \"<column>\"}"
                .into(),
        ));
    };
    let row = sqlx::query(
        "SELECT d.owner_host, b.code_field FROM datasets d JOIN boundaries b ON b.id = d.id \
         WHERE d.id = $1 FOR SHARE OF d",
    )
    .bind(boundary_id)
    .fetch_optional(&mut *conn)
    .await?;
    // Unknown and invisible read the same, so existence is not leaked.
    let not_found = || RegistryError::NotFound("no such boundary".into());
    let Some(row) = row else {
        return Err(not_found());
    };
    let owner: String = row.try_get("owner_host")?;
    let code_field: String = row.try_get("code_field")?;
    if owner != owner_host {
        let granted: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM dataset_grants WHERE dataset_id = $1 AND host = $2)",
        )
        .bind(boundary_id)
        .bind(owner_host)
        .fetch_one(&mut *conn)
        .await?;
        if !granted {
            return Err(not_found());
        }
    }
    if join_key != code_field {
        return Err(RegistryError::Invalid(format!(
            "join_key must be the boundary's code field {code_field}, got {join_key:?}"
        )));
    }
    let column = if kind == Kind::Projection {
        "feature_id"
    } else {
        join_key
    };
    let in_schema = schema
        .get("columns")
        .and_then(|c| c.as_array())
        .is_some_and(|cols| {
            cols.iter()
                .any(|c| c.get("name").and_then(|n| n.as_str()) == Some(column))
        });
    if !in_schema {
        return Err(RegistryError::Invalid(format!(
            "join_key {column:?} is not a column of the dataset"
        )));
    }
    Ok(())
}

/// The codes of one boundary, sorted.
pub async fn codes_of(pool: &PgPool, id: &str) -> Result<Vec<String>, RegistryError> {
    Ok(
        sqlx::query_scalar("SELECT code FROM boundary_codes WHERE boundary_id = $1 ORDER BY code")
            .bind(id)
            .fetch_all(pool)
            .await?,
    )
}

/// True when `coarse` is an ancestor of `fine` along `boundaries.parent` (at least one step up).
pub async fn is_ancestor(pool: &PgPool, fine: &str, coarse: &str) -> Result<bool, RegistryError> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE up(id) AS (\
            SELECT parent FROM boundaries WHERE id = $1 \
            UNION ALL \
            SELECT b.parent FROM up JOIN boundaries b ON b.id = up.id WHERE up.id IS NOT NULL\
         ) SELECT EXISTS (SELECT 1 FROM up WHERE id = $2)",
    )
    .bind(fine)
    .bind(coarse)
    .fetch_one(pool)
    .await?)
}

/// The parent link of every code of `fine` up to the ancestor `coarse`, as `(from_code, to_code)`
/// pairs. The links are composed along `boundaries.parent`, so a chain of 2 to 4 levels gives the
/// code of `coarse` each fine code rolls up into. Codes whose chain stops short of `coarse` give no
/// pair, so the caller compares the count with the fine codes before it trusts the sums.
pub async fn parent_links(
    pool: &PgPool,
    fine: &str,
    coarse: &str,
) -> Result<Vec<(String, String)>, RegistryError> {
    let rows = sqlx::query(
        "WITH RECURSIVE up(from_code, cur_code, cur_boundary) AS (\
            SELECT bc.code, bc.parent_code, b.parent \
            FROM boundary_codes bc JOIN boundaries b ON b.id = bc.boundary_id \
            WHERE bc.boundary_id = $1 \
            UNION ALL \
            SELECT up.from_code, bc.parent_code, pb.parent \
            FROM up \
            JOIN boundary_codes bc ON bc.boundary_id = up.cur_boundary AND bc.code = up.cur_code \
            JOIN boundaries pb ON pb.id = up.cur_boundary \
            WHERE up.cur_boundary <> $2 \
         ) SELECT DISTINCT from_code, cur_code FROM up WHERE cur_boundary = $2 ORDER BY from_code",
    )
    .bind(fine)
    .bind(coarse)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|r| Ok((r.try_get("from_code")?, r.try_get("cur_code")?)))
        .collect()
}

/// True when some boundary names `id` as its parent.
pub async fn has_children(conn: &mut PgConnection, id: &str) -> Result<bool, RegistryError> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM boundaries WHERE parent = $1)")
            .bind(id)
            .fetch_one(conn)
            .await?,
    )
}

/// IDs of datasets whose `geometry_ref` names boundary `id`, at most `LIST_LIMIT`.
pub async fn referenced_by(
    conn: &mut PgConnection,
    id: &str,
) -> Result<Vec<String>, RegistryError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM datasets WHERE geometry_ref ->> 'boundary' = $1 ORDER BY id LIMIT $2",
    )
    .bind(id)
    .bind(LIST_LIMIT as i64)
    .fetch_all(conn)
    .await?)
}

const BOUNDARY_COLUMNS: &str = "b.code_field, b.code_system, b.level, b.parent, b.parent_code_field, \
     b.vintage, b.name_field, b.unit_label, b.source_name, b.licence, b.min_zoom, b.max_zoom, \
     b.repaired_count, b.geometry_location";

fn select_columns() -> String {
    format!("{}, {BOUNDARY_COLUMNS}", crate::columns_of("d."))
}

fn from_row(r: &PgRow) -> Result<Boundary, RegistryError> {
    Ok(Boundary {
        dataset: crate::from_row(r)?,
        spec: BoundarySpec {
            code_field: r.try_get("code_field")?,
            code_system: r.try_get("code_system")?,
            level: r.try_get("level")?,
            parent: r.try_get("parent")?,
            parent_code_field: r.try_get("parent_code_field")?,
            vintage: r.try_get("vintage")?,
            name_field: r.try_get("name_field")?,
            unit_label: r.try_get("unit_label")?,
            source_name: r.try_get("source_name")?,
            licence: r.try_get("licence")?,
            min_zoom: r.try_get("min_zoom")?,
            max_zoom: r.try_get("max_zoom")?,
            repaired_count: r.try_get("repaired_count")?,
            geometry_location: r.try_get("geometry_location")?,
        },
    })
}

/// One boundary, with no visibility check. Callers must check visibility.
pub async fn get(pool: &PgPool, id: &str) -> Result<Option<Boundary>, RegistryError> {
    let sql = format!(
        "SELECT {} FROM datasets d JOIN boundaries b ON b.id = d.id WHERE d.id = $1",
        select_columns()
    );
    let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
    row.as_ref().map(from_row).transpose()
}

/// Boundaries `host` owns or has been granted, in registration order.
pub async fn list(pool: &PgPool, host: &str) -> Result<Vec<Boundary>, RegistryError> {
    let sql = format!(
        "SELECT {} FROM datasets d JOIN boundaries b ON b.id = d.id \
         WHERE {VISIBLE_TO_HOST} ORDER BY d.created_at, d.id",
        select_columns()
    );
    let rows = sqlx::query(&sql).bind(host).fetch_all(pool).await?;
    rows.iter().map(from_row).collect()
}

/// Register a boundary and its codes in one transaction.
///
/// Checks the metadata, duplicate codes and parent resolution before writing. A duplicate ID
/// is a conflict; a parent that does not exist (or was removed meanwhile) is not found.
/// Sets `geometry_location` on a boundary that has none (registered before the copy existed).
/// Runs in the caller's transaction, after the caller has locked the dataset row. Returns whether
/// a row changed: `false` when the column is already set or the boundary is gone.
pub async fn set_geometry_location(
    conn: &mut PgConnection,
    id: &str,
    path: &str,
) -> Result<bool, RegistryError> {
    let done = sqlx::query(
        "UPDATE boundaries SET geometry_location = $2 WHERE id = $1 AND geometry_location IS NULL",
    )
    .bind(id)
    .bind(path)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

pub async fn insert(
    pool: &PgPool,
    nb: &NewBoundary,
    codes: &[CodeRow],
) -> Result<Boundary, RegistryError> {
    let id = nb.dataset.id.clone();
    if nb.dataset.kind != Kind::Boundary || nb.dataset.source != Source::Pmtiles {
        return Err(RegistryError::Invalid(
            "a boundary is registered as kind boundary, served from pmtiles".into(),
        ));
    }
    let mut spec = nb.spec.clone();
    validate_spec(&id, &mut spec)?;
    if codes.is_empty() {
        return Err(RegistryError::Invalid(
            "the boundary file has no features".into(),
        ));
    }
    let empty = codes.iter().filter(|c| c.code.trim().is_empty()).count();
    if empty > 0 {
        return Err(RegistryError::Invalid(format!(
            "{empty} features have an empty code in {}",
            spec.code_field
        )));
    }
    let dup = duplicate_codes(codes);
    if let Some(first) = dup.first() {
        return Err(RegistryError::Invalid(format!(
            "code {first:?} appears more than once in {}; codes must be unique within a boundary ({} duplicated)",
            spec.code_field,
            dup.len()
        )));
    }

    let mut tx = pool.begin().await?;
    if let Some(parent) = spec.parent.clone() {
        // Lock the parent's dataset row, as `remove` does, so a delete of the parent cannot
        // pass its child check while this child is being inserted.
        let exists = sqlx::query(
            "SELECT 1 FROM datasets d JOIN boundaries b ON b.id = d.id WHERE d.id = $1 FOR SHARE OF d",
        )
        .bind(&parent)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
        if !exists {
            return Err(RegistryError::NotFound("no such boundary".into()));
        }
        let parent_field = spec.parent_code_field.clone().unwrap_or_default();
        if codes.iter().any(|c| c.parent_code.is_none()) {
            return Err(RegistryError::Invalid(format!(
                "every feature needs a parent code in {parent_field} when a parent boundary is set"
            )));
        }
        let parent_codes: Vec<String> =
            codes.iter().filter_map(|c| c.parent_code.clone()).collect();
        let missing = unresolved_parent_codes(&mut tx, &parent, &parent_codes).await?;
        if !missing.is_empty() {
            return Err(RegistryError::Invalid(format!(
                "parent codes do not resolve in {parent}: {}",
                missing.join(", ")
            )));
        }
    }
    finish(pool, tx, nb, &spec, codes).await
}

async fn finish(
    pool: &PgPool,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    nb: &NewBoundary,
    spec: &BoundarySpec,
    codes: &[CodeRow],
) -> Result<Boundary, RegistryError> {
    let id = nb.dataset.id.as_str();
    match crate::insert_row(&mut tx, &nb.dataset).await {
        Ok(_) => {}
        Err(RegistryError::Db(e)) if is_unique_violation(&e, "datasets_pkey") => {
            return Err(RegistryError::Conflict(format!(
                "{id} is already registered"
            )));
        }
        Err(e) => return Err(e),
    }
    let written = sqlx::query(
        "INSERT INTO boundaries (id, code_field, code_system, level, parent, parent_code_field, vintage, \
         name_field, unit_label, source_name, licence, min_zoom, max_zoom, repaired_count, geometry_location) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
    )
    .bind(id)
    .bind(&spec.code_field)
    .bind(&spec.code_system)
    .bind(&spec.level)
    .bind(&spec.parent)
    .bind(&spec.parent_code_field)
    .bind(&spec.vintage)
    .bind(&spec.name_field)
    .bind(&spec.unit_label)
    .bind(&spec.source_name)
    .bind(&spec.licence)
    .bind(spec.min_zoom)
    .bind(spec.max_zoom)
    .bind(spec.repaired_count)
    .bind(&spec.geometry_location)
    .execute(&mut *tx)
    .await;
    if let Err(e) = written {
        if is_fk_violation(&e, "boundaries_parent_fkey") {
            return Err(RegistryError::NotFound("no such boundary".into()));
        }
        return Err(e.into());
    }

    let names: Vec<Option<String>> = codes.iter().map(|c| c.name.clone()).collect();
    let parents: Vec<Option<String>> = codes.iter().map(|c| c.parent_code.clone()).collect();
    let values: Vec<String> = codes.iter().map(|c| c.code.clone()).collect();
    sqlx::query(
        "INSERT INTO boundary_codes (boundary_id, code, name, parent_code) \
         SELECT $1, c.code, c.name, c.parent_code FROM unnest($2::text[], $3::text[], $4::text[]) \
         AS c(code, name, parent_code)",
    )
    .bind(id)
    .bind(&values)
    .bind(&names)
    .bind(&parents)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    get(pool, id)
        .await?
        .ok_or_else(|| RegistryError::Invalid(format!("{id} vanished after registration")))
}

fn is_unique_violation(e: &sqlx::Error, constraint: &str) -> bool {
    e.as_database_error()
        .is_some_and(|d| d.is_unique_violation() && d.constraint() == Some(constraint))
}

fn is_fk_violation(e: &sqlx::Error, constraint: &str) -> bool {
    e.as_database_error()
        .is_some_and(|d| d.is_foreign_key_violation() && d.constraint() == Some(constraint))
}

/// The one-line brief: `bnd_ke_adm3_2022: 1,450 wards, code=pcode, parent=bnd_ke_adm2_2022`.
/// Counts come from the stored row count; no boundary rows are read.
pub fn brief_line(b: &Boundary) -> String {
    let unit = b.spec.unit_label.as_deref();
    let count = match b.dataset.row_count {
        Some(n) => format!("{} {}", thousands(n), noun(unit, n == 1)),
        None => noun(unit, false),
    };
    let parent = b.spec.parent.as_deref().unwrap_or("none");
    let line = format!(
        "{}: {count}, code={}, parent={parent}",
        b.dataset.id, b.spec.code_field
    );
    line.chars().take(BRIEF_MAX).collect()
}

/// The catalog's display title for a level: the plural of its unit label, sentence case, such as
/// `Wards` or `Counties`. Falls back to `Units` when no unit label is set.
pub fn level_title(b: &Boundary) -> String {
    let plural = noun(b.spec.unit_label.as_deref(), false);
    let mut chars = plural.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => plural,
    }
}

fn noun(unit: Option<&str>, singular: bool) -> String {
    match (unit, singular) {
        (Some(u), true) => u.to_string(),
        (Some(u), false) => plural(u),
        (None, true) => "unit".into(),
        (None, false) => "units".into(),
    }
}

fn plural(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    if let Some(stem) = lower.strip_suffix('y')
        && !stem.is_empty()
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        return format!("{}ies", &word[..word.len() - 1]);
    }
    if lower.ends_with(['s', 'x', 'z']) || lower.ends_with("ch") || lower.ends_with("sh") {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// One code of a boundary with the names that a value may match: the matcher's input.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundaryName {
    pub code: String,
    pub name: Option<String>,
    pub parent_code: Option<String>,
    pub alt_names: Vec<String>,
}

/// The alt names of a code: a JSON array of strings. Anything else means none.
fn alt_list(v: Option<serde_json::Value>) -> Vec<String> {
    match v {
        Some(serde_json::Value::Array(a)) => a
            .into_iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

/// Every code of a boundary with its names, sorted by code. The only read of names for matching.
pub async fn names_of(pool: &PgPool, id: &str) -> Result<Vec<BoundaryName>, RegistryError> {
    let rows = sqlx::query(
        "SELECT code, name, parent_code, alt_names FROM boundary_codes \
         WHERE boundary_id = $1 ORDER BY code",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(BoundaryName {
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                parent_code: r.try_get("parent_code")?,
                alt_names: alt_list(r.try_get("alt_names")?),
            })
        })
        .collect()
}

/// Codes of a boundary whose code or name contains `q` (case-insensitive), at most `limit`, sorted
/// by code. Without `q`, the first codes. For the picker: the codes come from the boundary, never
/// from a model.
pub async fn search_codes(
    pool: &PgPool,
    id: &str,
    q: Option<&str>,
    limit: i64,
) -> Result<Vec<BoundaryName>, RegistryError> {
    let pattern = q.map(|q| {
        let escaped = q
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    });
    let rows = sqlx::query(
        "SELECT code, name, parent_code, alt_names FROM boundary_codes \
         WHERE boundary_id = $1 AND ($2::text IS NULL OR code ILIKE $2 ESCAPE '\\' OR name ILIKE $2 ESCAPE '\\') \
         ORDER BY code LIMIT $3",
    )
    .bind(id)
    .bind(pattern)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(BoundaryName {
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                parent_code: r.try_get("parent_code")?,
                alt_names: alt_list(r.try_get("alt_names")?),
            })
        })
        .collect()
}

/// True when the boundary has this code.
pub async fn has_code(pool: &PgPool, id: &str, code: &str) -> Result<bool, RegistryError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM boundary_codes WHERE boundary_id = $1 AND code = $2)",
    )
    .bind(id)
    .bind(code)
    .fetch_one(pool)
    .await?)
}
