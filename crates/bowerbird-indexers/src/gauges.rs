//! Each Indexer's daily quota and its limit, and Sign-in hold, and every rate-limited service's pause, as
//! `/metrics` shows them. Read on a scrape, as `tracker_list` reads them.

use std::sync::Arc;

use bowerbird_http::RateLimitKey;

use crate::indexers::Indexers;
use crate::sign_in::StandingDetail;

impl Indexers {
    /// Sets these gauges into `recorder`: only Indexers in Config get a series.
    pub async fn set_gauges(&self, recorder: Arc<dyn metrics::Recorder + Send + Sync>) {
        let http = self.http();
        let items = self.items();
        let mut indexers = Vec::new();
        for (id, item) in items.iter() {
            let key = RateLimitKey::Indexer(id.clone());
            let quota = http.quota(&key).await;
            let held = matches!(self.standing(id, item).await, StandingDetail::Held(_));
            indexers.push((id.to_string(), quota, held));
        }
        let mut paused = Vec::new();
        for key in http.rate_limit_keys() {
            if matches!(&key, RateLimitKey::Indexer(id) if !items.contains_key(id)) {
                continue;
            }
            if let Ok(until) = http.paused_until(&key).await {
                paused.push((key.service(), until));
            }
        }
        metrics::with_local_recorder(&*recorder, || {
            for (indexer, quota, held) in indexers {
                if let Some(quota) = quota {
                    metrics::gauge!("bowerbird_indexer_quota_remaining", "indexer" => indexer.clone())
                        .set(f64::from(quota.left()));
                    metrics::gauge!("bowerbird_indexer_quota_limit", "indexer" => indexer.clone())
                        .set(f64::from(quota.per_day));
                }
                metrics::gauge!("bowerbird_indexer_sign_in_held", "indexer" => indexer)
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
