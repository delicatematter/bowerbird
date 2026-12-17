use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bowerbird_core::date;
use bowerbird_core::id::IndexerId;
use bowerbird_http::redact_names;
use schemars::JsonSchema;
use serde::Serialize;

use crate::site_request::{SiteRequest, SiteResponse};

/// Per Indexer; enough to see a poll and a search side by side.
const KEPT: usize = 4;
/// A body past this is cut: enough for a page to copy into a fixture, not a memory sink.
const BODY_CAP: usize = 256_000;
/// What a kept Set-Cookie reads.
pub(crate) const BLANKED_COOKIE: &str = "<set-cookie>";

/// One Site request and what came back, as the Adapter wrote and saw them: markers, never
/// values.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct RecentResponse {
    /// `feed_request`, `search_request` or `login`.
    pub function: String,
    /// RFC 3339, UTC.
    pub at: String,
    pub request: SiteRequest,
    pub response: SiteResponse,
    /// The body was cut at 256KB.
    pub cut: bool,
}

/// The last few Site responses of each Adapter Indexer, in memory only: kept for repair,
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
            *cookie = BLANKED_COOKIE.to_owned();
        }
        let cut = response.body.len() > BODY_CAP;
        if cut {
            let mut end = BODY_CAP;
            while !response.body.is_char_boundary(end) {
                end -= 1;
            }
            response.body.truncate(end);
        }
        // Marking hid only the values Bowerbird was given; a page can carry a key no
        // Access names, such as an RSS passkey.
        response.url = redact_names(&response.url);
        response.body = redact_names(&response.body);
        for value in response.headers.values_mut() {
            *value = redact_names(value);
        }
        let kept = RecentResponse {
            function: function.to_owned(),
            at: date::timestamp(date::now_seconds()),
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_key_bowerbird_was_never_given_is_not_kept() {
        let responses = RecentResponses::default();
        let indexer = IndexerId::new("tracker");
        let request: SiteRequest =
            serde_json::from_value(json!({"url": "https://t/browse"})).unwrap();
        let response = SiteResponse {
            status: 200,
            url: "https://t/browse?rsskey=r55".to_owned(),
            headers: [("location".to_owned(), "/rss?passkey=p1".to_owned())].into(),
            body: r#"<a href="rss.php?passkey=0123abcd&amp;cat=1">RSS</a>"#.to_owned(),
            state: None,
        };
        responses.keep(&indexer, "feed_request", &request, &response);
        let kept = &responses.of(&indexer)[0].response;
        assert_eq!(kept.url, "https://t/browse?rsskey=REDACTED");
        assert_eq!(kept.headers["location"], "/rss?passkey=REDACTED");
        assert_eq!(
            kept.body,
            r#"<a href="rss.php?passkey=REDACTED&amp;cat=1">RSS</a>"#
        );
    }
}
