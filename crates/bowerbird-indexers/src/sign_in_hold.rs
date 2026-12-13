//! Sign-in holds in the Store: a restart must not post a password the site may have
//! counted (#675).

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::FailingCause;
use bowerbird_core::{Access, ErrorKind, OperationError, date};
use bowerbird_secrets::hashed;
use bowerbird_store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

bowerbird_core::text_enum! {
    /// Why a form sign-in is held.
    pub enum HoldWhy ("hold why") {
        /// The site turned it down: a wrong password, a second factor, a CAPTCHA.
        Refused = "refused",
        /// Its credentials left and no sign-in came back: a timeout or reset after the
        /// POST, an unreadable landing page, a 429.
        Unanswered = "unanswered",
    }
}

/// A Sign-in hold: why no form sign-in is tried, and since when.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SignInHold {
    pub since: String,
    pub why: HoldWhy,
    /// The error each Feed poll and search fails with meanwhile.
    pub message: String,
}

/// A hold as a Site session keeps it.
#[derive(Clone)]
pub(crate) struct Hold {
    pub(crate) error: OperationError,
    /// A Challenge, which a later Sign-in of the script may get past.
    pub(crate) challenge: bool,
    pub(crate) since: i64,
    pub(crate) why: HoldWhy,
}

impl Hold {
    pub(crate) fn served(&self) -> SignInHold {
        SignInHold {
            since: date::timestamp(self.since),
            why: self.why,
            message: self.error.message.clone(),
        }
    }
}

/// An `indexer_sign_in_hold` body.
#[derive(Serialize, Deserialize)]
pub(crate) struct SignInHoldRecord {
    indexer_id: IndexerId,
    #[serde(with = "date::stored")]
    since: i64,
    why: HoldWhy,
    challenge: bool,
    kind: ErrorKind,
    message: String,
    hint: Option<String>,
    failing: Option<FailingCause>,
    /// Argon2 of the Access the sign-in was made with, so a Secret changed even while
    /// Bowerbird was stopped releases the hold.
    access: String,
}

impl SignInHoldRecord {
    /// Hashes `access`: tens of milliseconds of CPU, so on the blocking pool.
    pub(crate) async fn new(
        indexer_id: &IndexerId,
        hold: &Hold,
        access: &Access,
    ) -> Result<Self, OperationError> {
        let input = access.hash_input();
        let hashed =
            blocking(move || hashed::hash(&input).map_err(|error| error.to_string())).await?;
        Ok(Self {
            indexer_id: indexer_id.clone(),
            since: hold.since,
            why: hold.why,
            challenge: hold.challenge,
            kind: hold.error.kind,
            message: hold.error.message.clone(),
            hint: hold.error.hint.clone(),
            failing: hold.error.indexer_failing,
            access: hashed,
        })
    }

    pub(crate) async fn made_with(&self, access: &Access) -> Result<bool, OperationError> {
        let (input, stored) = (access.hash_input(), self.access.clone());
        blocking(move || Ok(hashed::verify(&input, &stored))).await
    }

    pub(crate) fn hold(&self) -> Hold {
        let mut error = OperationError::new(self.kind, self.message.clone());
        error.hint.clone_from(&self.hint);
        error.indexer_failing = self.failing;
        Hold {
            error,
            challenge: self.challenge,
            since: self.since,
            why: self.why,
        }
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, OperationError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())
        .flatten()
        .map_err(|error| {
            OperationError::new(
                ErrorKind::Internal,
                format!("a Sign-in hold's hash: {error}"),
            )
        })
}

pub(crate) fn read(
    c: &Connection,
    indexer: &IndexerId,
) -> Result<Option<SignInHoldRecord>, StoreError> {
    c.query_row(
        "SELECT body FROM indexer_sign_in_hold WHERE indexer_id = ?1",
        [indexer.as_str()],
        |row| row.get::<_, String>(0),
    )
    .optional()?
    .map(|body| record::decode("indexer_sign_in_hold", indexer.as_str(), &body))
    .transpose()
}

pub(crate) fn write(c: &Connection, stored: &SignInHoldRecord) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO indexer_sign_in_hold (indexer_id, body) VALUES (?1, ?2)
         ON CONFLICT (indexer_id) DO UPDATE SET body = excluded.body",
        params![stored.indexer_id.as_str(), record::encode(stored)?],
    )?;
    Ok(())
}

pub(crate) fn delete(c: &Connection, indexer: &IndexerId) -> Result<(), StoreError> {
    c.execute(
        "DELETE FROM indexer_sign_in_hold WHERE indexer_id = ?1",
        [indexer.as_str()],
    )?;
    Ok(())
}
