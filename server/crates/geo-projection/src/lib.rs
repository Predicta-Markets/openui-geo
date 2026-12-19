//! The projection contract (`docs/projection-contract.md`): reads a Parquet or CSV file,
//! checks it against the contract and summarises it for registration.
//!
//! This crate validates only. It has no network, no database and no projection method:
//! hosts compute projections, and geo-server checks and registers the result.

pub mod contract;
pub mod input;
pub mod read;
pub mod table;
pub mod validate;

use serde::Serialize;

pub use contract::{COLUMNS, Column, ColumnKind};
pub use input::{GeometryRef, Provenance, RegisterProjectionInput};
pub use read::{Format, Limits, detect_format, parse_period, read_join_keys, read_table};
pub use table::{Cell, Period, Table};
pub use validate::{ColumnInfo, Summary, validate};

/// Most violations reported for one file. Later ones are dropped, so a bad file stays readable.
pub const MAX_VIOLATIONS: usize = 50;

/// One thing wrong with a file, as a sentence a person can act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Violation(pub String);

impl Violation {
    pub fn new(message: impl Into<String>) -> Self {
        Violation(message.into())
    }
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Collects violations up to [`MAX_VIOLATIONS`].
#[derive(Debug, Default)]
pub(crate) struct Problems(Vec<Violation>);

impl Problems {
    pub(crate) fn push(&mut self, message: impl Into<String>) {
        if self.0.len() < MAX_VIOLATIONS {
            self.0.push(Violation::new(message));
        }
    }

    pub(crate) fn full(&self) -> bool {
        self.0.len() >= MAX_VIOLATIONS
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn into_vec(self) -> Vec<Violation> {
        self.0
    }
}
