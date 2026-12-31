//! When a Download leaves the client. Pure: ratio and time are passed in.

use std::time::Duration;

use bowerbird_core::{RefusalCause, Span};
use bowerbird_core::{RemoveWhen, SeedingRule};

/// Why its Tracker's `remove_seeded` removes the Download now, if it does. `ratio` is `None` where
/// the client does not say, which never meets its condition; `seeded` counts from placing,
/// or from when its Job let go of it. Unmanaged never removes, nor does a rule with no
/// condition, which `settings_save` refuses.
pub(crate) fn removal(
    seeding: &SeedingRule,
    ratio: Option<f64>,
    seeded: Duration,
) -> Option<String> {
    if !seeding.enabled {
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
        && match seeding.remove_when {
            RemoveWhen::Any => true,
            RemoveWhen::All => every,
        };
    enough.then(|| met.join(" and "))
}

/// Whether the Download was complete when its Release was refused for `cause`. A canceled
/// one is removed at once, whatever it holds.
pub(crate) fn complete_when_refused(cause: RefusalCause) -> bool {
    match cause {
        RefusalCause::NotAdded
        | RefusalCause::Failed
        | RefusalCause::NotStarted
        | RefusalCause::Stalled
        | RefusalCause::Vanished
        | RefusalCause::WrongTorrent
        | RefusalCause::LargerThanListed
        | RefusalCause::OtherTitle
        | RefusalCause::Canceled
        | RefusalCause::RuledOut
        | RefusalCause::Bettered => false,
        RefusalCause::Short
        | RefusalCause::Processor
        | RefusalCause::Verify
        | RefusalCause::Sample
        | RefusalCause::BelowClaim
        | RefusalCause::NotBetter
        | RefusalCause::NoVideo
        | RefusalCause::NotMedia
        | RefusalCause::HoldsProgram
        | RefusalCause::WrongVideo
        | RefusalCause::WrongLanguage
        | RefusalCause::OtherLength
        | RefusalCause::NoAudio
        | RefusalCause::Unchecked
        | RefusalCause::Unsure => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(86_400);

    fn managed(ratio: Option<f64>, days: Option<u32>, when: RemoveWhen) -> SeedingRule {
        SeedingRule {
            enabled: true,
            ratio,
            seed_time: days.map(Span::days),
            remove_when: when,
        }
    }

    #[test]
    fn unmanaged_is_kept_however_long_it_seeds() {
        let unmanaged = SeedingRule::UNMANAGED;
        assert_eq!(removal(&unmanaged, Some(50.0), DAY * 365), None);
        let off = SeedingRule {
            enabled: false,
            ..managed(Some(1.0), Some(1), RemoveWhen::Any)
        };
        assert_eq!(removal(&off, Some(50.0), DAY * 365), None);
    }

    #[test]
    fn a_seed_time_of_0s_removes_at_once() {
        let at_once = managed(None, Some(0), RemoveWhen::Any);
        assert!(removal(&at_once, None, Duration::ZERO).is_some());
    }

    #[test]
    fn any_is_whichever_comes_first() {
        let any = managed(Some(2.0), Some(5), RemoveWhen::Any);
        assert_eq!(removal(&any, Some(1.9), DAY * 4), None);
        assert_eq!(
            removal(&any, Some(2.0), DAY * 4).as_deref(),
            Some("ratio 2.00 reached 2")
        );
        assert_eq!(
            removal(&any, Some(0.1), DAY * 5).as_deref(),
            Some("seeded 5d, the rule is 5d")
        );
    }

    #[test]
    fn all_waits_for_both() {
        let all = managed(Some(2.0), Some(5), RemoveWhen::All);
        assert_eq!(removal(&all, Some(2.0), DAY * 4), None);
        assert_eq!(removal(&all, Some(0.1), DAY * 5), None);
        assert_eq!(
            removal(&all, Some(2.0), DAY * 5).as_deref(),
            Some("ratio 2.00 reached 2 and seeded 5d, the rule is 5d")
        );
    }

    #[test]
    fn a_ratio_the_client_does_not_say_never_meets_its_condition() {
        let any = managed(Some(2.0), Some(5), RemoveWhen::Any);
        assert_eq!(removal(&any, None, DAY * 4), None);
        assert!(removal(&any, None, DAY * 5).is_some());
        let all = managed(Some(2.0), Some(5), RemoveWhen::All);
        assert_eq!(removal(&all, None, DAY * 365), None);
        let ratio = managed(Some(2.0), None, RemoveWhen::Any);
        assert_eq!(removal(&ratio, None, DAY * 365), None);
    }

    #[test]
    fn a_rule_with_no_condition_never_removes() {
        for when in [RemoveWhen::Any, RemoveWhen::All] {
            let empty = managed(None, None, when);
            assert_eq!(removal(&empty, Some(50.0), DAY * 365), None);
        }
    }
}
