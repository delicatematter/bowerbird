//! A Tracker's Site session in the Store, sealed like a Secret, so a restart goes on with it.

use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bowerbird_core::id::TrackerId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_secrets::{Plaintext, Secrets};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::sign_in::Jar;
use crate::trackers::CalledWith;

/// A `tracker_site_session` body.
#[derive(Serialize, Deserialize)]
pub(crate) struct StoredSession {
    tracker_id: TrackerId,
    /// Its Jar as JSON, sealed under [`associated`]: base64.
    sealed: String,
}

impl StoredSession {
    pub(crate) fn seal(
        secrets: &Secrets,
        tracker_id: &TrackerId,
        with: &CalledWith,
        cookies: &Jar,
    ) -> Option<Self> {
        let cookies = Plaintext::new(serde_json::to_string(cookies).ok()?);
        let sealed = secrets
            .seal_value(&associated(tracker_id, with), &cookies)
            .ok()?;
        Some(Self {
            tracker_id: tracker_id.clone(),
            sealed: STANDARD.encode(sealed),
        })
    }

    /// None when it was sealed under another key, or made for another Tracker, with another
    /// Access or under another Adapter.
    pub(crate) fn open(&self, secrets: &Secrets, with: &CalledWith) -> Option<Jar> {
        let sealed = STANDARD.decode(&self.sealed).ok()?;
        let cookies = secrets.open_value(&associated(&self.tracker_id, with), &sealed)?;
        serde_json::from_str(cookies.expose()).ok()
    }
}

/// The Access and the Adapter are bound in, so a session made with another password, even one
/// changed while Bowerbird was stopped, does not open.
fn associated(tracker_id: &TrackerId, with: &CalledWith) -> Zeroizing<Vec<u8>> {
    let text = format!(
        "tracker_site_session\0{tracker_id}\0{}\0{}",
        with.adapter,
        with.access.hash_input()
    );
    Zeroizing::new(text.into_bytes())
}

pub(crate) fn read(
    c: &Connection,
    tracker: &TrackerId,
) -> Result<Option<StoredSession>, StoreError> {
    record::get(c, "tracker_site_session", "tracker_id", tracker.as_str())
}

pub(crate) fn write(c: &Connection, session: &StoredSession) -> Result<(), StoreError> {
    record::put(
        c,
        "tracker_site_session",
        "tracker_id",
        session.tracker_id.as_str(),
        session,
    )
}

pub(crate) fn delete(c: &Connection, tracker: &TrackerId) -> Result<(), StoreError> {
    record::delete(c, "tracker_site_session", "tracker_id", tracker.as_str())?;
    Ok(())
}

/// Deletes every row but those of `ids`.
pub(crate) fn delete_all_but(c: &Connection, ids: &BTreeSet<TrackerId>) -> Result<(), StoreError> {
    let ids: Vec<&str> = ids.iter().map(TrackerId::as_str).collect();
    c.execute(
        "DELETE FROM tracker_site_session
         WHERE tracker_id NOT IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
    )?;
    Ok(())
}
