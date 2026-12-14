//! When a Download leaves the client. Pure: ratio and time are passed in.

use std::time::Duration;

use bowerbird_core::{RefusalCause, SeedRule};

use crate::download_settings::{AfterPlacing, DownloadSettings};

/// Why the placed Download should go now, if it should. `ratio` is `None` where the client
/// does not say; `seeded` counts from placing. No setting removes it before the site's
/// `rule` is met, so removing never earns the account a hit-and-run.
pub(crate) fn removal(
    settings: &DownloadSettings,
    rule: Option<&SeedRule>,
    ratio: Option<f64>,
    seeded: Duration,
) -> Option<String> {
    match rule {
        Some(rule) if !met(rule, ratio, seeded) => None,
        Some(_) => {
            settings_said(settings, ratio, seeded).map(|reason| format!("{reason}, seed rule met"))
        }
        None => settings_said(settings, ratio, seeded),
    }
}

/// Whether the site's unmet `rule` is all that keeps the Download: a setting would remove it.
pub(crate) fn held_by_rule(
    settings: &DownloadSettings,
    rule: &SeedRule,
    ratio: Option<f64>,
    seeded: Duration,
) -> bool {
    !met(rule, ratio, seeded) && settings_said(settings, ratio, seeded).is_some()
}

/// The rule a Download its Job lets go of unplaced (refused or cancelled) seeds out before
/// it is removed; `None` removes it now. Only a `complete` Download stays: trackers count
/// a snatch when a download completes, and an incomplete one cannot seed what it lacks.
/// #1018: a site that states no rule gets one here.
pub(crate) fn seed_out(rule: Option<&SeedRule>, complete: bool) -> Option<&SeedRule> {
    rule.filter(|rule| complete && !met(rule, None, Duration::ZERO))
}

/// Whether the Download was complete when its Release was refused for `cause`.
pub(crate) fn complete_when_refused(cause: RefusalCause) -> bool {
    match cause {
        RefusalCause::NotAdded
        | RefusalCause::Failed
        | RefusalCause::NotStarted
        | RefusalCause::Stalled
        | RefusalCause::Vanished
        | RefusalCause::WrongTorrent => false,
        RefusalCause::Short
        | RefusalCause::Processor
        | RefusalCause::Verify
        | RefusalCause::NoVideo
        | RefusalCause::WrongVideo
        | RefusalCause::Unchecked => true,
    }
}

/// Why a Download seeding out its `rule` should go now, if it should: no setting applies,
/// as nothing was placed from it.
pub(crate) fn seeded_out(rule: &SeedRule, ratio: Option<f64>, seeded: Duration) -> Option<String> {
    met(rule, ratio, seeded).then(|| "seed rule met".to_owned())
}

fn settings_said(
    settings: &DownloadSettings,
    ratio: Option<f64>,
    seeded: Duration,
) -> Option<String> {
    if settings.after_placing == AfterPlacing::Remove {
        return Some("placed, and downloads.after_placing is remove".to_owned());
    }
    if let (Some(limit), Some(ratio)) = (settings.remove_at_ratio, ratio)
        && ratio >= limit
    {
        return Some(format!("seeded to ratio {ratio:.2}, the limit is {limit}"));
    }
    let days = seeded.as_secs_f64() / 86_400.0;
    match settings.remove_after_days {
        Some(limit) if days >= limit => {
            Some(format!("seeded {days:.1} days, the limit is {limit}"))
        }
        _ => None,
    }
}

