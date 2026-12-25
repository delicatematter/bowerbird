//! A record is the serde form of its kind's struct, stored whole in the `body` column.
//! Each kind keeps its own read and write function; the write copies the fixed columns
//! from the struct, so they never disagree with the body. A table of one key column and
//! `body` writes through [`put`].

use std::error::Error;
use std::str::FromStr;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::store::StoreError;

pub fn encode<T: Serialize>(record: &T) -> Result<String, StoreError> {
    Ok(serde_json::to_string(record)?)
}

pub fn decode<T: DeserializeOwned>(
    table: &'static str,
    id: &str,
    body: &str,
) -> Result<T, StoreError> {
    serde_json::from_str(body).map_err(|source| StoreError::Record {
        table,
        id: id.to_owned(),
        source,
    })
}

/// The record in `table` whose column `key` is `id`.
pub fn get<T: DeserializeOwned>(
    connection: &Connection,
    table: &'static str,
    key: &'static str,
    id: &str,
) -> Result<Option<T>, StoreError> {
    let sql = format!("SELECT body FROM {table} WHERE {key} = ?1");
    let body: Option<String> = (connection.query_row(&sql, [id], |row| row.get(0))).optional()?;
    body.map(|body| decode(table, id, &body)).transpose()
}

/// Writes `record` as the row of `table` whose column `key` is `id`, over the one there. For a
/// table with no other column but `body`.
pub fn put<T: Serialize>(
    connection: &Connection,
    table: &'static str,
    key: &'static str,
    id: &str,
    record: &T,
) -> Result<(), StoreError> {
    let sql = format!(
        "INSERT INTO {table} ({key}, body) VALUES (?1, ?2)
         ON CONFLICT ({key}) DO UPDATE SET body = excluded.body"
    );
    connection.execute(&sql, (id, encode(record)?))?;
    Ok(())
}

/// Deletes the row of `table` whose column `key` is `id`; false when there was none.
pub fn delete(
    connection: &Connection,
    table: &'static str,
    key: &'static str,
    id: &str,
) -> Result<bool, StoreError> {
    let sql = format!("DELETE FROM {table} WHERE {key} = ?1");
    Ok(connection.execute(&sql, [id])? > 0)
}

/// `decode` for one row of a list: one that cannot be read is logged by table and id and
/// left out, so the list serves the rest.
pub fn decode_listed<T: DeserializeOwned>(table: &'static str, id: &str, body: &str) -> Option<T> {
    decode(table, id, body)
        .inspect_err(|error| tracing::warn!(%error, "a stored row is left out of a list"))
        .ok()
}

/// A text column read into its type.
pub fn parsed<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: Error + Send + Sync + 'static,
{
    let text: String = row.get(index)?;
    text.parse().map_err(|error| invalid(index, error))
}

/// What a text column whose value cannot be read refuses with.
pub fn invalid(index: usize, error: impl Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, PartialEq, Deserialize)]
    struct Thing {
        name: String,
        #[serde(default)]
        tags: Vec<String>,
    }

    #[test]
    fn a_body_it_cannot_read_names_table_and_id_and_says_wipe() {
        let error = decode::<Thing>("thing", "thing_1", r#"{"tags":[]}"#).unwrap_err();
        assert_eq!(
            error.to_string(),
            "thing thing_1 cannot be read (missing field `name` at line 1 column 11); the store needs a wipe"
        );
    }
}
