use bowerbird_core::config_patch::ConfigPatch;
use bowerbird_http::RateLimit;

/// How `trackers.yaml` changed since version 1, oldest first. The steps are in
/// docs/architecture/config.md.
pub const PATCHES: &[ConfigPatch] = &[ConfigPatch {
    note: "A rate limit counts calls per minute or per hour, and has no daily limit",
    changed: &[],
    migrate: Some(RateLimit::migrate),
}];
