//! Each Tracker's Sign-in hold and every rate-limited service's pause, as `/metrics` shows them. Read on a scrape, as `tracker_list` reads them.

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
            let held = matches!(self.standing(id, item).await, StandingDetail::Held(_));
            trackers.push((id.to_string(), held));
        }
        let mut paused = Vec::new();
        for key in http.rate_limit_keys() {
            if matches!(&key, RateLimitKey::Tracker(id) if !items.contains_key(id)) {
                continue;
            }
            paused.push((key.service(), http.paused_until(&key)));
        }
        metrics::with_local_recorder(&*recorder, || {
            for (tracker, held) in trackers {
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
