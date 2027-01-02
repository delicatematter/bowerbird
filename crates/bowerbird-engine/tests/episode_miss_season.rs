//! BEHAVIORS.md 3.4: an episode search that finds no Release at a Tracker searches
//! that Tracker once more for the season, so a Tracker that holds the episode only inside a
//! season pack is seen. What it finds is judged as any result is (4.4, 4.5).
#![allow(clippy::unwrap_used, reason = "tests")]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own library files"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    PartMetadata, ReleaseDates, SearchQuery, TitleMetadata, TrackerProtocol,
};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, PartState};
use bowerbird_titles::want;
use common::{Answering, GB, Rig, World, levels, now, unsized_release};
use futures::FutureExt as _;
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const SHOW: u64 = 700_284;
const PACK: &str = "Amber.Station.S01.2160p.AMZN.WEB-DL.DDP5.1.H.264-GRP";
const E2: &str = "Amber.Station.S01E02.2160p.AMZN.WEB-DL.DDP5.1.H.264-GRP";

/// One season of three hour-long episodes, all out.
fn metadata() -> TitleMetadata {
    let episode = |number| PartMetadata {
        absolute: None,
        tvdb_id: None,
        running_minutes: Some(60),
        season: Some(1),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("2021-03-0{number}")),
            ..ReleaseDates::default()
        },
    };
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=3).map(episode).collect(),
        ..TitleMetadata::new(Kind::Show, "Amber Station", Some(2021))
    }
}

/// A site's word search: asked `SxxEyy` it finds those of `names` with that word, asked `Sxx`
/// those with that word, so an episode's own Release is not a season's. Any other query finds
/// all it holds. The season search number `failing_season`, counted from 1, fails and is not
/// in the Feed's `queries`; 0 for none.
fn word_search(names: &[&str], failing_season: u32) -> Arc<Answering> {
    let releases = names.iter().map(|name| unsized_release(name)).collect();
    let feed = FakeFeed::finding(releases);
    let holds = Arc::clone(&feed);
    let seasons = AtomicU32::new(0);
    Answering::over(feed, move |query| {
        let (holds, query) = (Arc::clone(&holds), query.clone());
        let season = query.season.is_some() && query.number.is_none();
        let fails = season && seasons.fetch_add(1, Ordering::SeqCst) + 1 == failing_season;
        async move {
            if fails {
                return Err(OperationError::new(ErrorKind::Internal, "answered garbage"));
            }
            let mut found = holds.search(&query).await?;
            if let Some(tag) = tag(&query) {
                found.retain(|release| {
                    (release.name.split(|c: char| !c.is_ascii_alphanumeric()))
                        .any(|word| word.eq_ignore_ascii_case(&tag))
                });
            }
            Ok(found)
        }
        .boxed()
    })
}

/// The word a query's season and number ask for; a daily show's has none.
fn tag(query: &SearchQuery) -> Option<String> {
    match (query.air_date.as_ref(), query.season, query.number) {
        (None, Some(season), Some(number)) => Some(format!("S{season:02}E{number:02}")),
        (None, Some(season), None) => Some(format!("S{season:02}")),
        _ => None,
    }
}

struct Harness {
    rig: Rig,
    tracker: Arc<Answering>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// A Tracker that holds `names`.
    fn new(names: &[&str]) -> Self {
        Self::on(word_search(names, 0))
    }

    fn on(tracker: Arc<Answering>) -> Self {
        let profiles = json!({ "uhd": levels(&["2160p", "1080p"]) });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![metadata()],
            });
            plugins.trackers = common::trackers(vec![("tracker", tracker.clone())]);
        });
        Self { rig, tracker }
    }

    /// `(season, number)` of each search answered.
    fn asked(&self) -> Vec<(Option<u32>, Option<u32>)> {
        (self.tracker.feed.queries().into_iter())
            .map(|query| (query.season, query.number))
            .collect()
    }

    /// The show wanted for these episodes of season 1, the rest left out by hand, with
    /// `tags`; its `title_create` answer.
    async fn add(&self, episodes: &[u32], tags: &[&str]) -> Value {
        let input = json!({
            "kind": "show", "name": "Amber Station", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "uhd", "tags": tags,
            "scope": {"selection": {"seasons": [1]}, "future": false},
        });
        let added = self.call("title_create", input).await;
        let want_id = serde_json::from_value(added["id"].clone()).unwrap();
        let kept: Vec<_> = episodes.iter().map(|&number| (1, number)).collect();
        self.match_keeping(&want_id, metadata(), &kept).await;
        added
    }

    /// A few minutes of the worker.
    async fn work(&self) {
        let start = now();
        for minute in 0..3 {
            self.run(start + minute * MINUTE).await;
        }
    }

    /// [`Harness::work`]; then the Want's `title_read` answer.
    async fn searched(&self, added: &Value) -> Value {
        self.work().await;
        self.call("title_read", json!({"want_id": added["id"]}))
            .await
    }

    /// Episode `number` held at `resolution`, as a placement records it.
    async fn hold(&self, title_id: &TitleId, number: u32, resolution: &str) {
        let title_id = title_id.clone();
        let path = format!("Amber Station (2021)/Season 01/S01E0{number}.{resolution}.mkv");
        let on_disk = self.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let quality = format!(
            r#"{{"source":"web_dl","resolution":"{resolution}","modifier":null,"three_d":false,"interlaced":false}}"#
        );
        self.store
            .call(move |c| {
                let parts = want::parts(c, &title_id)?;
                let part = parts.iter().find(|p| p.number == Some(number)).unwrap();
                want::set_part_state(c, &part.id, PartState::Available)?;
                common::hold(c, &part.id, "films", &path, 3 * GB, &quality)?;
                Ok(())
            })
            .await
            .unwrap();
    }
}

