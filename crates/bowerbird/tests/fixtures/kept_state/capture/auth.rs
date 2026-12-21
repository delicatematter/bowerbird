//! `bowerbird-auth` at 4ae39ba5, a child of `token.rs`: two Tokens as MCP login adds them,
//! one revoked.

use std::path::PathBuf;

use bowerbird_core::Caller;
use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::store::Store;

use super::{add, revoke};

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_DB").unwrap());
    Store::open(path, AREAS)
        .unwrap()
        .call(|connection| {
            let user: UserId = connection
                .query_row(
                    "SELECT id FROM user WHERE email = 'kept-state@example.com'",
                    [],
                    |row| row.get::<_, String>(0),
                )?
                .parse()
                .unwrap();
            let now = bowerbird_core::date::now_seconds();
            let kept = TokenId::generate();
            add(connection, &kept, &user, "Example agent", now, now + 365 * 86_400)?;
            let revoked = TokenId::generate();
            add(connection, &revoked, &user, "Old agent", now, now + 365 * 86_400)?;
            revoke(connection, &revoked, &Caller::User(user))?;
            Ok(())
        })
        .await
        .unwrap();
}

include!("kept_state_areas.rs");
