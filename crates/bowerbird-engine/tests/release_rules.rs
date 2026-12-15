//! BEHAVIORS.md 4.1, 4.2 and 4.3 (#996): the Rules on seeders, dubs and a film's year, and seeders
//! in the ranking, through a search for Dune (2021) and the Job's `job_get` steps.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{Kind, PartState, Release};
use bowerbird_engine::Plugins;
use common::World;
use serde_json::{Value, json};

fn release(name: &str, seeders: u32) -> Release {
    Release {
        seeders: Some(seeders),
        ..common::release_from("fake", name)
    }
}

/// What one search for Dune (2021) under a 1080p Profile took, and its Job's steps.
struct Decided {
    taken: Vec<String>,
    steps: Vec<Value>,
}

impl Decided {
    async fn of(releases: Vec<Release>) -> Self {
        Self::beside(("Dune", 2021, None), &[], releases).await
    }

    /// A search for the film `(name, year, tmdb id)` while the Titles in `same_named` are
    /// wanted too.
    async fn beside(
        (name, year, tmdb_id): (&str, u16, Option<i64>),
        same_named: &[(Kind, &str, u16)],
        releases: Vec<Release>,
    ) -> Self {
        let world = World::new();
        for (kind, name, year) in same_named {
            match kind {
                Kind::Film => {
                    world
                        .matched_film(name, *year, "hd", PartState::Missing, None)
                        .await;
                }
                Kind::Show => {
                    world.matched_show(name, *year, "hd", &[(1, 1)], None).await;
                }
            }
        }
        let plugins = Plugins {
            indexers: common::indexers(vec![("fake", FakeFeed::finding(releases))]),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "1080p" }],
                "choose_after": "0s",
            }})),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let (want, _) = world
            .matched_film(name, year, "hd", PartState::Missing, None)
            .await;
        let title_id = want.title.id.clone();
        world
            .store
            .call(move |c| {
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', ?2) WHERE id = ?1",
                    (&title_id, tmdb_id),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let jobs = engine.search_title(want.title.id).await.unwrap();
        engine.tick_at(common::now()).await.unwrap();
        let output = world.job_output(&engine, &jobs[0]).await;
        let taken = world.client.added().into_iter().map(|r| r.name).collect();
        let steps = output["steps"].as_array().unwrap().clone();
        Self { taken, steps }
    }

    /// The Judged detail of the Release `name`.
    fn judged(&self, name: &str) -> &Value {
        let step = self
            .steps
            .iter()
            .find(|s| s["release_name"] == name && s["detail"]["name"] == "judged")
            .unwrap_or_else(|| panic!("{name} not judged: {:#?}", self.steps));
        &step["detail"]
    }

    /// `rule`'s verdict and reason on `name`.
    fn rule(&self, name: &str, rule: &str) -> (String, String) {
        let judged = self.judged(name);
        let decision = judged["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["rule"] == rule)
            .unwrap_or_else(|| panic!("no {rule} on {name}: {judged}"));
        let text = |key: &str| decision[key].as_str().unwrap().to_owned();
        (text("verdict"), text("reason"))
    }

    /// The Chosen detail's `decided_by`.
    fn decided_by(&self) -> &Value {
        let chosen = self
            .steps
            .iter()
            .find(|s| s["detail"]["name"] == "chosen")
            .unwrap_or_else(|| panic!("nothing chosen: {:#?}", self.steps));
        &chosen["detail"]["decided_by"]
    }
}

fn unknown_seeders(name: &str) -> Release {
    Release {
        seeders: None,
        ..release(name, 0)
    }
}

/// A dead torrent Release never finishes; Usenet reports no seeders, so unknown passes.
#[tokio::test]
async fn no_seeders_is_refused_and_unknown_seeders_pass() {
    let dead = "Dune.2021.1080p.WEB-DL-DEAD";
    let unknown = "Dune.2021.1080p.WEB-DL-NZB";
    let decided = Decided::of(vec![release(dead, 0), unknown_seeders(unknown)]).await;

    assert_eq!(decided.taken, [unknown]);
    assert_eq!(
        decided.rule(dead, "min_seeders"),
        ("reject".into(), "0 seeders".into())
    );
    assert_eq!(decided.judged(dead)["ruled_out_words"], "too few seeders");
    assert_eq!(
        decided.rule(unknown, "min_seeders"),
        ("accept".into(), "seeders unknown".into())
    );
    assert_eq!(decided.judged(unknown)["ruled_out"], Value::Null);
}

/// Seeders rank by order of magnitude; the cases live in bowerbird-rules' `rank`.
#[tokio::test]
async fn seeders_rank_by_order_of_magnitude() {
    let (a, b) = ("Dune.2021.1080p.WEB-DL-AAA", "Dune.2021.1080p.WEB-DL-BBB");
    let offer = |name, seeders| Release {
        seeders: Some(seeders),
        ..release(name, 0)
    };

    let decided = Decided::of(vec![offer(a, 9), offer(b, 10)]).await;
    assert_eq!(decided.taken, [b]);
    assert_eq!(decided.decided_by(), "seeders");

    // Which of a tie is taken is left unspecified on purpose; only that one is.
    let decided = Decided::of(vec![offer(a, 41), offer(b, 49)]).await;
    assert_eq!(decided.taken.len(), 1, "{:?}", decided.taken);
    assert_eq!(decided.decided_by(), "tie");
}

/// A name tagging only another language is a dub. One tagging English too passes, and so
/// does one tagging no language: that is taken as the original audio.
#[tokio::test]
async fn a_dub_only_release_is_refused() {
    let dub = "Dune.2021.GERMAN.1080p.WEB-DL-DUB";
    let multi = "Dune.2021.MULTi.GERMAN.ENGLISH.1080p.WEB-DL-MUL";
    let decided = Decided::of(vec![release(dub, 50), release(multi, 5)]).await;

    assert_eq!(decided.taken, [multi]);
    assert_eq!(
        decided.rule(dub, "reject_dub_only"),
        ("reject".into(), "dubbed only, in German".into())
    );
    assert_eq!(decided.judged(dub)["ruled_out_words"], "dubbed only");
    assert_eq!(
        decided.rule(multi, "reject_dub_only"),
        ("accept".into(), "audio: German, English, Original".into())
    );

    let plain = "Dune.2021.1080p.WEB-DL-GRP";
    let decided = Decided::of(vec![release(plain, 5)]).await;
    assert_eq!(decided.taken, [plain]);
    assert_eq!(
        decided.rule(plain, "reject_dub_only"),
        ("accept".into(), "no language tagged".into())
    );
}

/// #1137: `MULTi`/`DUAL` beside one language is no dub; `Multi-Subs` is.
#[tokio::test]
async fn multi_or_dual_with_one_other_language_is_not_dub_only() {
    for name in [
        "Dune.2021.MULTi.VFF.1080p.BluRay-FLO",
        "Dune.2021.MULTi.GERMAN.1080p.WEB-DL-KLM",
        "Dune.2021.SLOVAK.DUAL.1080p.BluRay-PIR",
    ] {
        let decided = Decided::of(vec![release(name, 5)]).await;
        assert_eq!(decided.taken, [name]);
        let (verdict, reason) = decided.rule(name, "reject_dub_only");
        assert_eq!(verdict, "accept", "{name}: {reason}");
    }

    let subs = "Dune.2021.FRENCH.Multi-Subs.1080p.WEB-DL-SUB";
    let decided = Decided::of(vec![release(subs, 5)]).await;
    assert!(decided.taken.is_empty(), "{:?}", decided.taken);
    assert_eq!(
        decided.rule(subs, "reject_dub_only"),
        ("reject".into(), "dubbed only, in French".into())
    );
}

/// A Release naming another year is another film (a remake, the 1984 Dune), and its
/// reason names both years. One naming no year passes on its name: some Indexers strip
/// the year.
#[tokio::test]
async fn a_film_naming_another_year_is_refused_and_one_naming_none_passes() {
    let remake = "Dune.1984.1080p.BluRay-OLD";
    let yearless = "Dune.1080p.BluRay-BARE";
    let decided = Decided::of(vec![release(remake, 50), release(yearless, 5)]).await;

    assert_eq!(decided.taken, [yearless]);
    assert_eq!(
        decided.rule(remake, "title_match"),
        ("reject".into(), "year 1984, not 2021".into())
    );
    assert_eq!(decided.judged(remake)["ruled_out_words"], "another title");
    assert_eq!(
        decided.rule(yearless, "title_match"),
        ("accept".into(), "title \"Dune\", no year in name".into())
    );
}

/// #1459: with a same-named film known, a Release naming no year could be either film, and
/// a search takes it for neither. A year in the name, or an id the Tracker gives, settles it.
#[tokio::test]
async fn a_release_naming_no_year_is_refused_beside_a_same_named_film() {
    let film = ("Glass Harbor", 2021, Some(77));
    let same_named = [(Kind::Film, "Glass Harbor", 1984)];
    let yearless = "Glass.Harbor.1080p.BluRay-BARE";
    let named = "Glass.Harbor.2021.1080p.BluRay-YEAR";
    let decided = Decided::beside(film, &same_named, vec![release(yearless, 50)]).await;
    assert!(decided.taken.is_empty(), "{:?}", decided.taken);
    assert_eq!(
        decided.rule(yearless, "title_match"),
        ("reject".into(), "fits 2 films of this name".into())
    );
    assert_eq!(decided.judged(yearless)["ruled_out_words"], "another title");

    let both = vec![release(yearless, 50), release(named, 5)];
    let decided = Decided::beside(film, &same_named, both).await;
    assert_eq!(decided.taken, [named]);

    let by_id = Release {
        ids: bowerbird_core::ExternalIds {
            tmdb_id: Some(77),
            ..Default::default()
        },
        ..release(yearless, 50)
    };
    let decided = Decided::beside(film, &same_named, vec![by_id]).await;
    assert_eq!(decided.taken, [yearless]);
    assert_eq!(
        decided.rule(yearless, "title_match"),
        ("accept".into(), "tmdb id 77 matches".into())
    );

    let three = [
        (Kind::Film, "Glass Harbor", 1984),
        (Kind::Film, "Glass Harbor", 1999),
    ];
    let decided = Decided::beside(film, &three, vec![release(yearless, 50)]).await;
    assert_eq!(
        decided.rule(yearless, "title_match"),
        ("reject".into(), "fits 3 films of this name".into())
    );

    // Another name, or a show of the same name, is no same-named Title of a film.
    for other in [
        (Kind::Film, "Glass Tower", 1984),
        (Kind::Show, "Glass Harbor", 1984),
    ] {
        let decided = Decided::beside(film, &[other], vec![release(yearless, 50)]).await;
        assert_eq!(decided.taken, [yearless], "beside {other:?}");
    }
}
