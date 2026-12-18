//! Background registration for large uploads: `POST /v1/datasets` answers `202` with a job, and
//! `GET /v1/jobs/{id}` (host-scoped) reports it. Jobs run in this process; see
//! `geo_registry::jobs::fail_interrupted` for what a restart does to them.

use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path, State};
use geo_registry::jobs::Job;
use serde::Serialize;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::Host;
use crate::error::ApiError;
use crate::ingest::{self, RegisterRequest, WorkDir};

/// Start the conversion of an uploaded file as a background task. `work` is kept alive until
/// the task ends, so the temp files exist while GDAL runs.
pub async fn spawn_upload(
    state: AppState,
    req: RegisterRequest,
    work: WorkDir,
    input: PathBuf,
    file_name: String,
) -> Result<String, ApiError> {
    let job_id = format!("job_{}", uuid::Uuid::new_v4().simple());
    let pool = state.pool.clone();
    geo_registry::jobs::create(&pool, &job_id, &req.host)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "registry error");
            ApiError::internal()
        })?;
    let id = job_id.clone();
    tokio::spawn(async move {
        let outcome = ingest::register_upload(&state, &req, &work, &input, &file_name).await;
        let recorded = match outcome {
            Ok(d) => geo_registry::jobs::finish_ok(&pool, &id, &d.id).await,
            Err(e) => {
                geo_registry::jobs::finish_err(&pool, &id, e.code, &e.message, e.detail).await
            }
        };
        if let Err(e) = recorded {
            tracing::error!(job = %id, error = %e, "could not record the job result");
        }
        drop(work);
    });
    Ok(job_id)
}

#[derive(Serialize, ToSchema)]
pub struct JobView {
    pub id: String,
    /// running, succeeded or failed.
    pub status: String,
    pub dataset_id: Option<String>,
    /// Present for a succeeded job: the one-line brief of the dataset.
    pub brief: Option<String>,
    /// `{ code, message, detail }` for a failed job.
    #[schema(value_type = Option<Object>)]
    pub error: Option<serde_json::Value>,
    pub created_at: String,
    pub updated_at: String,
}

/// The status of a registration job this host started.
#[utoipa::path(
    get,
    path = "/v1/jobs/{id}",
    summary = "Get a registration job",
    params(("id" = String, Path, description = "Job ID")),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The job", body = JobView),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
        (status = 404, description = "No such job (also for jobs another host started)", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn get_one(
    State(state): State<AppState>,
    axum::extract::Extension(Host(host)): axum::extract::Extension<Host>,
    Path(id): Path<String>,
) -> Result<Json<JobView>, ApiError> {
    let job: Job = geo_registry::jobs::get(&state.pool, &id, &host)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "registry error");
            ApiError::internal()
        })?
        .ok_or_else(ApiError::job_not_found)?;
    let brief = match job.dataset_id.as_deref() {
        Some(ds) if job.status == "succeeded" => geo_registry::get(&state.pool, ds)
            .await
            .ok()
            .flatten()
            .map(|d| geo_registry::brief::short(&d)),
        _ => None,
    };
    Ok(Json(JobView {
        id: job.id,
        status: job.status,
        dataset_id: job.dataset_id,
        brief,
        error: job.error,
        created_at: job.created_at,
        updated_at: job.updated_at,
    }))
}
