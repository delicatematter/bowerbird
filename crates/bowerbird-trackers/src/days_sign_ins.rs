//! A Tracker's day's sign-ins in the Store, so a restart keeps them. Its Site
//! session is never stored: the row seals an empty Jar, which binds the count to the
//! Access.

use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bowerbird_core::Access;
use bowerbird_core::id::TrackerId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_secrets::{Plaintext, Secrets};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::sign_in::{Jar, SignIns};

/// A `tracker_site_session` body.
#[derive(Serialize, Deserialize)]
pub(crate) struct DaysSignIns {
    tracker_id: TrackerId,
    /// An empty Jar as JSON, sealed under [`associated`]: base64.
    sealed: String,
    sign_ins: SignIns,
}

impl DaysSignIns {
    pub(crate) fn seal(
        secrets: &Secrets,
        tracker_id: &TrackerId,
        access: &Access,
        sign_ins: SignIns,
    ) -> Option<Self> {
        let cookies = Plaintext::new(serde_json::to_string(&Jar::default()).ok()?);
        let sealed = secrets
            .seal_value(&associated(tracker_id, access), &cookies)
            .ok()?;
        Some(Self {
            tracker_id: tracker_id.clone(),
            sealed: STANDARD.encode(sealed),
            sign_ins,
        })
    }

    /// False when it was sealed under another key, for another Tracker or with another
    /// Access.
    pub(crate) fn made_with(&self, secrets: &Secrets, access: &Access) -> bool {
        let Ok(sealed) = STANDARD.decode(&self.sealed) else {
            return false;
        };
        (secrets.open_value(&associated(&self.tracker_id, access), &sealed)).is_some()
    }

    pub(crate) fn sign_ins(&self) -> SignIns {
        self.sign_ins
    }
}

/// The Access is bound in, so a session made with another password, even one changed while
/// Bowerbird was stopped, does not open.
fn associated(tracker_id: &TrackerId, access: &Access) -> Zeroizing<Vec<u8>> {
    let text = format!(
        "tracker_site_session\0{tracker_id}\0{}",
        access.hash_input()
    );
    Zeroizing::new(text.into_bytes())
}

pub(crate) fn read(c: &Connection, tracker: &TrackerId) -> Result<Option<DaysSignIns>, StoreError> {
    record::get(c, "tracker_site_session", "tracker_id", tracker.as_str())
}

pub(crate) fn write(c: &Connection, days: &DaysSignIns) -> Result<(), StoreError> {
    record::put(
        c,
        "tracker_site_session",
        "tracker_id",
        days.tracker_id.as_str(),
        days,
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
