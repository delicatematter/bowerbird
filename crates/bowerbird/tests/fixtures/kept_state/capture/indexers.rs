//! `bowerbird-indexers` at 4ae39ba5, a child of `sign_in_hold.rs`: the `example` Indexer's
//! form sign-in held, as a refused sign-in keeps it.

use std::path::PathBuf;

use bowerbird_core::id::IndexerId;
use bowerbird_core::{Access, ErrorKind, OperationError};
use bowerbird_core::store::Store;

use super::{Hold, HoldWhy, SignInHoldRecord, write};

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_DB").unwrap());
    let indexer = IndexerId::new("example");
    let hold = Hold {
        error: OperationError::new(ErrorKind::Unauthenticated, "wrong user name or password")
            .with_hint("check the Indexer's username and password"),
        challenge: false,
        since: 1_797_138_000,
        why: HoldWhy::Refused,
    };
    let access = Access::default()
        .with("username", "not-a-user")
        .with("password", "not-a-password");
    let stored = SignInHoldRecord::new(&indexer, &hold, &access)
        .await
        .unwrap();
    Store::open(path, AREAS)
        .unwrap()
        .call(move |connection| write(connection, &stored))
        .await
        .unwrap();
}

include!("kept_state_areas.rs");
