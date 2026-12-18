//! Jobs for asynchronous registration (`202` then `GET /v1/jobs/{id}`). Jobs run in-process:
//! a job still `running` when the server starts was lost with the old process and is failed.

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use crate::RegistryError;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Job {
    pub id: String,
    pub host: String,
    /// `running`, `succeeded` or `failed`.
    pub status: String,
    pub dataset_id: Option<String>,
    /// `{ "code", "message", "detail" }` when failed.
    pub error: Option<Value>,
    pub created_at: String,
    pub updated_at: String,
}

/// The columns of a job, as a literal so every query stays a constant string.
macro_rules! job_columns {
    () => {
        r#"id, host, status, dataset_id, error, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS created_at, to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS updated_at"#
    };
}

const CREATE_SQL: &str = concat!(
    "INSERT INTO jobs (id, host, status) VALUES ($1, $2, 'running') RETURNING ",
    job_columns!()
);
const GET_SQL: &str = concat!(
    "SELECT ",
    job_columns!(),
    " FROM jobs WHERE id = $1 AND host = $2"
);

fn from_row(r: &PgRow) -> Result<Job, sqlx::Error> {
    Ok(Job {
        id: r.try_get("id")?,
        host: r.try_get("host")?,
        status: r.try_get("status")?,
        dataset_id: r.try_get("dataset_id")?,
        error: r.try_get("error")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
    })
}

pub async fn create(pool: &PgPool, id: &str, host: &str) -> Result<Job, RegistryError> {
    let row = sqlx::query(CREATE_SQL)
        .bind(id)
        .bind(host)
        .fetch_one(pool)
        .await?;
    Ok(from_row(&row)?)
}

pub async fn finish_ok(pool: &PgPool, id: &str, dataset_id: &str) -> Result<(), RegistryError> {
    sqlx::query(
        "UPDATE jobs SET status = 'succeeded', dataset_id = $2, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(dataset_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn finish_err(
    pool: &PgPool,
    id: &str,
    code: &str,
    message: &str,
    detail: Option<Value>,
) -> Result<(), RegistryError> {
    let error = json!({ "code": code, "message": message, "detail": detail });
    sqlx::query("UPDATE jobs SET status = 'failed', error = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

/// A job, only when `host` started it. Other hosts see nothing.
pub async fn get(pool: &PgPool, id: &str, host: &str) -> Result<Option<Job>, RegistryError> {
    let row = sqlx::query(GET_SQL)
        .bind(id)
        .bind(host)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(from_row).transpose()?)
}

/// Fail every job still `running`. Called once at startup, when no job from before a restart can
/// still be running. Returns how many were failed.
pub async fn fail_interrupted(pool: &PgPool) -> Result<u64, RegistryError> {
    let error = json!({
        "code": "interrupted",
        "message": "The server restarted before this job finished. Upload the file again.",
        "detail": null
    });
    let r = sqlx::query(
        "UPDATE jobs SET status = 'failed', error = $1, updated_at = now() WHERE status = 'running'",
    )
    .bind(error)
    .execute(pool)
    .await?;
    Ok(r.rows_affected())
}
