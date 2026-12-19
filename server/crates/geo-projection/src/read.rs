//! Reads Parquet/GeoParquet and CSV into a [`Table`], checking column presence, types and
//! cell values as it goes. The size and row limits are enforced while reading.

use std::collections::HashSet;
use std::io::Read;

use arrow_array::{
    Array, ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray,
};
use arrow_cast::cast;
use arrow_schema::DataType;
use bytes::Bytes;
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::contract::{COLUMNS, Column, ColumnKind};
use crate::table::{Cell, Period, Table};
use crate::{Problems, Violation};

/// The limits for one file. Both are checked while reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_bytes: u64,
    pub max_rows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Parquet,
    Csv,
}

/// Parquet files start with the magic `PAR1`; anything else is read as CSV.
pub fn detect_format(bytes: &[u8]) -> Format {
    if bytes.starts_with(b"PAR1") {
        Format::Parquet
    } else {
        Format::Csv
    }
}

/// Read the whole file into a table in contract column order.
pub fn read_table<R: Read>(
    reader: R,
    format: Format,
    limits: Limits,
) -> Result<Table, Vec<Violation>> {
    let bytes = read_limited(reader, limits.max_bytes)?;
    match format {
        Format::Parquet => read_parquet(Bytes::from(bytes), limits.max_rows),
        Format::Csv => read_csv(&bytes, limits.max_rows),
    }
}

/// The distinct trimmed values of `join_key` in a GeoParquet file. Only that column is decoded;
/// the geometry is never read. The column name is matched against the Arrow schema, never SQL.
pub fn read_join_keys<R: Read>(
    reader: R,
    join_key: &str,
    limits: Limits,
) -> Result<HashSet<String>, Vec<Violation>> {
    let bytes = read_limited(reader, limits.max_bytes)?;
    let builder = ParquetRecordBatchReaderBuilder::try_new(Bytes::from(bytes))
        .map_err(|e| vec![parquet_error(e)])?;
    let schema = builder.schema().clone();
    let idx = schema.index_of(join_key).map_err(|_| {
        vec![Violation::new(format!(
            "join_key column {join_key} is not in the geometry_ref dataset"
        ))]
    })?;
    let dt = schema.field(idx).data_type();
    if !is_string(dt) {
        return Err(vec![Violation::new(format!(
            "join_key column {join_key} has type {dt}; expected string"
        ))]);
    }
    let num_rows = builder.metadata().file_metadata().num_rows();
    if num_rows > limits.max_rows as i64 {
        return Err(vec![rows_violation(limits.max_rows)]);
    }
    let mask = ProjectionMask::roots(builder.parquet_schema(), [idx]);
    let reader = builder
        .with_projection(mask)
        .build()
        .map_err(|e| vec![parquet_error(e)])?;
    let mut keys = HashSet::new();
    for batch in reader {
        let batch = batch.map_err(|e| vec![parquet_error(e)])?;
        let arr =
            cast(batch.column(0), &DataType::Utf8).map_err(|e| vec![cast_error(join_key, e)])?;
        let strings = arr.as_any().downcast_ref::<StringArray>().ok_or_else(|| {
            vec![Violation::new(format!(
                "join_key column {join_key} could not be read"
            ))]
        })?;
        for i in 0..strings.len() {
            if !strings.is_null(i) {
                let v = strings.value(i).trim();
                if !v.is_empty() {
                    keys.insert(v.to_string());
                }
            }
        }
    }
    Ok(keys)
}

fn read_limited<R: Read>(reader: R, max_bytes: u64) -> Result<Vec<u8>, Vec<Violation>> {
    let mut buf = Vec::new();
    // Read at most one byte past the limit, so a large file never sits fully in memory.
    reader
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| vec![Violation::new(format!("the file could not be read: {e}"))])?;
    if buf.len() as u64 > max_bytes {
        return Err(vec![Violation::new(format!(
            "the file is larger than {max_bytes} bytes"
        ))]);
    }
    Ok(buf)
}

fn rows_violation(max_rows: usize) -> Violation {
    Violation::new(format!(
        "the file has more than {max_rows} rows; the limit is {max_rows}"
    ))
}

fn parquet_error(e: impl std::fmt::Display) -> Violation {
    Violation::new(format!("Parquet could not be read: {e}"))
}

fn csv_error(e: impl std::fmt::Display) -> Violation {
    Violation::new(format!("CSV could not be parsed: {e}"))
}

fn cast_error(column: &str, e: impl std::fmt::Display) -> Violation {
    Violation::new(format!("column {column} could not be read: {e}"))
}

// ---- shared cell rules -------------------------------------------------------------------

fn is_string(dt: &DataType) -> bool {
    matches!(
        dt,
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View
    )
}

