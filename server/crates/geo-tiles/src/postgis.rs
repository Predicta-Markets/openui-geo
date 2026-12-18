//! PostGIS table tiles. The SQL is fixed and built here from a validated `schema.table` and
//! column names read from the catalog, never from a request, so request input only reaches
//! the database as the tile coordinates. It runs in a read-only transaction with a timeout.

use serde_json::{Value, json};
use sqlx::{PgPool, Row};

use crate::TileError;

/// A table that holds geometry, written `schema.table` in the dataset `location`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostgisTable {
    pub schema: String,
    pub table: String,
    pub geom_column: String,
}

fn valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && s.len() <= 63
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// A PostGIS tile function (OUG-23), written `schema.name` in the dataset `location`. It must have
/// the signature `(z int, x int, y int, query json) -> bytea`; registration checks that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostgisFunction {
    pub schema: String,
    pub name: String,
}

impl PostgisFunction {
    pub fn parse(location: &str) -> Result<Self, TileError> {
        let bad = || {
            TileError::NotAllowed(format!(
                "PostGIS function must be schema.name, got {location:?}"
            ))
        };
        let (schema, name) = location.split_once('.').ok_or_else(bad)?;
        let lower = schema.to_ascii_lowercase();
        if !valid_ident(schema)
            || !valid_ident(name)
            || lower.starts_with("pg_")
            || lower == "information_schema"
        {
            return Err(bad());
        }
        Ok(Self {
            schema: schema.into(),
            name: name.into(),
        })
    }
}

/// Uncompressed MVT bytes for one tile from a tile function; empty when it returns nothing. The
/// call runs in a READ ONLY transaction with a timeout, as for tables. The `query json` argument is
/// the constant `'{}'` for now (passing tile parameters into it is a follow-up).
pub async fn function_tile(
    pool: &PgPool,
    f: &PostgisFunction,
    z: u8,
    x: u32,
    y: u32,
) -> Result<Vec<u8>, TileError> {
    let read = |e: sqlx::Error| TileError::Read(e.to_string());
    let n = 1u64 << z.min(31);
    if z > 30 || u64::from(x) >= n || u64::from(y) >= n {
        return Ok(vec![]);
    }
    let sql = format!(
        "SELECT COALESCE({}.{}($1, $2, $3, '{{}}'::json), ''::bytea)",
        quote(&f.schema),
        quote(&f.name)
    );
    let mut tx = pool.begin().await.map_err(read)?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(read)?;
    sqlx::query("SET LOCAL statement_timeout = '10s'")
        .execute(&mut *tx)
        .await
        .map_err(read)?;
    let bytes: Vec<u8> = sqlx::query_scalar(&sql)
        .bind(i32::from(z))
        .bind(x as i32)
        .bind(y as i32)
        .fetch_one(&mut *tx)
        .await
        .map_err(read)?;
    tx.rollback().await.map_err(read)?;
    Ok(bytes)
}

impl PostgisTable {
    /// `location` must be `schema.table`. `geometry_ref` may be `{"column": "name"}`; the
    /// default geometry column is `geom`. System schemas are refused.
    pub fn parse(location: &str, geometry_ref: Option<&Value>) -> Result<Self, TileError> {
        let bad = || {
            TileError::NotAllowed(format!(
                "PostGIS location must be schema.table, got {location:?}"
            ))
        };
        let (schema, table) = location.split_once('.').ok_or_else(bad)?;
        if !valid_ident(schema) || !valid_ident(table) {
            return Err(bad());
        }
        let lower = schema.to_ascii_lowercase();
        if lower.starts_with("pg_") || lower == "information_schema" {
            return Err(bad());
        }
        let geom_column = match geometry_ref.and_then(|v| v.get("column")) {
            None => "geom".to_string(),
            Some(Value::String(c)) if valid_ident(c) => c.clone(),
            Some(_) => return Err(bad()),
        };
        Ok(Self {
            schema: schema.into(),
            table: table.into(),
            geom_column,
        })
    }
}

/// What the catalog says about the table.
pub struct TableInfo {
    pub srid: i32,
    /// Non-geometry columns with their TileJSON type name.
    pub fields: Vec<(String, &'static str)>,
}

fn field_type(udt: &str) -> Option<&'static str> {
    match udt {
        "int2" | "int4" | "int8" | "float4" | "float8" | "numeric" => Some("Number"),
        "bool" => Some("Boolean"),
        "text" | "varchar" | "bpchar" | "name" => Some("String"),
        _ => None,
    }
}

