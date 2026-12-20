//! The guarded read-only SQL path. This is the only crate that runs SQL derived from a request.

pub mod arrow;
pub mod duck;
pub mod error;
pub mod estimate;
pub mod guard;
pub mod join;
pub mod pg;

pub use error::QueryError;
pub use guard::{Validated, validate};
pub use join::{AggFn, Aggregate, JoinSpec};
