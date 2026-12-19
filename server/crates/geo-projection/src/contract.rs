//! The projection contract's columns. `docs/projection-contract.md` and
//! `docs/projection-contract.schema.json` describe the same columns; `tests/contract.rs`
//! checks that they match these constants.

/// What a column must hold, after reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    Text,
    Period,
    Number,
    Boolean,
}

impl ColumnKind {
    /// The type name in the registered schema and in the JSON Schema.
    pub fn type_name(self) -> &'static str {
        match self {
            ColumnKind::Text => "string",
            ColumnKind::Period => "date|integer",
            ColumnKind::Number => "number",
            ColumnKind::Boolean => "boolean",
        }
    }

    /// The wording used in a type violation.
    pub fn expected(self) -> &'static str {
        match self {
            ColumnKind::Text => "string",
            ColumnKind::Period => "date or integer",
            ColumnKind::Number => "number",
            ColumnKind::Boolean => "boolean",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub name: &'static str,
    pub kind: ColumnKind,
    pub required: bool,
}

/// Positions of each column in [`COLUMNS`] and in every table row.
pub mod idx {
    pub const FEATURE_ID: usize = 0;
    pub const PERIOD: usize = 1;
    pub const SCENARIO: usize = 2;
    pub const VALUE: usize = 3;
    pub const LOW: usize = 4;
    pub const HIGH: usize = 5;
    pub const IS_PROJECTED: usize = 6;
    pub const METHOD: usize = 7;
}

/// The contract columns, in the order every table row uses.
pub const COLUMNS: [Column; 8] = [
    Column {
        name: "feature_id",
        kind: ColumnKind::Text,
        required: true,
    },
    Column {
        name: "period",
        kind: ColumnKind::Period,
        required: true,
    },
    Column {
        name: "scenario",
        kind: ColumnKind::Text,
        required: true,
    },
    Column {
        name: "value",
        kind: ColumnKind::Number,
        required: true,
    },
    Column {
        name: "low",
        kind: ColumnKind::Number,
        required: false,
    },
    Column {
        name: "high",
        kind: ColumnKind::Number,
        required: false,
    },
    Column {
        name: "is_projected",
        kind: ColumnKind::Boolean,
        required: true,
    },
    Column {
        name: "method",
        kind: ColumnKind::Text,
        required: true,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_constants_match_column_order() {
        let expected = [
            (idx::FEATURE_ID, "feature_id"),
            (idx::PERIOD, "period"),
            (idx::SCENARIO, "scenario"),
            (idx::VALUE, "value"),
            (idx::LOW, "low"),
            (idx::HIGH, "high"),
            (idx::IS_PROJECTED, "is_projected"),
            (idx::METHOD, "method"),
        ];
        for (i, name) in expected {
            assert_eq!(COLUMNS[i].name, name);
        }
    }
}
