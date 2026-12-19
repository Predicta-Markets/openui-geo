//! The join dataset: a registry `table` dataset (`source` postgis, `geometry_ref` to the target
//! boundary) whose decisions are in `match_rows` and whose in-join rows are in `geo_data.match_<id>`.
//!
//! Every write is one transaction. `geo_data` is rewritten from `match_rows` in the same
//! transaction as each change, so the two cannot drift. Table names are built from the server's
//! own join ID (lower-case hex), never from request text.

use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, QueryBuilder, Row};

use crate::boundary;
use crate::geomatch::matcher::{Candidate, MatchRow};
use crate::geomatch::status::{Status, accept_all_eligible, is_tied};
use crate::{Dataset, Kind, NewDataset, RegistryError, Source};

/// The decisions a host can make on a join.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Accept one suggestion.
    Accept { value: String },
    /// Accept every suggestion at or above the threshold that is not a tie.
    AcceptAllAbove { threshold: f64 },
    /// Pick a code of the target boundary for a value.
    Choose { value: String, code: String },
    /// Remove a value from the map. The source data is not touched.
    LeaveOut { value: String },
}

/// Where a join's inputs come from, read from its record.
#[derive(Debug, Clone, PartialEq)]
pub struct JoinMeta {
    pub source: String,
    pub column: String,
    pub boundary: String,
    pub join_key: String,
}

/// The inputs of a new join.
pub struct NewJoin<'a> {
    pub owner: &'a str,
    /// The source dataset; its expiry and pin are copied to the join.
    pub source: &'a Dataset,
    pub column: &'a str,
    pub boundary: &'a str,
    pub join_key: &'a str,
    pub rows: &'a [MatchRow],
}

/// The table of a join: `match_<32 lower-case hex>`, from its `ds_<hex>` ID.
pub fn table_of(join_id: &str) -> String {
    format!("match_{}", &join_id[3..])
}

