//! The hourly run: what the sources' change feeds name is dropped from the store, so a row may
//! be long-lived without going stale. TMDB reports no change of rating or votes: those are as
//! old as their row.

use std::time::Duration;

use bowerbird_metadata_api::metadata_types::date;
use bowerbird_metadata_api::tvdb::Answer as Page;
use hyper::StatusCode;
use serde::Deserialize;

use super::titles::{Ask, AtTmdb, FILMS, FilmId, SHOWS, ShowId};
use super::{Failed, Handler, refused};
use crate::store::{Changes, Position, StoreError};
use crate::upstream::{Share, Upstream};

/// Read again by each run. Longer than any answer takes to build and store, so a change that
/// lands while one is being built is seen by the next run.
pub(super) const OVERLAP: u64 = 600;
/// TheTVDB's own records may show a change a little after its feed's time for it.
const TVDB_LAG: u64 = 300;

const DAY: u64 = 86_400;
/// How far back each feed is asked for: under TMDB's 14 days and TheTVDB's 90.
const TMDB_REACH: u64 = 12 * DAY;
const TVDB_REACH: u64 = 89 * DAY;

/// TMDB does not say in which time zone its days are, so a day is read until noon UTC of the
/// next one.
const TMDB_DAY_ENDS: u64 = DAY / 2;

/// Changes sent to the store at once.
const BATCH: usize = 5_000;
/// One feed's pages in one run at most: a feed that never ends must not hold the run.
const MAX_PAGES: u32 = 1_000;

/// The records of TheTVDB's feed that a show's answer is made of.
const TVDB_TYPES: [&str; 6] = [
    "series",
    "translatedseries",
    "seasons",
    "translatedseasons",
    "episodes",
    "translatedepisodes",
];

#[derive(Deserialize)]
struct TmdbPage {
    results: Vec<TmdbChange>,
    total_pages: u32,
}

