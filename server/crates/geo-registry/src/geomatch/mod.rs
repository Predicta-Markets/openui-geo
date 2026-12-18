//! Geography matching (OUG-29): place names in a host's column to codes of a boundary.
//!
//! `normalise`, `matcher` and `status` are pure functions over lists of values and names.
//! `store` keeps the decisions as a join dataset (`match_rows` plus a `geo_data` table). Codes are
//! only ever taken from the matcher or from a boundary's own codes; nothing guesses a code.

pub mod matcher;
pub mod normalise;
pub mod status;
pub mod store;