/// Met by its ratio or its hours, whichever comes first; a ratio the client does not say
/// never meets it.
fn met(rule: &SeedRule, ratio: Option<f64>, seeded: Duration) -> bool {
    let by_ratio = rule
        .min_ratio
        .zip(ratio)
        .is_some_and(|(min, ratio)| ratio >= min);
    let by_hours = rule
        .min_hours
        .is_some_and(|min| seeded.as_secs_f64() / 3600.0 >= min);
    by_ratio || by_hours
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(86_400);
    const HOUR: Duration = Duration::from_secs(3600);

    fn rule(min_ratio: Option<f64>, min_hours: Option<f64>) -> SeedRule {
        SeedRule {
            min_ratio,
            min_hours,
        }
    }

    fn settings(
        after_placing: AfterPlacing,
        ratio: Option<f64>,
        days: Option<f64>,
    ) -> DownloadSettings {
        DownloadSettings {
            after_placing,
            remove_at_ratio: ratio,
            remove_after_days: days,
            ..DownloadSettings::default()
        }
    }

    #[test]
    fn kept_by_default_however_long_it_seeds() {
        let keep = DownloadSettings::default();
        assert_eq!(removal(&keep, None, Some(50.0), DAY * 3650), None);
    }

    #[test]
    fn removed_at_once_when_set_to_remove() {
        let remove = settings(AfterPlacing::Remove, None, None);
        assert!(removal(&remove, None, None, Duration::ZERO).is_some());
    }

    #[test]
    fn kept_until_the_ratio_is_reached() {
        let ratio = settings(AfterPlacing::Keep, Some(2.0), None);
        assert_eq!(removal(&ratio, None, Some(1.99), DAY * 365), None);
        assert_eq!(
            removal(&ratio, None, None, DAY * 365),
            None,
            "client never says"
        );
        assert_eq!(
            removal(&ratio, None, Some(2.0), DAY).as_deref(),
            Some("seeded to ratio 2.00, the limit is 2")
        );
    }

    #[test]
    fn kept_until_the_days_are_up() {
        let days = settings(AfterPlacing::Keep, None, Some(14.0));
        assert_eq!(removal(&days, None, Some(9.0), DAY * 13), None);
        assert_eq!(
            removal(&days, None, None, DAY * 14).as_deref(),
            Some("seeded 14.0 days, the limit is 14")
        );
    }

    #[test]
    fn whichever_limit_comes_first() {
        let both = settings(AfterPlacing::Keep, Some(1.0), Some(7.0));
        assert!(removal(&both, None, Some(1.0), DAY).is_some());
        assert!(removal(&both, None, Some(0.1), DAY * 7).is_some());
        assert_eq!(removal(&both, None, Some(0.1), DAY), None);
    }

    #[test]
    fn the_site_s_rule_holds_any_setting_until_met() {
        let remove = settings(AfterPlacing::Remove, None, None);
        let hours = rule(None, Some(72.0));
        assert_eq!(removal(&remove, Some(&hours), Some(5.0), HOUR * 71), None);
        assert!(removal(&remove, Some(&hours), None, HOUR * 72).is_some());

        let days = settings(AfterPlacing::Keep, None, Some(1.0));
        assert_eq!(removal(&days, Some(&hours), None, DAY * 2), None);
    }

    #[test]
    fn the_rule_is_met_by_ratio_or_hours_whichever_first() {
        let either = rule(Some(1.0), Some(72.0));
        assert!(met(&either, Some(1.0), HOUR));
        assert!(met(&either, Some(0.2), HOUR * 72));
        assert!(!met(&either, Some(0.99), HOUR * 71));
        assert!(!met(&either, None, HOUR * 71), "client never says");
    }

    #[test]
    fn only_a_complete_download_seeds_out_an_unmet_rule() {
        let hours = rule(None, Some(72.0));
        assert_eq!(seed_out(Some(&hours), true), Some(&hours));
        assert_eq!(seed_out(Some(&hours), false), None, "incomplete");
        assert_eq!(seed_out(None, true), None, "no rule");
        let none_needed = rule(None, Some(0.0));
        assert_eq!(seed_out(Some(&none_needed), true), None, "already met");
    }

    #[test]
    fn seeding_out_ignores_the_settings() {
        let hours = rule(Some(1.0), Some(72.0));
        assert_eq!(seeded_out(&hours, Some(0.5), HOUR * 71), None);
        assert!(seeded_out(&hours, None, HOUR * 72).is_some());
        assert!(seeded_out(&hours, Some(1.0), HOUR).is_some());
    }

    #[test]
    fn the_rule_holds_only_what_a_setting_would_remove() {
        let hours = rule(None, Some(72.0));
        let keep = DownloadSettings::default();
        assert!(!held_by_rule(&keep, &hours, None, HOUR));
        let remove = settings(AfterPlacing::Remove, None, None);
        assert!(held_by_rule(&remove, &hours, None, HOUR));
        assert!(!held_by_rule(&remove, &hours, None, HOUR * 72));
    }
}
