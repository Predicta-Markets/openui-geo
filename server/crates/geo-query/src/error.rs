//! Errors of the guarded query path, each with a stable code for the API error envelope.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    #[error("{0}")]
    Rejected(String),
    #[error("No such dataset: {0}.")]
    DatasetNotFound(String),
    #[error("This token may not read dataset {0}.")]
    DatasetForbidden(String),
    #[error("{0}")]
    DatasetUnsupportedLocation(String),
    #[error("The query took longer than {0} ms.")]
    Timeout(u64),
    #[error("The result has more than {0} rows.")]
    RowLimit(u32),
    #[error(
        "The query is estimated to read more than {0} rows. Narrow it with filters or a smaller join."
    )]
    EstimateTooLarge(u64),
    #[error("{0}")]
    Engine(String),
}

impl QueryError {
    pub fn code(&self) -> &'static str {
        match self {
            QueryError::Rejected(_) => "query_rejected",
            QueryError::DatasetNotFound(_) => "dataset_not_found",
            QueryError::DatasetForbidden(_) => "dataset_forbidden",
            QueryError::DatasetUnsupportedLocation(_) => "dataset_unsupported_location",
            QueryError::Timeout(_) => "query_timeout",
            QueryError::RowLimit(_) => "row_limit",
            QueryError::EstimateTooLarge(_) => "query_estimate_too_large",
            QueryError::Engine(_) => "query_failed",
        }
    }
    pub fn rejected(msg: impl Into<String>) -> Self {
        QueryError::Rejected(msg.into())
    }
}
