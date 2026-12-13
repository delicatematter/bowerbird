//! `bowerbird-indexers` at bfe6efea: two Rate limits, one paused.

use std::path::PathBuf;

use bowerbird_core::id::IndexerId;
use bowerbird_http::{RateLimitState, RateLimitStore};
use bowerbird_store::{Store, Tables};

use crate::StoredRateLimits;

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
    let limits = StoredRateLimits::new(Store::new(path, AREAS));
    let midnight = 1_797_120_000;
    let day = midnight / 86_400;
    limits
        .save(
            &IndexerId::new("kept-indexer"),
            RateLimitState {
                due_at: midnight + 18_000,
                paused_until: Some(midnight + 21_600),
                quota_day: day,
                quota_used: 12,
            },
        )
        .await
        .unwrap();
    limits
        .save(
            &IndexerId::new("kept-feed"),
            RateLimitState {
                due_at: midnight + 18_000,
                paused_until: None,
                quota_day: day,
                quota_used: 0,
            },
        )
        .await
        .unwrap();
}
