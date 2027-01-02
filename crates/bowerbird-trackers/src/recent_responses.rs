use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bowerbird_core::Access;
use bowerbird_core::date;
use bowerbird_core::id::TrackerId;
use bowerbird_http::{redact_header, redact_names};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use crate::link_access::values_in;
use crate::site_request::{SiteRequest, SiteResponse};

/// Per Tracker; enough to see a poll and a search side by side.
const KEPT: usize = 4;
/// A body past this is cut: enough for a page to copy into a fixture, not a memory sink.
const BODY_CAP: usize = 256_000;
/// What a Script and a kept response read of a Set-Cookie: the session it holds is a
/// credential.
pub(crate) const BLANKED_COOKIE: &str = "<set-cookie>";

/// One site request and what came back, as the adapter wrote and saw them: markers, never
/// values.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct RecentResponse {
    /// `feed_request`, `search_request` or `login`; a look's is `feed_request`.
    pub function: String,
    /// RFC 3339, UTC.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub at: String,
    pub request: SiteRequest,
    pub response: SiteResponse,
    /// The body was cut at 256KB.
    pub cut: bool,
}

/// The last few Site responses of each Adapter Tracker, in memory only: kept for repair,
/// never stored, gone on restart.
#[derive(Clone, Default)]
pub struct RecentResponses(Arc<Mutex<HashMap<TrackerId, VecDeque<RecentResponse>>>>);

impl RecentResponses {
    pub(crate) fn keep(
        &self,
        tracker_id: &TrackerId,
        function: &str,
        request: &SiteRequest,
        response: &SiteResponse,
        access: &Access,
    ) {
        let mut kept = RecentResponse {
            function: function.to_owned(),
            at: date::timestamp(date::now_seconds()),
            request: request.clone(),
            response: response.clone(),
            cut: false,
        };
        // The Script was given the user name in clear, and may have put it in the request.
        each_text(&mut kept, &mut |text| *text = access.mark(text));
        let (request, response) = (&mut kept.request, &mut kept.response);
        if response.body.len() > BODY_CAP {
            kept.cut = true;
            let mut end = BODY_CAP;
            while !response.body.is_char_boundary(end) {
                end -= 1;
            }
            response.body.truncate(end);
        }
        // Marking hid only the values Bowerbird was given; a page can carry a key no
        // Access names, such as an RSS passkey, and so can a request as it was written.
        request.url = redact_names(&request.url);
        response.url = redact_names(&response.url);
        response.body = redact_names(&response.body);
        let named = (request.headers.iter_mut())
            .chain(&mut request.query)
            .chain(request.form.iter_mut().flatten())
            .chain(&mut response.headers);
        for (name, value) in named {
            *value = redact_header(name, value);
        }
        // A poisoned lock loses only what repair would have shown.
        if let Ok(mut all) = self.0.lock() {
            let recent = all.entry(tracker_id.clone()).or_default();
            if recent.len() == KEPT {
                recent.pop_back();
            }
            recent.push_front(kept);
        }
    }

    /// Marks what is held against `access` too, and the values of `link_access` in it: a key
    /// declared since an answer came is in that answer in clear.
    pub(crate) fn mark(&self, tracker_id: &TrackerId, access: &Access, link_access: &[String]) {
        let Ok(mut all) = self.0.lock() else {
            return;
        };
        for kept in all.get_mut(tracker_id).into_iter().flatten() {
            let mut known = access.clone();
            each_text(kept, &mut |text| {
                for name in link_access {
                    for value in values_in(text, name) {
                        known = std::mem::take(&mut known).with(name, &value);
                    }
                }
            });
            if !known.is_empty() {
                each_text(kept, &mut |text| *text = known.mark(text));
            }
        }
    }

    /// Newest first.
    pub fn of(&self, tracker_id: &TrackerId) -> Vec<RecentResponse> {
        self.0
            .lock()
            .ok()
            .and_then(|all| {
                all.get(tracker_id)
                    .map(|recent| recent.iter().cloned().collect())
            })
            .unwrap_or_default()
    }
}

/// Every text of `kept` that a value can sit in.
fn each_text(kept: &mut RecentResponse, visit: &mut impl FnMut(&mut String)) {
    let RecentResponse {
        request, response, ..
    } = kept;
    visit(&mut request.url);
    let maps = [&mut request.query, &mut request.headers].into_iter();
    for map in maps.chain(&mut request.form).chain([&mut response.headers]) {
        map.values_mut().for_each(&mut *visit);
    }
    for text in (request.body.iter_mut()).chain(&mut request.terms) {
        visit(text);
    }
    let values = (request.json.iter_mut()).chain(&mut request.state);
    for value in values.chain(&mut response.state) {
        each_json_text(value, visit);
    }
    visit(&mut response.url);
    visit(&mut response.body);
}

