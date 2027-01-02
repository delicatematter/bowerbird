use bowerbird_core::config_patch::ConfigPatch;
use bowerbird_http::RateLimit;
use serde_json::{Map, Value};

/// How `settings.yaml` changed since version 1, oldest first. The steps are in
/// docs/architecture/config.md.
pub const PATCHES: &[ConfigPatch] = &[ConfigPatch {
    note: "A rate limit counts calls per minute or per hour, and has no daily limit",
    changed: &[],
    migrate: Some(migrate_rate_limits),
}];

fn migrate_rate_limits(settings: &mut Map<String, Value>) -> Result<(), String> {
    for source in ["tmdb", "tvdb"] {
        if let Some(section) = settings.get_mut(source).and_then(Value::as_object_mut) {
            RateLimit::migrate(section).map_err(|error| format!("{source}.{error}"))?;
        }
    }
    Ok(())
}
