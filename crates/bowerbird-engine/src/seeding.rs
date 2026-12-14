//! When a Download leaves the client. Pure: ratio and time are passed in.

use std::time::Duration;

use bowerbird_core::{RefusalCause, SeedRule, Span};
use bowerbird_core::{SeedingRule, SeedingWhen};

/// Why the placed Download should go now, if it should. `ratio` is `None` where the client
/// does not say; `seeded` counts from placing. Its Tracker's `seeding` never removes it
/// before the site's `rule` is met, so removing never earns the account a hit-and-run.
pub(crate) fn removal(
    seeding: &SeedingRule,
    rule: Option<&SeedRule>,
    ratio: Option<f64>,
    seeded: Duration,
) -> Option<String> {
    match rule {
        Some(rule) if !met(rule, ratio, seeded) => None,
        Some(_) => {
            rule_said(seeding, ratio, seeded).map(|reason| format!("{reason}, seed rule met"))
        }
        None => rule_said(seeding, ratio, seeded),
    }
}

/// Whether the site's unmet `rule` is all that keeps the Download: its Tracker's rule would
/// remove it.
pub(crate) fn held_by_rule(
    seeding: &SeedingRule,
    rule: &SeedRule,
    ratio: Option<f64>,
    seeded: Duration,
) -> bool {
    !met(rule, ratio, seeded) && rule_said(seeding, ratio, seeded).is_some()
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

/// Why a Download seeding out its `rule` should go now, if it should: its Tracker's rule
/// does not apply, as nothing was placed from it.
pub(crate) fn seeded_out(rule: &SeedRule, ratio: Option<f64>, seeded: Duration) -> Option<String> {
    met(rule, ratio, seeded).then(|| "seed rule met".to_owned())
}

/// Why a Managed `seeding` removes the Download now. A ratio the client does not say never
/// meets its condition. Unmanaged never removes, nor does a rule with no condition, which
/// `settings_save` refuses.
fn rule_said(seeding: &SeedingRule, ratio: Option<f64>, seeded: Duration) -> Option<String> {
    if !seeding.managed {
        return None;
    }
    let by_ratio = seeding.ratio.map(|limit| match ratio {
        Some(ratio) if ratio >= limit => Some(format!("ratio {ratio:.2} reached {limit}")),
        _ => None,
    });
    let by_time = seeding.seed_time.map(|limit| {
        (seeded >= limit.to_std()).then(|| {
            let seeded = Span::from_seconds(seeded.as_secs());
            format!("seeded {seeded}, the rule is {limit}")
        })
    });
    let checked: Vec<Option<String>> = [by_ratio, by_time].into_iter().flatten().collect();
    let every = checked.iter().all(Option::is_some);
    let met: Vec<String> = checked.into_iter().flatten().collect();
    let enough = !met.is_empty()
        && match seeding.when {
            SeedingWhen::Any => true,
            SeedingWhen::All => every,
        };
    enough.then(|| met.join(" and "))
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

    fn managed(ratio: Option<f64>, days: Option<u32>, when: SeedingWhen) -> SeedingRule {
        SeedingRule {
            managed: true,
            ratio,
            seed_time: days.map(Span::days),
            when,
        }
    }

    #[test]
    fn unmanaged_is_kept_however_long_it_seeds() {
        let unmanaged = SeedingRule::UNMANAGED;
        assert_eq!(removal(&unmanaged, None, Some(50.0), DAY * 365), None);
        let off = SeedingRule {
            managed: false,
            ..managed(Some(1.0), Some(1), SeedingWhen::Any)
        };
        assert_eq!(removal(&off, None, Some(50.0), DAY * 365), None);
    }

    #[test]
    fn a_seed_time_of_0s_removes_at_once() {
        let at_once = managed(None, Some(0), SeedingWhen::Any);
        assert!(removal(&at_once, None, None, Duration::ZERO).is_some());
    }

    #[test]
    fn any_is_whichever_comes_first() {
        let any = managed(Some(2.0), Some(5), SeedingWhen::Any);
        assert_eq!(removal(&any, None, Some(1.9), DAY * 4), None);
        assert_eq!(
            removal(&any, None, Some(2.0), DAY * 4).as_deref(),
            Some("ratio 2.00 reached 2")
        );
        assert_eq!(
            removal(&any, None, Some(0.1), DAY * 5).as_deref(),
            Some("seeded 5d, the rule is 5d")
        );
    }

    #[test]
    fn all_waits_for_both() {
        let all = managed(Some(2.0), Some(5), SeedingWhen::All);
        assert_eq!(removal(&all, None, Some(2.0), DAY * 4), None);
        assert_eq!(removal(&all, None, Some(0.1), DAY * 5), None);
        assert_eq!(
            removal(&all, None, Some(2.0), DAY * 5).as_deref(),
            Some("ratio 2.00 reached 2 and seeded 5d, the rule is 5d")
        );
    }

    #[test]
    fn a_ratio_the_client_does_not_say_never_meets_its_condition() {
        let any = managed(Some(2.0), Some(5), SeedingWhen::Any);
        assert_eq!(removal(&any, None, None, DAY * 4), None);
        assert!(removal(&any, None, None, DAY * 5).is_some());
        let all = managed(Some(2.0), Some(5), SeedingWhen::All);
        assert_eq!(removal(&all, None, None, DAY * 365), None);
        let ratio = managed(Some(2.0), None, SeedingWhen::Any);
        assert_eq!(removal(&ratio, None, None, DAY * 365), None);
    }

    #[test]
    fn a_rule_with_no_condition_never_removes() {
        for when in [SeedingWhen::Any, SeedingWhen::All] {
            let empty = managed(None, None, when);
            assert_eq!(removal(&empty, None, Some(50.0), DAY * 365), None);
        }
    }

    #[test]
    fn the_site_s_rule_holds_the_tracker_s_until_met() {
        let at_once = managed(None, Some(0), SeedingWhen::Any);
        let hours = rule(None, Some(72.0));
        assert_eq!(removal(&at_once, Some(&hours), Some(5.0), HOUR * 71), None);
        assert!(removal(&at_once, Some(&hours), None, HOUR * 72).is_some());

        let days = managed(None, Some(1), SeedingWhen::Any);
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
    fn seeding_out_ignores_the_tracker_s_rule() {
        let hours = rule(Some(1.0), Some(72.0));
        assert_eq!(seeded_out(&hours, Some(0.5), HOUR * 71), None);
        assert!(seeded_out(&hours, None, HOUR * 72).is_some());
        assert!(seeded_out(&hours, Some(1.0), HOUR).is_some());
    }

    #[test]
    fn the_rule_holds_only_what_the_tracker_s_rule_would_remove() {
        let hours = rule(None, Some(72.0));
        assert!(!held_by_rule(&SeedingRule::UNMANAGED, &hours, None, HOUR));
        let at_once = managed(None, Some(0), SeedingWhen::Any);
        assert!(held_by_rule(&at_once, &hours, None, HOUR));
        assert!(!held_by_rule(&at_once, &hours, None, HOUR * 72));
    }
}
