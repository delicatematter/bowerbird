//! A pack of extras holds no episode (#2358) and is not the film (#2616), and a season pack's
//! size per hour is over every episode it holds.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Mode, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::{EXTRAS_REFUSED, Profiles};
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_358;
const FILM: u64 = 438_631;
const EPISODES: u32 = 6;
const GB: u64 = 1_000_000_000;

/// One Level and no size range: only the episodes a Release holds can refuse it.
fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}))
}

/// `name`'s season 1: six hour-long episodes, all out.
fn show(name: &str) -> TitleMetadata {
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
        parts: (1..=EPISODES).map(episode).collect(),
        ..TitleMetadata::new(Kind::Show, name, Some(2021))
    }
}

/// The film `name` (`year`), also known as `aliases`: one Part of 155 minutes, out on disc.
fn film(name: &str, year: u16, aliases: &[&str]) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(FILM),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            absolute: None,
            tvdb_id: None,
            running_minutes: Some(155),
            season: None,
            number: None,
            name: None,
            release_dates: ReleaseDates {
                physical: Some(format!("{year}-12-01")),
                ..ReleaseDates::default()
            },
        }],
        aliases: aliases.iter().map(|&a| a.into()).collect(),
        ..show(name)
    }
}

struct Harness {
    world: World,
    engine: Engine,
    name: &'static str,
}

impl Harness {
    /// `name` is wanted for `parts` of season 1, or all of it; the Tracker finds `found`.
    async fn wanted(name: &'static str, parts: Option<&[u32]>, found: Vec<Release>) -> Self {
        let selection = match parts {
            Some(numbers) => json!({"parts": numbers.iter()
                .map(|n| json!({"season": 1, "number": n}))
                .collect::<Vec<_>>()}),
            None => json!({"seasons": [1]}),
        };
        let input = json!({
            "kind": "show", "name": name, "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": selection, "future": false},
        });
        Self::searched(show(name), input, found).await
    }

    /// The film `title` is wanted; the Tracker finds `found`.
    async fn film_wanted(title: TitleMetadata, found: Vec<Release>) -> Self {
        let input = json!({
            "kind": "film", "name": title.name, "year": title.year, "ids": {"tmdb_id": FILM},
            "profile_id": "hd",
        });
        Self::searched(title, input, found).await
    }

    /// `title` is wanted by `input`, and searched for three minutes.
    async fn searched(title: TitleMetadata, input: Value, found: Vec<Release>) -> Self {
        let name = title.name.clone().leak();
        let world = World::new();
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![title],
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
        let h = Self {
            world,
            engine,
            name,
        };
        h.call("want_add", input).await;
        let start = now();
        for minute in 0..3 {
            let at = start + minute * MINUTE;
            h.engine.follow(at).await;
            h.engine.pace_at(at).await;
            h.engine.tick_at(at).await.unwrap();
        }
        h
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    }

    /// Every judged step about `release`, on `job_get`.
    async fn judged(&self, release: &str) -> Vec<Value> {
        let jobs = self.call("job_list", json!({})).await;
        let mut judged = Vec::new();
        for job in jobs["items"].as_array().unwrap() {
            let job = self.call("job_get", json!({ "job_id": job["id"] })).await;
            judged.extend(
                (job["steps"].as_array().unwrap().iter())
                    .filter(|s| s["release_name"] == release && s["detail"]["name"] == "judged")
                    .cloned(),
            );
        }
        assert!(!judged.is_empty(), "{} never judged {release}", self.name);
        judged
    }

    fn taken(&self) -> Vec<String> {
        self.world
            .client
            .added()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }
}

fn sized(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..common::release_from("tracker", name)
    }
}

const EXTRAS: &str = "Fernhollow.S01.EXTRAS.1080p.WEB-DL.AAC2.0.H.264-GRP";

