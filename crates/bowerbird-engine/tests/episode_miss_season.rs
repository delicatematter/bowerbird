//! #2784, BEHAVIORS.md 3.4: an episode search that finds no Release at a Tracker searches
//! that Tracker once more for the season, so a Tracker that holds the episode only inside a
//! season pack is seen. What it finds is judged as any result is (4.4, 4.5).
#![allow(clippy::unwrap_used, reason = "tests")]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{TitleId, UserId};
use bowerbird_core::plugin::{
    FeedPage, FetchedLink, IndexerProtocol, PageToken, PartMetadata, ReleaseDates, SearchQuery,
    TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, Mode, OperationError, PartState, Release,
    Title,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const GB: u64 = 1_000_000_000;
const SHOW: u64 = 700_284;
const PACK: &str = "Amber.Station.S01.2160p.AMZN.WEB-DL.DDP5.1.H.264-GRP";
const E2: &str = "Amber.Station.S01E02.2160p.AMZN.WEB-DL.DDP5.1.H.264-GRP";

fn profiles() -> Profiles {
    common::profiles(json!({"uhd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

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
        kind: Kind::Show,
        status: None,
        name: "Amber Station".into(),
        year: Some(2025),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=3).map(episode).collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// A site's word search: asked `SxxEyy` it finds Releases with that word in their name,
/// asked `Sxx` those with that word, so an episode's own Release is not a season's. Any
/// other query finds all it holds.
struct WordSearch {
    feed: Arc<FakeFeed>,
    /// Season searches so far.
    seasons: AtomicU32,
    /// The season search, counted from 1, that fails unrecorded; 0 for none.
    failing_season: u32,
}

impl WordSearch {
    /// `(season, number)` of each search.
    fn asked(&self) -> Vec<(Option<u32>, Option<u32>)> {
        (self.feed.queries().into_iter())
            .map(|q| (q.season, q.number))
            .collect()
    }
}

impl IndexerProtocol for WordSearch {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        let tag = match (query.air_date.as_ref(), query.season, query.number) {
            (None, Some(season), Some(number)) => Some(format!("S{season:02}E{number:02}")),
            (None, Some(season), None) => Some(format!("S{season:02}")),
            _ => None,
        };
        let has_tag = move |release: &Release| {
            tag.as_ref().is_none_or(|tag| {
                (release.name.split(|c: char| !c.is_ascii_alphanumeric()))
                    .any(|word| word.eq_ignore_ascii_case(tag))
            })
        };
        let season = query.season.is_some() && query.number.is_none();
        if season && self.seasons.fetch_add(1, Ordering::SeqCst) + 1 == self.failing_season {
            let error = OperationError::new(ErrorKind::Internal, "answered garbage");
            return Box::pin(async move { Err(error) });
        }
        let search = self.feed.search(query);
        Box::pin(async move {
            let found = search.await?;
            Ok(found.into_iter().filter(has_tag).collect())
        })
    }

    fn has_feed(&self) -> bool {
        false
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn used_for(&self, _: &Title) -> bool {
        true
    }

    fn points(&self, _: Kind) -> i64 {
        0
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

struct Harness {
    world: World,
    tracker: Arc<WordSearch>,
    engine: Engine,
}

impl Harness {
    /// A Tracker that holds `names`.
    fn new(names: &[&str]) -> Self {
        Self::failing(names, 0)
    }

    /// [`Harness::new`]; its season search number `failing_season` fails.
    fn failing(names: &[&str], failing_season: u32) -> Self {
        let world = World::new();
        let releases = (names.iter())
            .map(|name| Release {
                bytes: None,
                ..common::release_from("tracker", name)
            })
            .collect();
        let tracker = Arc::new(WordSearch {
            feed: FakeFeed::finding(releases),
            seasons: AtomicU32::new(0),
            failing_season,
        });
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata()],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine_as(
            Mode::default(),
            world.settings(),
            plugins,
            world.library_config.clone(),
        );
        Self {
            world,
            tracker,
            engine,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    }

    /// The show wanted for these episodes of season 1, the rest left out by hand, with
    /// `tags`; its `want_add` answer.
    async fn add(&self, episodes: &[u32], tags: &[&str]) -> Value {
        let parts: Vec<Value> = (episodes.iter())
            .map(|number| json!({"season": 1, "number": number}))
            .collect();
        let input = json!({
            "kind": "show", "name": "Amber Station", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "uhd", "tags": tags,
            "scope": {"selection": {"parts": parts}, "future": false},
        });
        self.call("want_add", input).await
    }

    /// A few minutes of the worker.
    async fn run(&self) {
        let start = now();
        for minute in 0..3 {
            let at = start + minute * MINUTE;
            self.engine.follow(at).await;
            self.engine.pace_at(at).await;
            self.engine.tick_at(at).await.unwrap();
        }
    }

    /// `hours` of the worker from now, a round each 15 minutes.
    async fn run_for(&self, hours: i64) {
        let start = now();
        for at in (0..hours * HOUR).step_by(15 * 60) {
            self.engine.follow(start + at).await;
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
    }

    /// The reasons of every Job's `(Sxx)` steps, oldest Job first.
    async fn season_steps(&self) -> Vec<String> {
        let listed = self.call("job_list", json!({})).await;
        let mut reasons = Vec::new();
        for job in listed["items"].as_array().unwrap().iter().rev() {
            let got = self.call("job_get", json!({"job_id": job["id"]})).await;
            let steps = got["steps"].as_array().unwrap().iter();
            reasons.extend(
                steps
                    .filter(|step| step["step"].as_str().unwrap().ends_with("(Sxx)"))
                    .map(|step| step["reason"].as_str().unwrap().to_owned()),
            );
        }
        reasons
    }

    /// [`Harness::run`]; then the Want's `want_get` answer.
    async fn searched(&self, added: &Value) -> Value {
        self.run().await;
        self.call("want_get", json!({"want_id": added["id"]})).await
    }

    /// Episode `number` held at `resolution`, as a placement records it.
    async fn hold(&self, title_id: &TitleId, number: u32, resolution: &str) {
        let title_id = title_id.clone();
        let path = format!("Amber Station (2021)/Season 01/S01E0{number}.{resolution}.mkv");
        let on_disk = self.world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let quality =
            format!(r#"{{"source":"web_dl","resolution":"{resolution}","modifier":null}}"#);
        self.world
            .store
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

    fn taken(&self) -> Vec<String> {
        (self.world.client.added().into_iter())
            .map(|release| release.name)
            .collect()
    }
}

/// The Tracker holds the episode only inside a season pack. The season
/// search finds it, 4.4 passes it over for the episodes left out, and the Want says so,
/// not Nothing found. Pick Release on the episode lists the pack. Mutation:
/// `season_after` answering `None` reads Nothing found and lists nothing.
#[tokio::test(start_paused = true)]
async fn an_episode_held_only_in_a_pack_reads_that_the_pack_holds_episodes_left_out() {
    let h = Harness::new(&[PACK]);
    let added = h.add(&[2], &[]).await;
    let got = h.searched(&added).await;
    assert_eq!(h.tracker.asked(), [(Some(1), Some(2)), (Some(1), None)]);
    assert!(h.taken().is_empty(), "{got:#}");
    let missed = &got["want"]["missed"][0];
    assert_eq!(
        missed["lead"], "1 season pack holds episodes left out",
        "{missed:#}"
    );
    let title_id = &got["want"]["title"]["id"];
    let input = json!({"title_id": title_id, "season": 1, "episode": 2});
    let listed = h.call("release_list", input).await;
    let rows = listed["releases"].as_array().unwrap();
    let pack = rows.iter().find(|row| row["name"] == PACK);
    let pack = pack.unwrap_or_else(|| panic!("{listed:#}"));
    assert_eq!(pack["ruled_out"], "Left out", "{pack:#}");
}

/// A Want that leaves no episode out takes the pack the season search finds: it fills the
/// missing episode and betters a held one (4.5). Mutation: `season_after` answering
/// `None` takes nothing.
#[tokio::test(start_paused = true)]
async fn a_want_leaving_nothing_out_takes_the_pack_the_season_search_finds() {
    let h = Harness::new(&[PACK]);
    let title_id = h.world.wanted_show(&metadata(), "uhd").await;
    h.hold(&title_id, 1, "1080p").await;
    h.hold(&title_id, 3, "2160p").await;
    h.run().await;
    assert_eq!(h.taken(), [PACK]);
}

/// A Tracker that answers the episode search with its own Release is asked once.
/// Mutation: asking the season before the hold check asks twice.
#[tokio::test(start_paused = true)]
async fn a_tracker_that_finds_the_episode_is_asked_once() {
    let h = Harness::new(&[E2, PACK]);
    let added = h.add(&[2], &[]).await;
    let got = h.searched(&added).await;
    assert_eq!(h.tracker.asked(), [(Some(1), Some(2))]);
    assert_eq!(h.taken(), [E2], "{got:#}");
}

/// A Tracker that answers the episode search with a Release of another episode, its word
/// search matching a word in the name, is asked once too. Mutation: dropping the
/// `first.is_empty()` filter asks twice.
#[tokio::test(start_paused = true)]
async fn a_tracker_that_answers_with_another_episode_is_asked_once() {
    let h = Harness::new(&[
        "Amber.Station.S01E05.2160p.WEB-DL-GRP.S01E02.sample",
        PACK,
    ]);
    let added = h.add(&[2], &[]).await;
    h.searched(&added).await;
    assert_eq!(h.tracker.asked(), [(Some(1), Some(2))]);
}

/// A Tracker that holds nothing is asked twice, and the Want reads Nothing found.
/// Mutation: `season_after` answering `None` asks once.
#[tokio::test(start_paused = true)]
async fn a_tracker_that_holds_nothing_is_asked_twice() {
    let h = Harness::new(&[]);
    let added = h.add(&[2], &[]).await;
    let got = h.searched(&added).await;
    assert_eq!(h.tracker.asked(), [(Some(1), Some(2)), (Some(1), None)]);
    let missed = &got["want"]["missed"][0];
    assert_eq!(missed["lead"], "Nothing found", "{missed:#}");
}

/// A daily show's episode is searched by air date alone: its miss makes no season call.
/// Mutation: `season_after` asking whatever the Numbering and season asks twice.
#[tokio::test(start_paused = true)]
async fn a_daily_shows_episode_miss_makes_no_season_call() {
    let h = Harness::new(&[]);
    let added = h.add(&[2], &["daily"]).await;
    h.searched(&added).await;
    assert_eq!(h.tracker.asked(), [(None, None)]);
}

/// #2787: the episodes the backlog's season search left are searched alone, and the season
/// the Tracker just answered is not asked again; each Job's step says so. The first season
/// search is the new Want's; the backlog's comes a day later. Mutation: `season_asked`
/// answering no Tracker asks `S01` after each episode.
#[tokio::test(start_paused = true)]
async fn episodes_a_season_search_left_ask_no_season_again() {
    let h = Harness::new(&[]);
    h.world.wanted_show(&metadata(), "uhd").await;
    h.run_for(27).await;
    let alone = (1..=3).map(|number| (Some(1), Some(number)));
    let asked: Vec<_> = [(Some(1), None); 2].into_iter().chain(alone).collect();
    assert_eq!(h.tracker.asked(), asked);
    assert_eq!(h.season_steps().await, ["season asked lately"; 3]);
}

/// #2787: when the backlog's season search failed at the Tracker, the first episode alone
/// asks the season there; the next ones do not. Mutation: counting a failed step asks only
/// the episodes.
#[tokio::test(start_paused = true)]
async fn a_failed_season_search_leaves_the_season_to_the_first_episode() {
    let h = Harness::failing(&[], 2);
    h.world.wanted_show(&metadata(), "uhd").await;
    h.run_for(27).await;
    let asked = [
        (Some(1), None),
        (Some(1), Some(1)),
        (Some(1), None),
        (Some(1), Some(2)),
        (Some(1), Some(3)),
    ];
    assert_eq!(h.tracker.asked(), asked);
}

/// #2787: past the backlog search's minimum interval the episode asks its season again, as
/// a first search does. Mutation: `season_asked` reading every past search skips it.
#[tokio::test(start_paused = true)]
async fn an_episode_searched_a_day_later_asks_its_season_again() {
    let h = Harness::new(&[]);
    h.add(&[2], &[]).await;
    h.run_for(26).await;
    let once = [(Some(1), Some(2)), (Some(1), None)];
    assert_eq!(h.tracker.asked(), [once, once].concat());
}