fn is_integer(dt: &DataType) -> bool {
    use DataType::*;
    matches!(
        dt,
        Int8 | Int16 | Int32 | Int64 | UInt8 | UInt16 | UInt32 | UInt64
    )
}

/// A `period` from text: `YYYY-MM-DD` (a real calendar date) or exactly four digits.
pub fn parse_period(s: &str) -> Option<Period> {
    let b = s.as_bytes();
    if b.len() == 4 && b.iter().all(u8::is_ascii_digit) {
        return s.parse::<i64>().ok().map(Period::Year);
    }
    if b.len() == 10 && b[4] == b'-' && b[7] == b'-' {
        let (y, m, d) = (digits(s, 0..4)?, digits(s, 5..7)?, digits(s, 8..10)?);
        if (1..=12).contains(&m) && (1..=days_in_month(y, m)).contains(&d) {
            return Some(Period::Date(s.to_string()));
        }
    }
    None
}

/// The value of an all-digit range of `s`, if it is one.
fn digits(s: &str, range: std::ops::Range<usize>) -> Option<u32> {
    let part = s.get(range)?;
    if part.bytes().all(|c| c.is_ascii_digit()) {
        part.parse().ok()
    } else {
        None
    }
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn period_error(column: &str, raw: &str) -> String {
    format!("{column} must be a date or an integer year, got {raw:?}")
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn check_number(col: &Column, v: f64, raw: &str) -> Result<Cell, String> {
    if v.is_finite() {
        Ok(Cell::Number(v))
    } else {
        Err(format!("{} must be a finite number, got {raw}", col.name))
    }
}

/// One CSV cell (already trimmed). Empty cells are a violation unless the column is optional.
fn parse_csv_cell(col: &Column, raw: &str) -> Result<Cell, String> {
    if raw.is_empty() {
        return if col.required {
            Err(format!("{} is empty", col.name))
        } else {
            Ok(Cell::Null)
        };
    }
    match col.kind {
        ColumnKind::Text => Ok(Cell::Text(raw.to_string())),
        ColumnKind::Period => parse_period(raw)
            .map(Cell::Period)
            .ok_or_else(|| period_error(col.name, raw)),
        ColumnKind::Number => match raw.parse::<f64>() {
            Ok(v) => check_number(col, v, raw),
            Err(_) => Err(format!("{} must be a number, got {raw:?}", col.name)),
        },
        ColumnKind::Boolean => parse_bool(raw)
            .map(Cell::Bool)
            .ok_or_else(|| format!("{} must be true, false, 1 or 0, got {raw:?}", col.name)),
    }
}

// ---- CSV ---------------------------------------------------------------------------------

fn read_csv(bytes: &[u8], max_rows: usize) -> Result<Table, Vec<Violation>> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(bytes);
    let headers = rdr.headers().map_err(|e| vec![csv_error(e)])?.clone();
    let names: Vec<&str> = headers.iter().map(str::trim).collect();

    let mut problems = Problems::default();
    let mut positions = Vec::with_capacity(COLUMNS.len());
    for col in &COLUMNS {
        match names.iter().position(|n| *n == col.name) {
            Some(p) => positions.push(p),
            None => problems.push(format!("missing column: {}", col.name)),
        }
    }
    if !problems.is_empty() {
        return Err(problems.into_vec());
    }

    let mut rows = Vec::new();
    for (i, record) in rdr.records().enumerate() {
        let record = record.map_err(|e| vec![csv_error(e)])?;
        let row_no = i + 1;
        if row_no > max_rows {
            return Err(vec![rows_violation(max_rows)]);
        }
        let mut row = Vec::with_capacity(COLUMNS.len());
        for (col, pos) in COLUMNS.iter().zip(&positions) {
            let raw = record.get(*pos).unwrap_or("").trim();
            match parse_csv_cell(col, raw) {
                Ok(cell) => row.push(cell),
                Err(message) => {
                    problems.push(format!("row {row_no}: {message}"));
                    row.push(Cell::Null);
                }
            }
        }
        rows.push(row);
        if problems.full() {
            break;
        }
    }
    if problems.is_empty() {
        Ok(Table { rows })
    } else {
        Err(problems.into_vec())
    }
}

// ---- Parquet -----------------------------------------------------------------------------

fn parquet_type_ok(kind: ColumnKind, dt: &DataType) -> bool {
    use DataType::*;
    match kind {
        ColumnKind::Text => is_string(dt),
        ColumnKind::Period => matches!(dt, Date32 | Date64) || is_string(dt) || is_integer(dt),
        ColumnKind::Number => is_integer(dt) || matches!(dt, Float16 | Float32 | Float64),
        ColumnKind::Boolean => matches!(dt, Boolean),
    }
}

fn read_parquet(bytes: Bytes, max_rows: usize) -> Result<Table, Vec<Violation>> {
    let builder =
        ParquetRecordBatchReaderBuilder::try_new(bytes).map_err(|e| vec![parquet_error(e)])?;
    let schema = builder.schema().clone();

    let mut problems = Problems::default();
    let mut roots = Vec::with_capacity(COLUMNS.len());
    for col in &COLUMNS {
        match schema.index_of(col.name) {
            Ok(i) => {
                let dt = schema.field(i).data_type();
                if !parquet_type_ok(col.kind, dt) {
                    problems.push(format!(
                        "column {} has type {dt}; expected {}",
                        col.name,
                        col.kind.expected()
                    ));
                }
                roots.push(i);
            }
            Err(_) => problems.push(format!("missing column: {}", col.name)),
        }
    }
    if !problems.is_empty() {
        return Err(problems.into_vec());
    }

    let num_rows = builder.metadata().file_metadata().num_rows();
    if num_rows > max_rows as i64 {
        return Err(vec![rows_violation(max_rows)]);
    }
    let mask = ProjectionMask::roots(builder.parquet_schema(), roots);
    let reader = builder
        .with_projection(mask)
        .build()
        .map_err(|e| vec![parquet_error(e)])?;

    let mut rows = Vec::new();
    let mut row_no = 0usize;
    'batches: for batch in reader {
        let batch = batch.map_err(|e| vec![parquet_error(e)])?;
        let arrays = COLUMNS
            .iter()
            .map(|col| typed_column(&batch, col))
            .collect::<Result<Vec<_>, _>>()?;
        for r in 0..batch.num_rows() {
            row_no += 1;
            if row_no > max_rows {
                return Err(vec![rows_violation(max_rows)]);
            }
            let mut row = Vec::with_capacity(COLUMNS.len());
            for (col, arr) in COLUMNS.iter().zip(&arrays) {
                match parquet_cell(col, arr.as_ref(), r) {
                    Ok(cell) => row.push(cell),
                    Err(message) => {
                        problems.push(format!("row {row_no}: {message}"));
                        row.push(Cell::Null);
                    }
                }
            }
            rows.push(row);
            if problems.full() {
                break 'batches;
            }
        }
    }
    if problems.is_empty() {
        Ok(Table { rows })
    } else {
        Err(problems.into_vec())
    }
}

