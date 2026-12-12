use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bowerbird_core::id::IndexerId;
use schemars::JsonSchema;
use serde::Serialize;

use crate::site_request::{SiteRequest, SiteResponse};

/// Per Indexer; enough to see a poll and a search side by side.
const KEPT: usize = 4;
/// A body past this is cut: enough for a page to copy into a fixture, not a memory sink.
const BODY_CAP: usize = 256 * 1024;

/// One Site request and what came back, as the script wrote and saw them: markers, never
/// values.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct RecentResponse {
    /// `feed_request`, `search_request` or `login`.
    pub function: String,
    /// RFC 3339, UTC.
    pub at: String,
    pub request: SiteRequest,
    pub response: SiteResponse,
    /// The body was cut at 256 KiB.
    pub cut: bool,
}

/// The last few Site responses of each script Indexer, in memory only: kept for repair,
/// never stored, gone on restart.
#[derive(Clone, Default)]
pub struct RecentResponses(Arc<Mutex<HashMap<IndexerId, VecDeque<RecentResponse>>>>);

impl RecentResponses {
    pub(crate) fn keep(
        &self,
        indexer_id: &IndexerId,
        function: &str,
        request: &SiteRequest,
        response: &SiteResponse,
    ) {
        let mut response = response.clone();
        // A tracker's session cookie is a credential, and this output can become a fixture.
        if let Some(cookie) = response.headers.get_mut("set-cookie") {
            *cookie = "<set-cookie>".to_owned();
        }
        let cut = response.body.len() > BODY_CAP;
        if cut {
            let mut end = BODY_CAP;
            while !response.body.is_char_boundary(end) {
                end -= 1;
            }
            response.body.truncate(end);
        }
        let kept = RecentResponse {
            function: function.to_owned(),
            at: jiff::Timestamp::from_second(bowerbird_core::date::now_seconds())
                .unwrap_or_else(|_| jiff::Timestamp::now())
                .to_string(),
            request: request.clone(),
            response,
            cut,
        };
        // A poisoned lock loses only what repair would have shown.
        if let Ok(mut all) = self.0.lock() {
            let recent = all.entry(indexer_id.clone()).or_default();
            if recent.len() == KEPT {
                recent.pop_back();
            }
            recent.push_front(kept);
        }
    }

    /// Newest first.
    pub fn of(&self, indexer_id: &IndexerId) -> Vec<RecentResponse> {
        self.0
            .lock()
            .ok()
            .and_then(|all| {
                all.get(indexer_id)
                    .map(|recent| recent.iter().cloned().collect())
            })
            .unwrap_or_default()
    }
}
