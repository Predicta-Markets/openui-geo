//! Arrow helpers: GeoArrow metadata on geometry columns, IPC stream output and JSON rows.

use std::collections::HashMap;
use std::sync::Arc;

use arrow::ipc::writer::StreamWriter;
use duckdb::arrow::array::{
    Array, BinaryArray, BooleanArray, Float32Array, Float64Array, Int8Array, Int16Array,
    Int32Array, Int64Array, LargeBinaryArray, LargeStringArray, RecordBatch, StringArray,
    UInt8Array, UInt16Array, UInt32Array, UInt64Array,
};
use duckdb::arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use duckdb::arrow::util::display::{ArrayFormatter, FormatOptions};
use serde_json::{Map, Value};

use crate::error::QueryError;

pub const GEOARROW_WKB: &str = "geoarrow.wkb";

/// Mark the named columns as GeoArrow WKB (`ARROW:extension:name`).
pub fn with_geoarrow(schema: &SchemaRef, geometry: &[String]) -> SchemaRef {
    let fields: Vec<Field> = schema
        .fields()
        .iter()
        .map(|f| {
            if geometry.iter().any(|g| g == f.name()) {
                let mut md: HashMap<String, String> = f.metadata().clone().into_iter().collect();
                md.insert("ARROW:extension:name".into(), GEOARROW_WKB.into());
                md.insert("ARROW:extension:metadata".into(), "{}".into());
                f.as_ref().clone().with_metadata(md)
            } else {
                f.as_ref().clone()
            }
        })
        .collect();
    Arc::new(Schema::new_with_metadata(fields, schema.metadata().clone()))
}

pub fn rebatch(
    schema: &SchemaRef,
    batches: Vec<RecordBatch>,
) -> Result<Vec<RecordBatch>, QueryError> {
    batches
        .into_iter()
        .map(|b| {
            RecordBatch::try_new(schema.clone(), b.columns().to_vec())
                .map_err(|e| QueryError::Engine(format!("arrow error: {e}")))
        })
        .collect()
}

/// Serialise batches as an Arrow IPC stream.
pub fn to_ipc(schema: &SchemaRef, batches: &[RecordBatch]) -> Result<Vec<u8>, QueryError> {
    let err = |e: duckdb::arrow::error::ArrowError| QueryError::Engine(format!("arrow error: {e}"));
    let mut w = StreamWriter::try_new(Vec::new(), schema).map_err(err)?;
    for b in batches {
        w.write(b).map_err(err)?;
    }
    w.into_inner().map_err(err)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn num(v: f64) -> Value {
    serde_json::Number::from_f64(v)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

macro_rules! prim {
    ($arr:expr, $ty:ty, $row:expr, $conv:expr) => {{
        let a = $arr.as_any().downcast_ref::<$ty>().expect("array type");
        $conv(a.value($row))
    }};
}

fn cell(arr: &dyn Array, row: usize, fmt: &ArrayFormatter) -> Value {
    if arr.is_null(row) {
        return Value::Null;
    }
    match arr.data_type() {
        DataType::Boolean => prim!(arr, BooleanArray, row, Value::Bool),
        DataType::Int8 => prim!(arr, Int8Array, row, |v| Value::from(v)),
        DataType::Int16 => prim!(arr, Int16Array, row, |v| Value::from(v)),
        DataType::Int32 => prim!(arr, Int32Array, row, |v| Value::from(v)),
        DataType::Int64 => prim!(arr, Int64Array, row, |v| Value::from(v)),
        DataType::UInt8 => prim!(arr, UInt8Array, row, |v| Value::from(v)),
        DataType::UInt16 => prim!(arr, UInt16Array, row, |v| Value::from(v)),
        DataType::UInt32 => prim!(arr, UInt32Array, row, |v| Value::from(v)),
        DataType::UInt64 => prim!(arr, UInt64Array, row, |v| Value::from(v)),
        DataType::Float32 => prim!(arr, Float32Array, row, |v: f32| num(v as f64)),
        DataType::Float64 => prim!(arr, Float64Array, row, num),
        DataType::Utf8 => prim!(arr, StringArray, row, |v: &str| Value::String(v.into())),
        DataType::LargeUtf8 => prim!(arr, LargeStringArray, row, |v: &str| Value::String(
            v.into()
        )),
        DataType::Binary => prim!(arr, BinaryArray, row, |v: &[u8]| Value::String(hex(v))),
        DataType::LargeBinary => {
            prim!(arr, LargeBinaryArray, row, |v: &[u8]| Value::String(hex(v)))
        }
        _ => Value::String(fmt.value(row).to_string()),
    }
}

/// Rows as JSON objects. Geometry (binary) columns are WKB hex strings.
pub fn to_json_rows(schema: &SchemaRef, batches: &[RecordBatch]) -> Result<Vec<Value>, QueryError> {
    let mut out = Vec::new();
    let opts = FormatOptions::default();
    for b in batches {
        let fmts: Vec<ArrayFormatter> = b
            .columns()
            .iter()
            .map(|c| ArrayFormatter::try_new(c.as_ref(), &opts))
            .collect::<Result<_, _>>()
            .map_err(|e| QueryError::Engine(format!("arrow error: {e}")))?;
        for row in 0..b.num_rows() {
            let mut m = Map::new();
            for (i, f) in schema.fields().iter().enumerate() {
                m.insert(f.name().clone(), cell(b.column(i).as_ref(), row, &fmts[i]));
            }
            out.push(Value::Object(m));
        }
    }
    Ok(out)
}
