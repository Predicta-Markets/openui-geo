//! `/v1/llm/*`: the prompt fragment and tool definitions a host gives its LLM.

use axum::extract::Query;
use axum::http::{HeaderName, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use geo_llm::CONTRACT_VERSION;
use geo_llm::prompt::fragment;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::ApiError;

#[derive(Deserialize, IntoParams)]
pub struct PromptQuery {
    /// Comma-separated component names, for example `GeoMap,VectorLayer,MapLegend`.
    pub components: Option<String>,
}

/// The prompt fragment for the named map components, as plain text. The same inputs always give
/// the same bytes, so hosts can cache it as a prompt prefix.
#[utoipa::path(
    get,
    path = "/v1/llm/prompt",
    summary = "Prompt fragment for map components",
    params(PromptQuery),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Plain-text fragment. X-Contract-Version names the contract it was built from.", content_type = "text/plain"),
        (status = 400, description = "No components, or an unknown name", body = crate::error::ErrorEnvelope),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorEnvelope),
    )
)]
pub async fn prompt(Query(q): Query<PromptQuery>) -> Result<Response, ApiError> {
    let names: Vec<String> = q
        .components
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let text = fragment(&names).map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (
                HeaderName::from_static("x-contract-version"),
                HeaderValue::from_static(CONTRACT_VERSION),
            ),
        ],
        text,
    )
        .into_response())
}