#[derive(Deserialize)]
struct TmdbChange {
    id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TvdbChange {
    record_id: u64,
    time_stamp: u64,
    /// On an episode; 0 or absent on the rest.
    #[serde(default)]
    series_id: Option<u64>,
    /// The record a deleted duplicate went into.
    #[serde(default)]
    merge_to_id: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
enum RunError {
    #[error("{0}")]
    Upstream(&'static str),
    #[error("the store failed: {0}")]
    Store(#[from] StoreError),
}

impl From<Failed> for RunError {
    fn from(failed: Failed) -> Self {
        Self::Upstream(failed.refusal.reason)
    }
}

fn film(id: u64) -> Vec<Ask> {
    vec![Ask::Film(FilmId::Tmdb(id))]
}

/// The show as TMDB lists it, and the row that says which of TheTVDB's shows TMDB's id names.
fn tmdb_show(id: u64) -> Vec<Ask> {
    vec![Ask::TmdbShow(AtTmdb::Tmdb(id)), Ask::Show(ShowId::Tmdb(id))]
}

fn show(id: u64) -> String {
    Ask::Show(ShowId::Tvdb(id)).key().as_str().to_owned()
}

impl TvdbChange {
    fn add_to(self, changes: &mut Changes, kind: &str) {
        let at = self.time_stamp + TVDB_LAG;
        let ids = [Some(self.record_id), self.merge_to_id];
        for id in ids.into_iter().flatten().filter(|id| *id > 0) {
            match kind {
                "series" | "translatedseries" => later(&mut changes.titles, show(id), at),
                "seasons" | "translatedseasons" => later(&mut changes.seasons, id, at),
                _ => later(&mut changes.episodes, id, at),
            }
        }
        // An episode new to its show is in no stored list.
        if let Some(id) = self.series_id.filter(|id| *id > 0) {
            later(&mut changes.titles, show(id), at);
        }
    }
}

fn later<K: Ord>(times: &mut std::collections::BTreeMap<K, u64>, id: K, at: u64) {
    let held = times.entry(id).or_insert(at);
    *held = at.max(*held);
}

impl Handler {
    /// One run: the day's sweep if it is due, then each source's feed. Whether all of it
    /// succeeded; what failed is read again by the next run.
    pub async fn run(&self) -> bool {
        // Two at once would only read everything twice.
        let Ok(_running) = self.running.try_lock() else {
            return false;
        };
        let positions = match self.store.positions().await {
            Ok(positions) => positions,
            Err(e) => {
                self.deps.log.line(&format!("cannot read the feeds: {e}"));
                return false;
            }
        };
        let mut whole = true;
        let now = self.deps.clock.now().as_secs();
        if positions.values().all(|p| p.ran_at / DAY < now / DAY)
            && let Err(e) = self.store.sweep(now).await
        {
            self.deps.log.line(&format!("cannot sweep the store: {e}"));
            whole = false;
        }
        for name in [FILMS, SHOWS] {
            let Some(upstream) = self.enabled(name) else {
                continue;
            };
            if let Err(e) = self.follow(upstream, positions.get(name)).await {
                self.deps.log.line(&format!("the {name} feed: {e}"));
                whole = false;
            }
        }
        whole
    }

    async fn follow(&self, upstream: &Upstream, last: Option<&Position>) -> Result<(), RunError> {
        let films = upstream.name.as_str() == FILMS;
        let now = self.deps.clock.now().as_secs();
        let reach = if films { TMDB_REACH } else { TVDB_REACH };
        match last.filter(|last| now.saturating_sub(last.through) < reach) {
            Some(last) if films => self.follow_tmdb(upstream, last.through, now).await?,
            Some(last) => self.follow_tvdb(upstream, last.through).await?,
            // What changed since is not to be had: every row ends within a day instead.
            None => self.store.shorten(now + DAY).await?,
        }
        let position = Position {
            through: now.saturating_sub(OVERLAP),
            ran_at: now,
        };
        Ok(self.store.reached(upstream.name.as_str(), position).await?)
    }

    /// TMDB names days, not times: each run reads the open day again, and a row asked for
    /// before the run may lack a change of that day.
    async fn follow_tmdb(&self, upstream: &Upstream, from: u64, now: u64) -> Result<(), RunError> {
        let mut changes = Changes::default();
        let day = |day: u64| date::date(i64::try_from(day).unwrap_or(i64::MAX));
        for (path, asks) in [
            ("/movie/changes", film as fn(u64) -> Vec<Ask>),
            ("/tv/changes", tmdb_show),
        ] {
            for start in from.saturating_sub(TMDB_DAY_ENDS) / DAY..=now / DAY {
                let days = format!("start_date={}&end_date={}", day(start), day(start + 1));
                for page in 1..=MAX_PAGES {
                    let query = format!("{days}&page={page}");
                    let read: TmdbPage = self.feed_page(upstream, path, &query).await?;
                    for change in read.results {
                        for ask in asks(change.id) {
                            changes.titles.insert(ask.key().as_str().to_owned(), now);
                        }
                    }
                    self.drop_batch(&mut changes, BATCH).await?;
                    if page >= read.total_pages {
                        break;
                    }
                    if page == MAX_PAGES {
                        return Err(RunError::Upstream("too many pages"));
                    }
                }
            }
        }
        Ok(self.drop_batch(&mut changes, 1).await?)
    }

    async fn follow_tvdb(&self, upstream: &Upstream, from: u64) -> Result<(), RunError> {
        let mut changes = Changes::default();
        for kind in TVDB_TYPES {
            for page in 0..=MAX_PAGES {
                if page == MAX_PAGES {
                    return Err(RunError::Upstream("too many pages"));
                }
                let query = format!("since={from}&type={kind}&page={page}");
                let read: Page<Option<Vec<TvdbChange>>> =
                    self.feed_page(upstream, "/updates", &query).await?;
                let more = read.has_next();
                for change in read.data.unwrap_or_default() {
                    change.add_to(&mut changes, kind);
                }
                self.drop_batch(&mut changes, BATCH).await?;
                if !more {
                    break;
                }
            }
        }
        Ok(self.drop_batch(&mut changes, 1).await?)
    }

    /// Drops what `changes` names once it holds at least `least`.
    async fn drop_batch(&self, changes: &mut Changes, least: usize) -> Result<(), StoreError> {
        let held = changes.titles.len() + changes.seasons.len() + changes.episodes.len();
        if held < least {
            return Ok(());
        }
        self.store.drop_changed(std::mem::take(changes)).await
    }

    /// Waits for the build share, so a run never takes the calls single lookups need.
    async fn feed_page<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        upstream: &Upstream,
        path: &str,
        query: &str,
    ) -> Result<T, Failed> {
        while let Err((_, wait)) = upstream.admit(Some(Share::Build), self.deps.clock.now()) {
            self.deps
                .clock
                .sleep(wait.max(Duration::from_millis(1)))
                .await;
        }
        let (fetched, body) = self.ask(upstream, path, query).await?;
        if !(200..300).contains(&fetched.status) {
            self.deps.log.line(&format!(
                "upstream {}: {path} answered status {}",
                upstream.name, fetched.status
            ));
            return Err(refused(StatusCode::BAD_GATEWAY, "upstream_error", None).into());
        }
        self.parsed(upstream, body).await
    }
}