pub async fn describe(pool: &PgPool, t: &PostgisTable) -> Result<TableInfo, TileError> {
    let read = |e: sqlx::Error| TileError::Read(e.to_string());
    let srid: Option<i32> = sqlx::query_scalar(
        "SELECT srid FROM geometry_columns \
         WHERE f_table_schema = $1 AND f_table_name = $2 AND f_geometry_column = $3",
    )
    .bind(&t.schema)
    .bind(&t.table)
    .bind(&t.geom_column)
    .fetch_optional(pool)
    .await
    .map_err(read)?;
    let srid =
        srid.ok_or_else(|| TileError::Open("not a registered PostGIS geometry column".into()))?;
    let rows = sqlx::query(
        "SELECT a.attname::text AS name, ty.typname::text AS udt \
         FROM pg_attribute a \
         JOIN pg_class c ON c.oid = a.attrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         JOIN pg_type ty ON ty.oid = a.atttypid \
         WHERE n.nspname = $1 AND c.relname = $2 AND a.attnum > 0 AND NOT a.attisdropped \
         ORDER BY a.attnum",
    )
    .bind(&t.schema)
    .bind(&t.table)
    .fetch_all(pool)
    .await
    .map_err(read)?;
    let fields = rows
        .iter()
        .filter_map(|r| {
            let name: String = r.get("name");
            let udt: String = r.get("udt");
            (name != t.geom_column)
                .then(|| field_type(&udt).map(|ty| (name, ty)))
                .flatten()
        })
        .collect();
    Ok(TableInfo {
        srid: if srid <= 0 { 4326 } else { srid },
        fields,
    })
}

pub fn vector_layers(t: &PostgisTable, info: &TableInfo) -> Value {
    let fields: serde_json::Map<String, Value> = info
        .fields
        .iter()
        .map(|(n, ty)| (n.clone(), json!(ty)))
        .collect();
    json!([{ "id": t.table, "fields": fields }])
}

fn tile_sql(t: &PostgisTable, info: &TableInfo) -> String {
    let cols: String = info
        .fields
        .iter()
        .map(|(n, _)| format!(", t.{}", quote(n)))
        .collect();
    let geom = format!("t.{}", quote(&t.geom_column));
    format!(
        "WITH env AS (SELECT ST_TileEnvelope($1, $2, $3) AS e) \
         SELECT COALESCE(ST_AsMVT(q, $4, 4096, 'geom'), ''::bytea) FROM ( \
           SELECT ST_AsMVTGeom(ST_Transform({geom}, 3857), env.e, 4096, 64, true) AS geom{cols} \
           FROM {schema}.{table} t, env \
           WHERE {geom} && ST_Transform(env.e, {srid}) \
         ) q WHERE q.geom IS NOT NULL",
        schema = quote(&t.schema),
        table = quote(&t.table),
        srid = info.srid,
    )
}

/// Uncompressed MVT bytes for one tile; empty when nothing is in it.
pub async fn tile(
    pool: &PgPool,
    t: &PostgisTable,
    info: &TableInfo,
    z: u8,
    x: u32,
    y: u32,
) -> Result<Vec<u8>, TileError> {
    let read = |e: sqlx::Error| TileError::Read(e.to_string());
    let n = 1u64 << z.min(31);
    if z > 30 || u64::from(x) >= n || u64::from(y) >= n {
        return Ok(vec![]);
    }
    let mut tx = pool.begin().await.map_err(read)?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(read)?;
    sqlx::query("SET LOCAL statement_timeout = '10s'")
        .execute(&mut *tx)
        .await
        .map_err(read)?;
    let bytes: Vec<u8> = sqlx::query_scalar(&tile_sql(t, info))
        .bind(i32::from(z))
        .bind(x as i32)
        .bind(y as i32)
        .bind(&t.table)
        .fetch_one(&mut *tx)
        .await
        .map_err(read)?;
    tx.rollback().await.map_err(read)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_must_be_schema_dot_table() {
        let ok = PostgisTable::parse("public.wards", None).unwrap();
        assert_eq!(
            (
                ok.schema.as_str(),
                ok.table.as_str(),
                ok.geom_column.as_str()
            ),
            ("public", "wards", "geom")
        );
        for bad in [
            "wards",
            "a.b.c",
            "public.",
            ".t",
            "public.wards; DROP TABLE x",
            "public.\"x\"",
            "pg_catalog.pg_user",
            "information_schema.tables",
            "public.1abc",
            "public.a-b",
            "",
        ] {
            assert!(PostgisTable::parse(bad, None).is_err(), "{bad}");
        }
        let col = json!({"column": "the_geom"});
        assert_eq!(
            PostgisTable::parse("s.t", Some(&col)).unwrap().geom_column,
            "the_geom"
        );
        assert!(PostgisTable::parse("s.t", Some(&json!({"column": "x\"; --"}))).is_err());
    }

    #[test]
    fn sql_quotes_identifiers() {
        let t = PostgisTable::parse("public.wards", None).unwrap();
        let info = TableInfo {
            srid: 4326,
            fields: vec![("pcode".into(), "String")],
        };
        let sql = tile_sql(&t, &info);
        assert!(sql.contains("\"public\".\"wards\""));
        assert!(sql.contains("t.\"pcode\""));
        assert_eq!(quote("a\"b"), "\"a\"\"b\"");
    }
}
