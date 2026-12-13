//! `bowerbird-auth` at bfe6efea, in `token.rs`: a Token and a revoked Session.

use std::path::PathBuf;

use bowerbird_store::{Store, Tables};

use super::{TokenRecord, write};
use crate::session::{self, SessionClaims};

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

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    Store::new(path, AREAS)
        .call(|connection| {
            write(
                connection,
                &TokenRecord {
                    id: "token_KeptStateAll00001".parse().unwrap(),
                    user_id: "user_KeptStateAll00001".parse().unwrap(),
                    name: "kept agent".into(),
                    added_at: "2026-12-13T05:00:00Z".into(),
                    expires_at: "2027-12-13T05:00:00Z".into(),
                },
            )?;
            session::revoke(
                connection,
                &SessionClaims {
                    sub: "user_KeptStateAll00001".parse().unwrap(),
                    jti: "session_KeptStateAll00002".parse().unwrap(),
                    iat: 1_797_138_000,
                    exp: 4_102_444_800,
                },
            )
        })
        .await
        .unwrap();
}
