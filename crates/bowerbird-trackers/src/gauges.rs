//! Each Tracker's daily quota and its limit, and Sign-in hold, and every rate-limited service's pause, as
//! `/metrics` shows them. Read on a scrape, as `tracker_list` reads them.

use std::sync::Arc;

use bowerbird_http::RateLimitKey;

use crate::sign_in::StandingDetail;
use crate::trackers::Trackers;

impl Trackers {
    /// Sets these gauges into `recorder`: only Trackers in Config get a series.
    pub async fn set_gauges(&self, recorder: Arc<dyn metrics::Recorder + Send + Sync>) {
        let http = self.http();
        let items = self.items();
        let mut trackers = Vec::new();
        for (id, item) in items.iter() {
            let key = RateLimitKey::Tracker(id.clone());
            let quota = http.quota(&key).await;
            let held = matches!(self.standing(id, item).await, StandingDetail::Held(_));
            trackers.push((id.to_string(), quota, held));
        }
        let mut paused = Vec::new();
        for key in http.rate_limit_keys() {
            if matches!(&key, RateLimitKey::Tracker(id) if !items.contains_key(id)) {
                continue;
            }
            if let Ok(until) = http.paused_until(&key).await {
                paused.push((key.service(), until));
            }
        }
        metrics::with_local_recorder(&*recorder, || {
            for (tracker, quota, held) in trackers {
                if let Some(quota) = quota {
                    metrics::gauge!("bowerbird_tracker_quota_remaining", "tracker" => tracker.clone())
                        .set(f64::from(quota.left()));
                    metrics::gauge!("bowerbird_tracker_quota_limit", "tracker" => tracker.clone())
                        .set(f64::from(quota.per_day));
                }
                metrics::gauge!("bowerbird_tracker_sign_in_held", "tracker" => tracker)
                    .set(f64::from(u8::from(held)));
            }
            for (service, until) in paused {
                metrics::gauge!("bowerbird_rate_limit_paused", "service" => service.clone())
                    .set(f64::from(u8::from(until.is_some())));
                if let Some(until) = until {
                    metrics::gauge!("bowerbird_rate_limit_resumes_timestamp_seconds", "service" => service)
                        .set(until as f64);
                }
            }
        });
    }
}
