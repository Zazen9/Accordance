//! The reference schema's JSON shape: for each table, each column's key and type as
//! Drizzle returns them (`schema.json`, first made from the TypeScript server's schema; edit
//! it by hand when a migration adds a column). `db.select().from(t)` in the
//! reference server answers with these keys (`isDm` for `is_dm_channel`) and these types
//! (`boolean` columns as `true`/`false`, `json` columns parsed); `row` reproduces that so
//! responses match without a struct per table.

use serde::Deserialize;
use serde_json::{Map, Value};
use sqlx::{Row, sqlite::SqliteRow};
use std::{collections::HashMap, sync::LazyLock};

#[derive(Debug, Deserialize)]
pub struct Column {
    pub key: String,
    pub column: String,
    #[serde(rename = "type")]
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Number,
    String,
    Boolean,
    Json,
}

static TABLES: LazyLock<HashMap<String, Vec<Column>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../schema.json")).expect("schema.json is valid")
});

pub fn columns(table: &str) -> &'static [Column] {
    TABLES
        .get(table)
        .unwrap_or_else(|| panic!("unknown table {table}"))
}

/// `"alias"."col" AS "prefix_col"` for every column, for selecting a joined table's row
/// beside others without name clashes; read back with [`row_prefixed`]
pub fn select_list(table: &str, alias: &str, prefix: &str) -> String {
    columns(table)
        .iter()
        .map(|c| format!("\"{alias}\".\"{}\" AS \"{prefix}{}\"", c.column, c.column))
        .collect::<Vec<_>>()
        .join(", ")
}

fn value(row: &SqliteRow, name: &str, kind: Kind) -> Value {
    match kind {
        Kind::Boolean => row
            .try_get::<Option<i64>, _>(name)
            .ok()
            .flatten()
            .map_or(Value::Null, |v| Value::Bool(v != 0)),
        Kind::Number => {
            if let Ok(Some(v)) = row.try_get::<Option<i64>, _>(name) {
                Value::from(v)
            } else if let Ok(Some(v)) = row.try_get::<Option<f64>, _>(name) {
                Value::from(v)
            } else {
                Value::Null
            }
        }
        Kind::String => row
            .try_get::<Option<String>, _>(name)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::String),
        Kind::Json => row
            .try_get::<Option<String>, _>(name)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null),
    }
}

/// a `SELECT *` (or `SELECT t.*`) row as Drizzle returns it
pub fn row(table: &str, row: &SqliteRow) -> Map<String, Value> {
    row_prefixed(table, row, "")
}

/// a row selected with [`select_list`]
pub fn row_prefixed(table: &str, row: &SqliteRow, prefix: &str) -> Map<String, Value> {
    columns(table)
        .iter()
        .map(|c| {
            (
                c.key.clone(),
                value(row, &format!("{prefix}{}", c.column), c.kind),
            )
        })
        .collect()
}

/// a left-joined row, `null` when the join found nothing (its `id` is null)
pub fn joined(table: &str, row: &SqliteRow, prefix: &str) -> Value {
    let id: Option<i64> = row.try_get(format!("{prefix}id").as_str()).ok().flatten();

    match id {
        Some(_) => Value::Object(row_prefixed(table, row, prefix)),
        None => Value::Null,
    }
}
