//! Site sessions in the Store, sealed with the Secrets' key, so a restart costs no sign-in
//! (#1799) and keeps the day's sign-ins (#1801).

use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bowerbird_core::Access;
use bowerbird_core::id::IndexerId;
use bowerbird_secrets::{Plaintext, Secrets};
use bowerbird_store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::sign_in::{Jar, SignIns};

/// An `indexer_site_session` body.
#[derive(Serialize, Deserialize)]
pub(crate) struct KeptSession {
    indexer_id: IndexerId,
    /// The Jar's cookies as JSON, sealed under [`associated`]: base64. An empty Jar too,
    /// so a row that only counts still opens only with its Access.
    sealed: String,
    /// Zero in a row kept before #1801: its build counted in memory alone, so the row
    /// grants no more than that build did.
    #[serde(default)]
    sign_ins: SignIns,
}

impl KeptSession {
    pub(crate) fn seal(
        secrets: &Secrets,
        indexer_id: &IndexerId,
        access: &Access,
        jar: &Jar,
        sign_ins: SignIns,
    ) -> Option<Self> {
        let cookies = Plaintext::new(serde_json::to_string(jar).ok()?);
        let sealed = secrets
            .seal_value(&associated(indexer_id, access), &cookies)
            .ok()?;
        Some(Self {
            indexer_id: indexer_id.clone(),
            sealed: STANDARD.encode(sealed),
            sign_ins,
        })
    }

    /// `None` when it was sealed under another key, for another Indexer or with another
    /// Access. Never says why: serde's error would quote the cookies.
    pub(crate) fn open(&self, secrets: &Secrets, access: &Access) -> Option<Jar> {
        let sealed = STANDARD.decode(&self.sealed).ok()?;
        let cookies = secrets.open_value(&associated(&self.indexer_id, access), &sealed)?;
        serde_json::from_str(cookies.expose()).ok()
    }

    pub(crate) fn sign_ins(&self) -> SignIns {
        self.sign_ins
    }
}

/// The Access is bound in, so a session made with another password, even one changed while
/// Bowerbird was stopped, does not open.
fn associated(indexer_id: &IndexerId, access: &Access) -> Zeroizing<Vec<u8>> {
    let text = format!(
        "indexer_site_session\0{indexer_id}\0{}",
        access.hash_input()
    );
    Zeroizing::new(text.into_bytes())
}

pub(crate) fn read(c: &Connection, indexer: &IndexerId) -> Result<Option<KeptSession>, StoreError> {
    c.query_row(
        "SELECT body FROM indexer_site_session WHERE indexer_id = ?1",
        [indexer.as_str()],
        |row| row.get::<_, String>(0),
    )
    .optional()?
    .map(|body| record::decode("indexer_site_session", indexer.as_str(), &body))
    .transpose()
}

pub(crate) fn write(c: &Connection, kept: &KeptSession) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO indexer_site_session (indexer_id, body) VALUES (?1, ?2)
         ON CONFLICT (indexer_id) DO UPDATE SET body = excluded.body",
        params![kept.indexer_id.as_str(), record::encode(kept)?],
    )?;
    Ok(())
}

pub(crate) fn delete(c: &Connection, indexer: &IndexerId) -> Result<(), StoreError> {
    c.execute(
        "DELETE FROM indexer_site_session WHERE indexer_id = ?1",
        [indexer.as_str()],
    )?;
    Ok(())
}

/// Deletes every kept session but those of `kept`.
pub(crate) fn delete_all_but(c: &Connection, kept: &BTreeSet<IndexerId>) -> Result<(), StoreError> {
    let kept: Vec<&str> = kept.iter().map(IndexerId::as_str).collect();
    c.execute(
        "DELETE FROM indexer_site_session
         WHERE indexer_id NOT IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&kept)?],
    )?;
    Ok(())
}
