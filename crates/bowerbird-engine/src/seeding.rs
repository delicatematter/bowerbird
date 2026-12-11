//! When a placed Download leaves the client. Pure: ratio and time are passed in.

use std::time::Duration;

use crate::download_settings::{AfterPlacing, DownloadSettings};

/// Why the placed Download should go now, if it should. `ratio` is `None` where the client
/// does not say; `seeded` counts from placing.
pub(crate) fn removal(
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

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(86_400);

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
        assert_eq!(removal(&keep, Some(50.0), DAY * 3650), None);
    }

    #[test]
    fn removed_at_once_when_set_to_remove() {
        let remove = settings(AfterPlacing::Remove, None, None);
        assert!(removal(&remove, None, Duration::ZERO).is_some());
    }

    #[test]
    fn kept_until_the_ratio_is_reached() {
        let ratio = settings(AfterPlacing::Keep, Some(2.0), None);
        assert_eq!(removal(&ratio, Some(1.99), DAY * 365), None);
        assert_eq!(removal(&ratio, None, DAY * 365), None, "client never says");
        assert_eq!(
            removal(&ratio, Some(2.0), DAY).as_deref(),
            Some("seeded to ratio 2.00, the limit is 2")
        );
    }

    #[test]
    fn kept_until_the_days_are_up() {
        let days = settings(AfterPlacing::Keep, None, Some(14.0));
        assert_eq!(removal(&days, Some(9.0), DAY * 13), None);
        assert_eq!(
            removal(&days, None, DAY * 14).as_deref(),
            Some("seeded 14.0 days, the limit is 14")
        );
    }

    #[test]
    fn whichever_limit_comes_first() {
        let both = settings(AfterPlacing::Keep, Some(1.0), Some(7.0));
        assert!(removal(&both, Some(1.0), DAY).is_some());
        assert!(removal(&both, Some(0.1), DAY * 7).is_some());
        assert_eq!(removal(&both, Some(0.1), DAY), None);
    }
}