fn is_match_table(t: &str) -> bool {
    t.len() == 38
        && t.starts_with("match_")
        && t[6..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// True for a dataset record that is a geography join.
pub fn is_join(d: &Dataset) -> bool {
    d.kind == Kind::Table
        && d.source == Source::Postgis
        && d.provenance.get("kind").and_then(Value::as_str) == Some("geo_match")
}

/// The inputs of a join from its record, or `None` when it is not a join.
pub fn meta(d: &Dataset) -> Option<JoinMeta> {
    if !is_join(d) {
        return None;
    }
    let source = d.provenance.get("source")?.as_str()?.to_string();
    let column = d.provenance.get("column")?.as_str()?.to_string();
    let g = d.geometry_ref.as_ref()?;
    Some(JoinMeta {
        source,
        column,
        boundary: g.get("boundary")?.as_str()?.to_string(),
        join_key: g.get("join_key")?.as_str()?.to_string(),
    })
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn candidates_json(c: &[Candidate]) -> Value {
    Value::Array(
        c.iter()
            .map(|c| json!({"code": c.code, "name": c.name, "score": c.score}))
            .collect(),
    )
}

fn candidates_from(v: Value) -> Vec<Candidate> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    Some(Candidate {
                        code: c.get("code")?.as_str()?.to_string(),
                        name: c.get("name").and_then(Value::as_str).map(str::to_string),
                        score: c.get("score")?.as_f64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The join's table name, checked from its registry location (`geo_data.match_<hex>`).
fn table_from_location(location: &str) -> Result<String, RegistryError> {
    location
        .strip_prefix("geo_data.")
        .filter(|t| is_match_table(t))
        .map(str::to_string)
        .ok_or_else(|| {
            RegistryError::Invalid(format!(
                "a geography join must live in geo_data.match_<id>, got {location:?}"
            ))
        })
}

/// Drop a join's table. Called by `remove` in the same transaction as the record's delete.
pub async fn drop_table(conn: &mut PgConnection, d: &Dataset) -> Result<(), RegistryError> {
    let table = table_from_location(&d.location)?;
    sqlx::query(&format!("DROP TABLE IF EXISTS geo_data.{table}"))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn insert_match_rows(
    conn: &mut PgConnection,
    join: &str,
    rows: &[MatchRow],
) -> Result<(), RegistryError> {
    for chunk in rows.chunks(500) {
        let mut qb = QueryBuilder::<Postgres>::new(
            "INSERT INTO match_rows (join_id, source_value, code, confidence, candidates, row_count, status) ",
        );
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(join.to_string())
                .push_bind(r.value.clone())
                .push_bind(r.code.clone())
                .push_bind(r.confidence)
                .push_bind(candidates_json(&r.candidates))
                .push_bind(r.row_count)
                .push_bind(r.status.as_str());
        });
        qb.build().execute(&mut *conn).await?;
    }
    Ok(())
}

/// Fill a join's table from `match_rows`: the rows whose status is in the join.
async fn fill_table(
    conn: &mut PgConnection,
    join: &str,
    table: &str,
    join_key: &str,
) -> Result<(), RegistryError> {
    sqlx::query(&format!(
        "INSERT INTO geo_data.{table} ({key}, match_source_value, match_confidence, match_row_count) \
         SELECT code, source_value, confidence, row_count FROM match_rows \
         WHERE join_id = $1 AND status IN ('auto', 'accepted', 'chosen')",
        key = ident(join_key)
    ))
    .bind(join)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn in_join_count(conn: &mut PgConnection, join: &str) -> Result<i64, RegistryError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM match_rows WHERE join_id = $1 AND status IN ('auto', 'accepted', 'chosen')",
    )
    .bind(join)
    .fetch_one(&mut *conn)
    .await?)
}

/// Create a join: the registry record (checked against the target boundary), its decisions, and
/// its table with the in-join rows, granted to the query role. Returns the new join's ID.
pub async fn create(pool: &PgPool, n: NewJoin<'_>) -> Result<String, RegistryError> {
    let id = format!("ds_{}", uuid::Uuid::new_v4().simple());
    let table = table_of(&id);
    let geometry_ref = json!({"boundary": n.boundary, "join_key": n.join_key});
    let schema = json!({"columns": [
        {"name": n.join_key, "type": "text"},
        {"name": "match_source_value", "type": "text"},
        {"name": "match_confidence", "type": "double"},
        {"name": "match_row_count", "type": "bigint"},
    ]});
    let in_join = n.rows.iter().filter(|r| r.status.in_join()).count() as i64;
    let record = NewDataset {
        id: id.clone(),
        kind: Kind::Table,
        source: Source::Postgis,
        name: format!("{} matched to {}", n.column, n.boundary),
        location: format!("geo_data.{table}"),
        geometry_ref: Some(geometry_ref.clone()),
        crs_source: None,
        schema: schema.clone(),
        provenance: json!({"kind": "geo_match", "source": n.source.id, "column": n.column}),
        owner_host: n.owner.into(),
        expires_at: n.source.expires_at.clone(),
        pinned: n.source.pinned,
        managed: false,
        row_count: Some(in_join),
        extent: None,
        stats: None,
        tiles_path: None,
    };
    let mut tx = pool.begin().await?;
    boundary::validate_join(&mut tx, &geometry_ref, record.kind, &schema, n.owner).await?;
    crate::insert_row(&mut tx, &record).await?;
    insert_match_rows(&mut tx, &id, n.rows).await?;
    sqlx::query(&format!(
        "CREATE TABLE geo_data.{table} ({key} text, match_source_value text, \
         match_confidence double precision, match_row_count bigint)",
        key = ident(n.join_key)
    ))
    .execute(&mut *tx)
    .await?;
    // The server role may not own tables it did not create, so the query role gets an explicit grant.
    sqlx::query(&format!("GRANT SELECT ON geo_data.{table} TO geo_query_ro"))
        .execute(&mut *tx)
        .await?;
    fill_table(&mut tx, &id, &table, n.join_key).await?;
    tx.commit().await?;
    Ok(id)
}

/// The rows of a join, by value.
pub async fn rows(conn: &mut PgConnection, join: &str) -> Result<Vec<MatchRow>, RegistryError> {
    let rs = sqlx::query(
        "SELECT source_value, row_count, status, code, confidence, candidates FROM match_rows \
         WHERE join_id = $1 ORDER BY source_value",
    )
    .bind(join)
    .fetch_all(&mut *conn)
    .await?;
    rs.iter()
        .map(|r| {
            let status: String = r.try_get("status")?;
            let status = Status::parse(&status).ok_or_else(|| {
                sqlx::Error::Decode(format!("unknown match status {status:?}").into())
            })?;
            Ok(MatchRow {
                value: r.try_get("source_value")?,
                row_count: r.try_get("row_count")?,
                status,
                code: r.try_get("code")?,
                confidence: r.try_get("confidence")?,
                candidates: candidates_from(r.try_get("candidates")?),
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()
        .map_err(RegistryError::from)
}

/// Apply one action to the rows in memory. Pure: the caller holds the lock and checks codes.
pub fn apply(rows: &mut [MatchRow], action: &Action) -> Result<(), RegistryError> {
    let find = |rows: &mut [MatchRow], value: &str| -> Result<usize, RegistryError> {
        rows.iter()
            .position(|r| r.value == value)
            .ok_or_else(|| RegistryError::NotFound("no such value in this join".into()))
    };
    match action {
        Action::Accept { value } => {
            let i = find(rows, value)?;
            match rows[i].status {
                Status::Suggested => rows[i].status = Status::Accepted,
                Status::Accepted => {}
                _ => {
                    return Err(RegistryError::Invalid(
                        "that value has no suggestion to accept".into(),
                    ));
                }
            }
        }
        Action::AcceptAllAbove { threshold } => {
            for r in rows.iter_mut() {
                let top: Vec<f64> = r.candidates.iter().take(2).map(|c| c.score).collect();
                if accept_all_eligible(r.status, r.confidence, is_tied(&top), *threshold) {
                    r.status = Status::Accepted;
                }
            }
        }
        Action::Choose { value, code } => {
            let i = find(rows, value)?;
            rows[i].status = Status::Chosen;
            rows[i].code = Some(code.clone());
            rows[i].confidence = None;
        }
        Action::LeaveOut { value } => {
            let i = find(rows, value)?;
            rows[i].status = Status::LeftOut;
        }
    }
    Ok(())
}

/// Apply one action to a join: lock the join, apply, write the changed rows, and rewrite the
/// join's table from `match_rows`. A join the caller does not own is `NotFound`.
pub async fn patch(
    pool: &PgPool,
    join: &str,
    owner: &str,
    action: &Action,
) -> Result<(), RegistryError> {
    let mut tx = pool.begin().await?;
    let locked = sqlx::query(
        "SELECT owner_host, geometry_ref FROM datasets WHERE id = $1 AND kind = 'table' \
         AND provenance ->> 'kind' = 'geo_match' FOR UPDATE",
    )
    .bind(join)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(locked) = locked else {
        return Err(RegistryError::NotFound("no such join".into()));
    };
    let host: String = locked.try_get("owner_host")?;
    if host != owner {
        return Err(RegistryError::NotFound("no such join".into()));
    }
    let geometry_ref: Option<Value> = locked.try_get("geometry_ref")?;
    let join_key = geometry_ref
        .as_ref()
        .and_then(|g| g.get("join_key"))
        .and_then(Value::as_str)
        .ok_or_else(|| RegistryError::Invalid("the join has no join key".into()))?
        .to_string();

    let before = rows(&mut tx, join).await?;
    let mut after = before.clone();
    apply(&mut after, action)?;
    for (b, a) in before.iter().zip(after.iter()) {
        if a != b {
            sqlx::query(
                "UPDATE match_rows SET status = $3, code = $4, confidence = $5 \
                 WHERE join_id = $1 AND source_value = $2",
            )
            .bind(join)
            .bind(&a.value)
            .bind(a.status.as_str())
            .bind(&a.code)
            .bind(a.confidence)
            .execute(&mut *tx)
            .await?;
        }
    }

    let table = table_of(join);
    sqlx::query(&format!("DELETE FROM geo_data.{table}"))
        .execute(&mut *tx)
        .await?;
    fill_table(&mut tx, join, &table, &join_key).await?;
    let count = in_join_count(&mut tx, join).await?;
    sqlx::query("UPDATE datasets SET row_count = $2 WHERE id = $1")
        .bind(join)
        .bind(count)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geomatch::matcher::Candidate;

    fn row(value: &str, status: Status, conf: Option<f64>, scores: &[f64]) -> MatchRow {
        MatchRow {
            value: value.into(),
            row_count: 1,
            status,
            code: Some(format!("C-{value}")),
            confidence: conf,
            candidates: scores
                .iter()
                .enumerate()
                .map(|(i, s)| Candidate {
                    code: format!("C{i}"),
                    name: None,
                    score: *s,
                })
                .collect(),
        }
    }

    #[test]
    fn table_names_come_from_the_join_id() {
        let id = "ds_0123456789abcdef0123456789abcdef";
        assert_eq!(table_of(id), "match_0123456789abcdef0123456789abcdef");
        assert!(is_match_table(&table_of(id)));
        assert!(table_from_location("geo_data.match_0123456789abcdef0123456789abcdef").is_ok());
        assert!(table_from_location("geo_data.wards; DROP TABLE x").is_err());
        assert!(table_from_location("public.match_0123456789abcdef0123456789abcdef").is_err());
    }

    #[test]
    fn accept_moves_a_suggestion_into_the_join_and_refuses_others() {
        let mut rows = vec![
            row("a", Status::Suggested, Some(0.9), &[0.9, 0.5]),
            row("b", Status::Unmatched, None, &[]),
        ];
        apply(&mut rows, &Action::Accept { value: "a".into() }).unwrap();
        assert_eq!(rows[0].status, Status::Accepted);
        assert!(apply(&mut rows, &Action::Accept { value: "b".into() }).is_err());
        assert!(apply(&mut rows, &Action::Accept { value: "zz".into() }).is_err());
    }

    #[test]
    fn accept_all_takes_only_untied_suggestions_at_or_above_the_threshold() {
        let mut rows = vec![
            row("high", Status::Suggested, Some(0.91), &[0.91, 0.5]),
            row("low", Status::Suggested, Some(0.64), &[0.64, 0.5]),
            row("tied", Status::Suggested, Some(1.0), &[1.0, 1.0]),
            row("unmatched", Status::Unmatched, None, &[]),
            row("auto", Status::Auto, Some(1.0), &[1.0]),
        ];
        apply(&mut rows, &Action::AcceptAllAbove { threshold: 0.8 }).unwrap();
        let statuses: Vec<Status> = rows.iter().map(|r| r.status).collect();
        assert_eq!(
            statuses,
            [
                Status::Accepted,
                Status::Suggested,
                Status::Suggested,
                Status::Unmatched,
                Status::Auto
            ]
        );
    }

    #[test]
    fn choose_and_leave_out_change_only_their_row() {
        let mut rows = vec![
            row("a", Status::Unmatched, None, &[]),
            row("b", Status::Suggested, Some(0.7), &[0.7]),
        ];
        apply(
            &mut rows,
            &Action::Choose {
                value: "a".into(),
                code: "KE047001".into(),
            },
        )
        .unwrap();
        assert_eq!(rows[0].status, Status::Chosen);
        assert_eq!(rows[0].code.as_deref(), Some("KE047001"));
        apply(&mut rows, &Action::LeaveOut { value: "b".into() }).unwrap();
        assert_eq!(rows[1].status, Status::LeftOut);
        assert!(!rows[1].status.in_join());
    }
}