/// The batch column for `col`, cast to the one physical type its cells are read as.
fn typed_column(batch: &RecordBatch, col: &Column) -> Result<ArrayRef, Vec<Violation>> {
    let i = batch
        .schema()
        .index_of(col.name)
        .map_err(|_| vec![Violation::new(format!("missing column: {}", col.name))])?;
    let mut source = batch.column(i).clone();
    // arrow-cast formats Date64 as a datetime ("2024-01-01T00:00:00"); go through Date32 so a
    // Date64 period becomes a plain `YYYY-MM-DD` date, as the contract says.
    if matches!(col.kind, ColumnKind::Period) && source.data_type() == &DataType::Date64 {
        source = cast(&source, &DataType::Date32).map_err(|e| vec![cast_error(col.name, e)])?;
    }
    let target = match col.kind {
        ColumnKind::Text => DataType::Utf8,
        ColumnKind::Period if is_integer(source.data_type()) => DataType::Int64,
        ColumnKind::Period => DataType::Utf8,
        ColumnKind::Number => DataType::Float64,
        ColumnKind::Boolean => DataType::Boolean,
    };
    cast(&source, &target).map_err(|e| vec![cast_error(col.name, e)])
}

fn parquet_cell(col: &Column, arr: &dyn Array, row: usize) -> Result<Cell, String> {
    if arr.is_null(row) {
        return if col.required {
            Err(format!("{} is empty", col.name))
        } else {
            Ok(Cell::Null)
        };
    }
    let unreadable = || format!("{} could not be read", col.name);
    match col.kind {
        ColumnKind::Text => {
            let s = arr
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or_else(unreadable)?
                .value(row)
                .trim();
            if s.is_empty() {
                Err(format!("{} is empty", col.name))
            } else {
                Ok(Cell::Text(s.to_string()))
            }
        }
        ColumnKind::Period => {
            if let Some(a) = arr.as_any().downcast_ref::<Int64Array>() {
                return Ok(Cell::Period(Period::Year(a.value(row))));
            }
            let s = arr
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or_else(unreadable)?
                .value(row)
                .trim();
            parse_period(s)
                .map(Cell::Period)
                .ok_or_else(|| period_error(col.name, s))
        }
        ColumnKind::Number => {
            let v = arr
                .as_any()
                .downcast_ref::<Float64Array>()
                .ok_or_else(unreadable)?
                .value(row);
            check_number(col, v, &v.to_string())
        }
        ColumnKind::Boolean => {
            let v = arr
                .as_any()
                .downcast_ref::<BooleanArray>()
                .ok_or_else(unreadable)?
                .value(row);
            Ok(Cell::Bool(v))
        }
    }
}
