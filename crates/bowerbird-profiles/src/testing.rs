//! Profiles for tests, whose numbers no change to the shipped ones moves.
#![allow(clippy::expect_used, reason = "test setup")]

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::Profile;
use bowerbird_core::id::ProfileId;
use serde_json::{Value, json};

use crate::Profiles;

/// `uhd-web`, `uhd-bluray`, `hd-web`, `hd-bluray` and the shipped `any`.
pub fn examples() -> BTreeMap<ProfileId, Profile> {
    let level = |resolution: &str, min: &str, max: &str, target: &str| {
        let hdr = resolution == "2160p";
        json!({
            "resolution": resolution, "min": min, "max": max, "target": target, "prefer_hdr": hdr,
        })
    };
    let profile = |levels: Value| -> Profile {
        serde_json::from_value(json!({ "levels": levels })).expect("a Profile")
    };
    let mut profiles = crate::shipped_profiles();
    profiles.retain(|id, _| id.as_str() == "any");
    for (id, levels) in [
        (
            "uhd-web",
            json!([
                level("2160p", "4GB/h", "45GB/h", "10GB/h"),
                level("1080p", "1GB/h", "10GB/h", "3GB/h"),
            ]),
        ),
        (
            "uhd-bluray",
            json!([
                level("2160p", "18GB/h", "45GB/h", "30GB/h"),
                level("2160p", "4GB/h", "18GB/h", "10GB/h"),
                level("1080p", "1GB/h", "11GB/h", "8GB/h"),
            ]),
        ),
        (
            "hd-web",
            json!([
                level("1080p", "1GB/h", "10GB/h", "3GB/h"),
                level("720p", "700MB/h", "8GB/h", "2GB/h"),
            ]),
        ),
        (
            "hd-bluray",
            json!([level("1080p", "4GB/h", "11GB/h", "8GB/h")]),
        ),
    ] {
        profiles.insert(ProfileId::new(id), profile(levels));
    }
    profiles
}

impl Profiles {
    /// [`examples`], as Config holds them.
    pub fn examples() -> Self {
        Self::new(tokio::sync::watch::channel(Arc::new(examples())).1)
    }
}