/// Mutation: the show parser never setting `extras`: the pack is taken for all six.
#[tokio::test(start_paused = true)]
async fn an_extras_pack_is_refused_for_a_season_want() {
    let h = Harness::wanted("Fernhollow", None, vec![sized(EXTRAS, 6 * GB)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    for step in h.judged(EXTRAS).await {
        assert_eq!(step["outcome"], "rejected", "{step:#}");
        assert_eq!(step["reason"], EXTRAS_REFUSED, "{step:#}");
    }
}

/// Mutation: the show parser never setting `extras`: it is refused only as it also holds
/// S01E02.
#[tokio::test(start_paused = true)]
async fn an_extras_pack_is_refused_for_an_episode_want() {
    let h = Harness::wanted("Fernhollow", Some(&[1]), vec![sized(EXTRAS, GB)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    for step in h.judged(EXTRAS).await {
        assert_eq!(step["outcome"], "rejected", "{step:#}");
        assert_eq!(step["reason"], EXTRAS_REFUSED, "{step:#}");
    }
}

/// Mutation: `extras` read from the show's name: the pack is refused.
#[tokio::test(start_paused = true)]
async fn a_season_pack_of_a_show_named_with_an_extras_word_is_a_pack() {
    const PACK: &str = "Bonus.Track.S01.1080p.WEB-DL-GRP";
    let h = Harness::wanted("Bonus Track", None, vec![sized(PACK, 6 * GB)]).await;
    assert_eq!(h.taken(), [PACK]);
}

/// Mutation: Decide's running time over one episode: the step reads 6GB/h.
#[tokio::test(start_paused = true)]
async fn a_season_packs_size_per_hour_in_a_step_is_over_every_episode_it_holds() {
    const PACK: &str = "Fernhollow.S01.1080p.WEB-DL-GRP";
    let h = Harness::wanted("Fernhollow", None, vec![sized(PACK, 6 * GB)]).await;
    assert_eq!(h.taken(), [PACK]);
    let step = h.judged(PACK).await.remove(0);
    assert_eq!(step["detail"]["parts"], EPISODES, "{step:#}");
    assert_eq!(step["detail"]["per_hour"], "1GB/h", "{step:#}");
}

/// BEHAVIORS 4.53: a special with an episode number is an episode, not extras, even one whose
/// own name says so. The season's extras stay refused beside it.
///
/// Mutation: the show parser reading `extras` from a name with an episode number: the
/// special named Behind the Scenes is refused.
#[tokio::test(start_paused = true)]
async fn a_wanted_special_with_an_episode_number_is_not_extras() {
    const PACK: &str = "Fernhollow.S00.EXTRAS.1080p.WEB-DL.AAC2.0.H.264-GRP";
    for special in [
        "Fernhollow.S00E01.1080p.WEB-DL.AAC2.0.H.264-GRP",
        "Fernhollow.S00E01.Behind.the.Scenes.1080p.WEB-DL.AAC2.0.H.264-GRP",
    ] {
        let mut title = show("Fernhollow");
        title.parts.push(PartMetadata {
            season: Some(0),
            ..title.parts[0].clone()
        });
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": {"parts": [{"season": 0, "number": 1}]}, "future": false},
        });
        let h = Harness::searched(title, input, vec![sized(PACK, GB), sized(special, GB)]).await;
        assert_eq!(h.taken(), [special]);
        for step in h.judged(PACK).await {
            assert_eq!(step["reason"], EXTRAS_REFUSED, "{step:#}");
        }
    }
}

const DUNE_EXTRAS: &str = "Dune.Part.One.2021.EXTRAS.1080p.Bluray.REMUX.DD2.0.AVC.HuNSUB-MiNER";
const DUNE: &str = "Dune.Part.One.2021.1080p.WEB-DL.DDP5.1.H.264-GRP";

/// BEHAVIORS 4.53 (#2616): a film Release named as extras is not the film. The search takes
/// the next Release, and the pick list and `release_explain` give the same reason.
///
/// Mutation: the film parser never setting `extras`: the REMUX is taken.
#[tokio::test(start_paused = true)]
async fn a_film_release_named_as_extras_is_refused_and_the_next_is_taken() {
    let found = vec![sized(DUNE_EXTRAS, 6_670_000_000), sized(DUNE, 4 * GB)];
    let dune = film("Dune", 2021, &["Dune: Part One"]);
    let h = Harness::film_wanted(dune, found).await;
    assert_eq!(h.taken(), [DUNE]);
    for step in h.judged(DUNE_EXTRAS).await {
        assert_eq!(step["outcome"], "rejected", "{step:#}");
        assert_eq!(step["reason"], EXTRAS_REFUSED, "{step:#}");
    }

    let wants = h.call("want_list", json!({})).await;
    let title_id = wants["items"][0]["title"]["id"].clone();
    let list = h
        .call("release_list", json!({ "title_id": title_id }))
        .await;
    let row = (list["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == DUNE_EXTRAS)
        .unwrap_or_else(|| panic!("not listed: {list:#}"));
    assert_eq!(row["ruled_out"], "Extras", "{row:#}");
    assert_eq!(row["reason"], EXTRAS_REFUSED, "{row:#}");
    assert_eq!(row["pickable"], false, "{row:#}");

    let explained = h
        .call(
            "release_explain",
            json!({
                "profile_id": "hd", "title_id": title_id,
                "releases": [{ "name": DUNE_EXTRAS, "bytes": 6_670_000_000_u64 }],
            }),
        )
        .await;
    let explained = &explained["releases"][0];
    assert_eq!(explained["verdict"], "reject", "{explained:#}");
    assert_eq!(explained["why"], format!("turned down: {EXTRAS_REFUSED}"));
}

/// BEHAVIORS 4.53 (#2616): the word counts only after the title and year.
///
/// Mutation: `extras` read from the whole film name: the Release is refused.
#[tokio::test(start_paused = true)]
async fn a_film_named_with_an_extras_word_takes_its_own_releases() {
    const BONUS: &str = "Bonus.Track.2023.1080p.WEB-DL.DDP5.1.H.264-GRP";
    let bonus = film("Bonus Track", 2023, &[]);
    let h = Harness::film_wanted(bonus, vec![sized(BONUS, 4 * GB)]).await;
    assert_eq!(h.taken(), [BONUS]);
}
