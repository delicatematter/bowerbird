//! #1281: no key names a unit of time. A start rewrites what an older build wrote, before
//! settings and Config load it: a Rate limit's `per_minute` and `per_day` as `calls` and
//! `daily`, and the `burst` beside them as `at_once`, in `tmdb.rate_limit` and in each Tracker and Adapter. A number that is not 0
//! or more is left as written, so the load refuses it by its key.

use bowerbird_core::{Frequency, Span};
use bowerbird_indexers::{Adapter, Tracker};
use serde_json::Value;

use crate::folders::Folders;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Rewritten {
    settings: bool,
    trackers: Vec<String>,
    adapters: Vec<String>,
}

impl Rewritten {
    pub(crate) fn log(&self) {
        if *self != Self::default() {
            tracing::info!(
                settings = self.settings,
                trackers = ?self.trackers,
                adapters = ?self.adapters,
                "counts per time rewritten: their keys name no unit"
            );
        }
    }
}

/// After [`crate::tracker_rename::run`], which moves the old folders and section. Blocks on
/// file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<Rewritten> {
    let config = folders.state.join("config");
    Ok(Rewritten {
        settings: bowerbird_settings::rewrite_section_before_load(&folders.state, "tmdb", item)?,
        trackers: bowerbird_settings::config::rewrite_each_before_load::<Tracker>(&config, item)?,
        adapters: bowerbird_settings::config::rewrite_each_before_load::<Adapter>(&config, item)?,
    })
}

/// An item, or the `tmdb` section, whose `rate_limit` has `per_minute` or `per_day`.
fn item(item: &Value) -> Option<Value> {
    let mut item = item.as_object()?.clone();
    let limit = item.get_mut("rate_limit")?.as_object_mut()?;
    let mut rewrote = false;
    for (old, new, per) in [
        ("per_minute", "calls", Span::minutes(1)),
        ("per_day", "daily", Span::days(1)),
    ] {
        let Some(count) = limit.remove(old) else {
            continue;
        };
        if !count.is_null() {
            let count = u32::try_from(count.as_u64()?).ok()?;
            limit.insert(
                new.to_owned(),
                Frequency::new(count, per).to_string().into(),
            );
        }
        rewrote = true;
    }
    if rewrote && let Some(burst) = limit.remove("burst") {
        limit.insert("at_once".to_owned(), burst);
    }
    rewrote.then_some(Value::Object(item))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_old_rate_limit_reads_as_calls_and_a_daily_quota() {
        assert_eq!(
            item(
                &json!({"adapter": "x", "rate_limit": {"per_minute": 6, "burst": 1, "per_day": 100}})
            ),
            Some(
                json!({"adapter": "x", "rate_limit": {"calls": "6/m", "at_once": 1, "daily": "100/d"}})
            )
        );
        assert_eq!(
            item(&json!({"rate_limit": {"per_minute": 0, "burst": 2, "per_day": null}})),
            Some(json!({"rate_limit": {"calls": "0/m", "at_once": 2}}))
        );
        assert_eq!(
            item(&json!({"rate_limit": {"calls": "6/m", "at_once": 1}})),
            None
        );
        assert_eq!(item(&json!({"api_key": "tmdb.key"})), None);
        assert_eq!(item(&json!({"rate_limit": {"per_minute": -1}})), None);
        assert_eq!(item(&json!({"rate_limit": {"per_minute": 1.5}})), None);
    }
}
