//! What each site said it can be searched by, so it is asked once a day and not at each search.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bowerbird_core::id::TrackerId;

use crate::adapter_config::Adapter;
use crate::variable::Variables;

const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// In memory alone: a start asks again.
#[derive(Clone, Default)]
pub(crate) struct Capabilities(Arc<Mutex<HashMap<TrackerId, Answer>>>);

struct Answer {
    url: String,
    variables: Variables,
    adapter: Adapter,
    at: Instant,
    found: BTreeMap<String, String>,
}

impl Capabilities {
    /// The answer of the last day, if the Tracker still asks the same of the same address.
    pub(crate) fn of(
        &self,
        id: &TrackerId,
        url: &str,
        variables: &Variables,
        adapter: &Adapter,
    ) -> Option<BTreeMap<String, String>> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = kept.get(id)?;
        let same =
            answer.url == url && answer.variables == *variables && answer.adapter == *adapter;
        (same && answer.at.elapsed() < KEPT_FOR).then(|| answer.found.clone())
    }

    pub(crate) fn keep(
        &self,
        id: &TrackerId,
        url: &str,
        variables: Variables,
        adapter: &Adapter,
        found: BTreeMap<String, String>,
    ) {
        let answer = Answer {
            url: url.to_owned(),
            variables,
            adapter: adapter.clone(),
            at: Instant::now(),
            found,
        };
        (self.0.lock().unwrap_or_else(PoisonError::into_inner)).insert(id.clone(), answer);
    }
}
