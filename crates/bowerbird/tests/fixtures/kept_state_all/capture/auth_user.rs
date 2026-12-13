//! `bowerbird-auth` at bfe6efea, in `user.rs`: two users.

use std::path::PathBuf;

use bowerbird_core::id::{ProfileId, SessionId, UserId};
use bowerbird_store::{Store, Tables};

use super::{UserRecord, write};
use crate::password;

macro_rules! area {
    ($area:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
        }
    };
}

const AREAS: &[Tables] = &[
    area!("events"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];

const AT: &str = "2026-12-13T05:00:00Z";

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    let hash = password::hash("kept across builds").unwrap();
    Store::new(path, AREAS)
        .call(move |connection| {
            write(
                connection,
                &UserRecord {
                    id: "user_KeptStateAll00001".parse().unwrap(),
                    email: "kept-state@example.com".parse().unwrap(),
                    display_name: Some("Kept".into()),
                    password_hash: Some(hash),
                    sessions_ended_through: Some(
                        "session_KeptStateAll00001".parse::<SessionId>().unwrap(),
                    ),
                    new_want_profile_id: Some(ProfileId::new("hd")),
                    added_at: AT.into(),
                },
            )?;
            write(
                connection,
                &UserRecord {
                    id: "user_KeptStateAll00002".parse::<UserId>().unwrap(),
                    email: "kept-oidc@example.com".parse().unwrap(),
                    display_name: None,
                    password_hash: None,
                    sessions_ended_through: None,
                    new_want_profile_id: None,
                    added_at: AT.into(),
                },
            )
        })
        .await
        .unwrap();
}
