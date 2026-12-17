//! Shared dataset access check: a host reads its own datasets and those granted to it.

use geo_registry::{Dataset, RegistryError};

use crate::app::AppState;
use crate::error::ApiError;

pub fn internal(e: RegistryError) -> ApiError {
    tracing::error!(error = %e, "registry error");
    ApiError::internal()
}

/// Fetch a dataset the host may read, or the 404/403 to answer with.
pub async fn readable(state: &AppState, id: &str, host: &str) -> Result<Dataset, ApiError> {
    let d = geo_registry::get(&state.pool, id)
        .await
        .map_err(internal)?
        .ok_or_else(ApiError::dataset_not_found)?;
    let granted = geo_registry::is_granted(&state.pool, id, host)
        .await
        .map_err(internal)?;
    if geo_registry::can_read(&d, host, granted) {
        Ok(d)
    } else {
        Err(ApiError::forbidden())
    }
}
