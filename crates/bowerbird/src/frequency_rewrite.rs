//! #1281: no key names a unit of time. A start rewrites what an older build wrote, before
//! settings and Config load it: `trackers.comb_per_hour` as `trackers.comb`, and a Rate
//! limit's `per_minute` and `per_day` as `calls` and `quota`, in `tmdb.rate_limit` and in each
//! Tracker and Tracker script. A number that is not 0 or more is left as written, so the load
//! refuses it by its key.

use bowerbird_core::{Frequency, Span};
use bowerbird_indexers::{Tracker, TrackerScript};
use serde_json::Value;

use crate::folders::Folders;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Rewritten {
    settings: bool,
    trackers: Vec<String>,
    scripts: Vec<String>,
}

impl Rewritten {
    pub(crate) fn log(&self) {
        if *self != Self::default() {
            tracing::info!(
                settings = self.settings,
                trackers = ?self.trackers,
                scripts = ?self.scripts,
                "counts per time rewritten: their keys name no unit"
            );
        }
    }
}

/// After [`crate::tracker_rename::run`], which moves the old folders and section. Blocks on
/// file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<Rewritten> {
    let config = folders.state.join("config");
    let comb = bowerbird_settings::rewrite_section_before_load(&folders.state, "trackers", comb)?;
    let tmdb = bowerbird_settings::rewrite_section_before_load(&folders.state, "tmdb", item)?;
    Ok(Rewritten {
        settings: comb || tmdb,
        trackers: bowerbird_config::rewrite_each_before_load::<Tracker>(&config, item)?,
        scripts: bowerbird_config::rewrite_each_before_load::<TrackerScript>(&config, item)?,
    })
}

/// The `trackers` section with `comb_per_hour` as `comb`: a whole number an hour, else one
/// search per the nearest whole second.
fn comb(section: &Value) -> Option<Value> {
    let mut section = section.as_object()?.clone();
    let per_hour = section.remove("comb_per_hour")?.as_f64()?;
    if !per_hour.is_finite() || per_hour < 0.0 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite and 0 or more; `as` saturates"
    )]
    let comb = if per_hour.fract() == 0.0 {
        Frequency::new(per_hour as u32, Span::hours(1))
    } else {
        match (3600.0 / per_hour).round() as u64 {
            // Left as is, so the load refuses the old key.
            0 => return None,
            seconds => Frequency::new(1, Span::from_seconds(seconds)),
        }
    };
    section.insert("comb".to_owned(), comb.to_string().into());
    Some(Value::Object(section))
}

/// An item, or the `tmdb` section, whose `rate_limit` has `per_minute` or `per_day`.
fn item(item: &Value) -> Option<Value> {
    let mut item = item.as_object()?.clone();
    let limit = item.get_mut("rate_limit")?.as_object_mut()?;
    let mut rewrote = false;
    for (old, new, per) in [
        ("per_minute", "calls", Span::minutes(1)),
        ("per_day", "quota", Span::days(1)),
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
                &json!({"script": "x", "rate_limit": {"per_minute": 6, "burst": 1, "per_day": 100}})
            ),
            Some(
                json!({"script": "x", "rate_limit": {"calls": "6/m", "burst": 1, "quota": "100/d"}})
            )
        );
        assert_eq!(
            item(&json!({"rate_limit": {"per_minute": 0, "burst": 2, "per_day": null}})),
            Some(json!({"rate_limit": {"calls": "0/m", "burst": 2}}))
        );
        assert_eq!(
            item(&json!({"rate_limit": {"calls": "6/m", "burst": 1}})),
            None
        );
        assert_eq!(item(&json!({"api_key": "tmdb.key"})), None);
        assert_eq!(item(&json!({"rate_limit": {"per_minute": -1}})), None);
        assert_eq!(item(&json!({"rate_limit": {"per_minute": 1.5}})), None);
    }

    #[test]
    fn an_old_comb_reads_as_the_same_pace() {
        let comb_of = |per_hour: Value| comb(&json!({"comb_per_hour": per_hour}));
        assert_eq!(comb_of(json!(2)), Some(json!({"comb": "2/h"})));
        assert_eq!(comb_of(json!(2.0)), Some(json!({"comb": "2/h"})));
        assert_eq!(comb_of(json!(0)), Some(json!({"comb": "0/h"})));
        assert_eq!(comb_of(json!(0.5)), Some(json!({"comb": "1/2h"})));
        assert_eq!(comb_of(json!(1.5)), Some(json!({"comb": "1/40m"})));
        assert_eq!(comb_of(json!(-1)), None);
        assert_eq!(comb_of(json!(7200.5)), None);
        assert_eq!(comb_of(json!("often")), None);
        assert_eq!(comb(&json!({"comb": "4/h"})), None);
    }
}