fn each_json_text(value: &mut Value, visit: &mut impl FnMut(&mut String)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => {
            for item in items {
                each_json_text(item, visit);
            }
        }
        Value::Object(fields) => {
            for item in fields.values_mut() {
                each_json_text(item, visit);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_key_bowerbird_was_never_given_is_not_kept() {
        let responses = RecentResponses::default();
        let tracker = TrackerId::new("tracker");
        let request: SiteRequest = serde_json::from_value(
            json!({"url": "https://t/browse?passkey=p1&k=⟦access:api_key⟧",
                "query": {"passkey": "p1", "page": "1"}, "form": {"password": "p1"},
                "headers": {"X-Api-Key": "⟦access:api_key⟧", "X-Auth-Token": "made-up"}}),
        )
        .unwrap();
        let response = SiteResponse {
            status: 200,
            url: "https://t/browse?rsskey=r55".to_owned(),
            headers: [
                ("location".to_owned(), "/rss?passkey=p1".to_owned()),
                ("x-api-token".to_owned(), "made-up".to_owned()),
            ]
            .into(),
            body: r#"<a href="rss.php?passkey=0123abcd&amp;cat=1">RSS</a>"#.to_owned(),
            state: None,
            received_at: None,
        };
        responses.keep(
            &tracker,
            "feed_request",
            &request,
            &response,
            &Access::default(),
        );
        let kept = responses.of(&tracker).remove(0);
        assert_eq!(kept.request.headers["X-Api-Key"], "⟦access:api_key⟧");
        assert_eq!(kept.request.headers["X-Auth-Token"], "REDACTED");
        let url = "https://t/browse?passkey=REDACTED&k=⟦access:api_key⟧";
        assert_eq!(kept.request.url, url);
        assert_eq!(kept.request.query["passkey"], "REDACTED");
        assert_eq!(kept.request.query["page"], "1");
        assert_eq!(kept.request.form.unwrap()["password"], "REDACTED");
        let kept = kept.response;
        assert_eq!(kept.headers["x-api-token"], "REDACTED");
        assert_eq!(kept.url, "https://t/browse?rsskey=REDACTED");
        assert_eq!(kept.headers["location"], "/rss?passkey=REDACTED");
        assert_eq!(
            kept.body,
            r#"<a href="rss.php?passkey=REDACTED&amp;cat=1">RSS</a>"#
        );
    }

    /// Marked as it is kept: a later read knows only the user name of that day.
    #[test]
    fn the_user_name_a_script_reads_is_not_kept() {
        let responses = RecentResponses::default();
        let tracker = TrackerId::new("tracker");
        let request: SiteRequest =
            serde_json::from_value(json!({"url": "https://t/browse?after=ada"})).unwrap();
        let response = SiteResponse {
            status: 200,
            url: "https://t/browse?after=ada".to_owned(),
            headers: [].into(),
            body: "Signed in as ada".to_owned(),
            state: None,
            received_at: None,
        };
        let access = Access::default().with("username", "ada");
        responses.keep(&tracker, "feed_request", &request, &response, &access);
        let held = json!(responses.of(&tracker)).to_string();
        assert!(!held.contains("ada"), "{held}");
    }

    /// A passkey in a path, declared after the page was read, and a key the site puts in links.
    #[test]
    fn a_key_declared_later_is_marked_in_what_is_held() {
        let responses = RecentResponses::default();
        let tracker = TrackerId::new("tracker");
        let request: SiteRequest = serde_json::from_value(json!({
            "url": "https://t/get/made-up-pass", "form": {"k": "made-up-pass"},
            "state": {"from": ["made-up-pass"]},
        }))
        .unwrap();
        let response = SiteResponse {
            status: 200,
            url: "https://t/get/made-up-pass".to_owned(),
            headers: [("location".to_owned(), "/get/made-up-pass".to_owned())].into(),
            body: r#"<a href="/get/made-up-pass"></a><a href="/dl?sig=0f3a9c27b1d8"></a>"#
                .to_owned(),
            state: request.state.clone(),
            received_at: None,
        };
        responses.keep(
            &tracker,
            "feed_request",
            &request,
            &response,
            &Access::default(),
        );
        let other = TrackerId::new("other");
        responses.keep(
            &other,
            "feed_request",
            &request,
            &response,
            &Access::default(),
        );

        let access = Access::default().with("passkey", "made-up-pass");
        responses.mark(&tracker, &access, &["sig".to_owned()]);
        let held = json!(responses.of(&tracker)).to_string();
        assert!(!held.contains("made-up-pass"), "{held}");
        assert!(held.contains("sig=⟦access:sig⟧"), "{held}");
        let untouched = json!(responses.of(&other)).to_string();
        assert!(untouched.contains("made-up-pass"), "{untouched}");
    }
}
