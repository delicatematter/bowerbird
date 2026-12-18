//! A record is the serde form of its kind's struct, stored whole in the `body` column.
//! Each kind keeps its own read and write function; the write copies the fixed columns
//! from the struct, so they never disagree with the body.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::StoreError;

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

/// `decode` for one row of a list: one that cannot be read is logged by table and id and
/// left out, so the list serves the rest (#2682).
pub fn decode_listed<T: DeserializeOwned>(table: &'static str, id: &str, body: &str) -> Option<T> {
    decode(table, id, body)
        .inspect_err(|error| tracing::warn!(%error, "a stored row is left out of a list"))
        .ok()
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
    fn a_body_missing_a_defaulted_field_reads_with_the_default() {
        let thing: Thing = decode("thing", "thing_1", r#"{"name":"a"}"#).unwrap();
        assert_eq!(
            thing,
            Thing {
                name: "a".into(),
                tags: Vec::new()
            }
        );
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