/// The Tracker holds the episode only inside a season pack. The season
/// search finds it, 4.4 passes it over for the episodes left out, and the Want says so,
/// not Nothing found. Choose on the episode lists the pack.
#[tokio::test(start_paused = true)]
async fn an_episode_held_only_in_a_pack_reads_that_the_pack_holds_episodes_left_out() {
    let h = Harness::new(&[PACK]);
    let added = h.add(&[2], &[]).await;
    let got = h.searched(&added).await;
    assert_eq!(h.asked(), [(Some(1), Some(2)), (Some(1), None)]);
    assert!(h.taken().is_empty(), "{got:#}");
    let missed = &got["want"]["missed"][0];
    assert_eq!(
        missed["lead"], "1 season pack holds episodes left out",
        "{missed:#}"
    );
    let title_id = &got["want"]["title"]["id"];
    let input = json!({"title_id": title_id, "season": 1, "episode": 2});
    let listed = h.call("title_list_releases", input).await;
    let rows = listed["releases"].as_array().unwrap();
    let pack = rows.iter().find(|row| row["name"] == PACK);
    let pack = pack.unwrap_or_else(|| panic!("{listed:#}"));
    assert_eq!(pack["ruled_out"], "Left out", "{pack:#}");
}

/// A Want that leaves no episode out takes the pack the season search finds: it fills the
/// missing episode and betters a held one (4.5).
#[tokio::test(start_paused = true)]
async fn a_want_leaving_nothing_out_takes_the_pack_the_season_search_finds() {
    let h = Harness::new(&[PACK]);
    let title_id = h.wanted_show(&metadata(), "uhd").await;
    h.hold(&title_id, 1, "1080p").await;
    h.hold(&title_id, 3, "2160p").await;
    h.work().await;
    assert_eq!(h.taken(), [PACK]);
}

/// The Tracker answered the episode's search, with another episode's Release too when a word
/// in its name matches. A daily show's episode is searched by air date alone, so its miss
/// makes no season call.
#[tokio::test(start_paused = true)]
async fn an_episode_search_that_needs_no_season_asks_once() {
    let another = "Amber.Station.S01E05.2160p.WEB-DL-GRP.S01E02.sample";
    let numbered = (Some(1), Some(2));
    for (what, holds, tags, asked, taken) in [
        ("the episode", &[E2, PACK][..], &[][..], numbered, Some(E2)),
        ("another episode", &[another, PACK], &[], numbered, None),
        ("a daily show", &[], &["daily"], (None, None), None),
    ] {
        let h = Harness::new(holds);
        let added = h.add(&[2], tags).await;
        let got = h.searched(&added).await;
        assert_eq!(h.asked(), [asked], "{what}");
        if let Some(taken) = taken {
            assert_eq!(h.taken(), [taken], "{what}: {got:#}");
        }
    }
}

/// A Tracker that holds nothing is asked for the episode, then its season, and the Want reads
/// Nothing found. Asked again within a day it is not asked for the season it just answered,
/// unless that search failed; a day later it is.
#[tokio::test(start_paused = true)]
async fn a_season_a_tracker_answered_is_not_asked_again_within_a_day() {
    let (episode, season) = ((Some(1), Some(2)), (Some(1), None));
    for (failing, again) in [(0, vec![episode]), (1, vec![episode, season])] {
        let h = Harness::on(word_search(&[], failing));
        let added = h.add(&[2], &[]).await;
        let got = h.searched(&added).await;
        // A search that failed is not among those answered.
        let mut asked = if failing == 0 {
            vec![episode, season]
        } else {
            vec![episode]
        };
        assert_eq!(h.asked(), asked, "{failing}: the first search");
        if failing == 0 {
            let missed = &got["want"]["missed"][0];
            assert_eq!(missed["lead"], "Nothing found", "{missed:#}");
        }

        let ask = json!({"title_id": added["title"]["id"]});
        h.call("title_search", ask.clone()).await;
        h.work().await;
        asked.extend(again);
        assert_eq!(h.asked(), asked, "{failing}: the same day");

        h.call("title_search", ask).await;
        h.run(now() + 26 * HOUR).await;
        asked.extend([episode, season]);
        assert_eq!(h.asked(), asked, "{failing}: a day later");
    }
}
