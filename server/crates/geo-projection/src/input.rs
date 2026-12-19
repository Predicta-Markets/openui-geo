//! The request body of `POST /v1/projections`. The `register_projection` agent tool (OUG-15)
//! uses the same type, so the two surfaces cannot drift.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterProjectionInput {
    /// Where the host published the file. Required until upload exists (OUG-8).
    #[serde(default)]
    pub url: Option<String>,
    /// Upload is not supported yet. Present only to give a clear error.
    #[serde(default)]
    pub upload: Option<Value>,
    pub geometry_ref: GeometryRef,
    /// The column of the geometry_ref dataset that `feature_id` joins to.
    pub join_key: String,
    /// The unit of `value`, `low` and `high`, for example `people`.
    pub units: String,
    #[serde(default)]
    pub ttl_days: Option<u32>,
    #[serde(default)]
    pub pinned: Option<bool>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryRef {
    pub dataset_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provenance {
    /// The method and its name, for display and audit. geo-server does not run it.
    pub method: String,
    #[serde(default = "empty_object")]
    pub parameters: Value,
    #[serde(default = "empty_object")]
    pub input_dataset_versions: Value,
    /// The host's conversation or run reference.
    #[serde(default)]
    pub run_reference: Option<String>,
}

fn empty_object() -> Value {
    Value::Object(Default::default())
}

impl RegisterProjectionInput {
    /// Checks that need no lookup. Returns the first problem as a sentence.
    pub fn check_shape(&self) -> Result<(), String> {
        if self.upload.as_ref().is_some_and(|v| !v.is_null()) {
            return Err("upload is not supported yet; send a url".into());
        }
        if self.url.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err("url is required".into());
        }
        if self.geometry_ref.dataset_id.trim().is_empty() {
            return Err("geometry_ref.dataset_id is required".into());
        }
        if self.join_key.trim().is_empty() {
            return Err("join_key is required".into());
        }
        if self.units.trim().is_empty() {
            return Err("units is required".into());
        }
        if self.provenance.method.trim().is_empty() {
            return Err("provenance.method is required".into());
        }
        if self.ttl_days == Some(0) {
            return Err("ttl_days must be at least 1".into());
        }
        Ok(())
    }
}
