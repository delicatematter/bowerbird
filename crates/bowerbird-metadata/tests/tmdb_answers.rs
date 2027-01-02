//! Bowerbird's TMDB client, `find` and `pick` and the shipped Automations over made-up answers in
//! TMDB's format (`fixtures/tmdb/README.md`). What a missing or wrong field does is in
//! `bowerbird-metadata-api`'s `tests/format.rs`.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use crate::replay;

use std::collections::BTreeSet;

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_automations::AddSteps;
use bowerbird_config::Live;
use bowerbird_core::id::TitleId;
use bowerbird_core::part::is_out;
use bowerbird_core::plugin::{MetadataSource, ShowStatus, TitleMetadata};
use bowerbird_core::tag::Tag;
use bowerbird_core::{ExternalIds, Kind, Title};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_http::testing::Answer;
use bowerbird_metadata::tmdb::{Tmdb, TmdbSettings};
use bowerbird_metadata::{NoMatch, find};
use serde_json::{Value, json};

/// The day the tests take for today.
const TODAY: &str = "2026-12-12";

struct Replay {
    tmdb: Tmdb,
    _dir: tempfile::TempDir,
    _secrets: tempfile::TempDir,
}

async fn replay() -> Replay {
    asking(&replay::serve().await)
}

/// A TMDB that answers each path with the JSON given for it, whatever else is asked.
async fn answering(answers: Vec<(&'static str, Value)>) -> Replay {
    let url = bowerbird_http::testing::replay(replay::fixtures(), move |call| {
        let answer = answers.iter().find(|(path, _)| *path == call.path);
        Answer::Made(match answer {
            Some((_, answer)) => axum::Json(answer.clone()).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        })
    });
    asking(&format!("{}/3", url.await.unwrap()))
}

fn asking(url: &str) -> Replay {
    let dir = tempfile::tempdir().unwrap();
    let (secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("tmdb.api_key", "k3y")]);
    let settings = TmdbSettings {
        api_key: Some(bowerbird_secrets::SecretName::try_new("tmdb.api_key").unwrap()),
        ..TmdbSettings::default()
    };
    let caches = Caches::new(dir.path().join("cache"));
    let http = HttpClient::new().unwrap();
    Replay {
        tmdb: Tmdb::new(Live::fixed(settings), url, http, &caches, secrets.clone()).unwrap(),
        _dir: dir,
        _secrets: secrets_dir,
    }
}

fn wanted(kind: Kind, name: &str, year: Option<u16>) -> Title {
    Title {
        id: TitleId::generate(),
        ..Title::new(kind, name, year)
    }
}

async fn found(kind: Kind, name: &str, year: Option<u16>) -> Result<TitleMetadata, NoMatch> {
    let replay = replay().await;
    let found = find(&replay.tmdb, &wanted(kind, name, year), &[]).await;
    found.map(|matched| matched.metadata)
}

async fn by_id(kind: Kind, tmdb_id: u64) -> TitleMetadata {
    let replay = replay().await;
    let ids = ExternalIds {
        tmdb_id: Some(tmdb_id),
        ..ExternalIds::default()
    };
    replay.tmdb.lookup(kind, &ids).await.unwrap()
}

fn seasons(title: &TitleMetadata) -> BTreeSet<u32> {
    title.parts.iter().filter_map(|part| part.season).collect()
}

fn tags(title: &TitleMetadata) -> Vec<String> {
    let steps = AddSteps::new(bowerbird_titles::testing::shipped_automations());
    let tags = steps.tags(&title.name, &title.into());
    tags.iter().map(ToString::to_string).collect()
}

/// The source names countries and studios, and none of them is a Tag.
fn tags_say_what_not_where_or_who(title: &TitleMetadata) {
    let facts = &title.facts;
    assert!(
        !facts.countries.is_empty() && !facts.studios.is_empty(),
        "the source names both"
    );
    let tags = tags(title);
    for named in facts.countries.iter().chain(&facts.studios) {
        let slug = Tag::new(named).map(|tag| tag.to_string());
        assert!(
            !tags.iter().any(|t| Some(t) == slug.as_ref()),
            "{named} in {tags:?}"
        );
    }
}

/// Every Part is an episode, once, in order.
fn one_part_per_episode(title: &TitleMetadata) {
    let keys: Vec<(Option<u32>, Option<u32>)> =
        title.parts.iter().map(|p| (p.season, p.number)).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(keys, sorted, "{}: sorted and unique", title.name);
    assert!(
        keys.iter().all(|(s, n)| s.is_some() && n.is_some()),
        "{}: every part numbered",
        title.name
    );
}

#[tokio::test]
async fn a_long_running_show_is_fetched_twenty_seasons_a_request() {
    let harbor = found(Kind::Show, "The Long Harbor", None).await.unwrap();
    assert_eq!(harbor.ids.tmdb_id, Some(9_400_001));
    assert_eq!(harbor.ids.tvdb_id, Some(9_700_001));
    assert_eq!(harbor.status, Some(ShowStatus::Continuing));
    one_part_per_episode(&harbor);
    let seasons = seasons(&harbor);
    assert!(seasons.contains(&0), "specials: {seasons:?}");
    assert!(seasons.contains(&21), "past the first request: {seasons:?}");
    assert!(
        !seasons.contains(&22),
        "listed, not served: left out alone, {seasons:?}"
    );
    let pilot = harbor
        .parts
        .iter()
        .find(|p| (p.season, p.number) == (Some(1), Some(1)))
        .unwrap();
    assert!(is_out(pilot, &harbor.parts, None, None, TODAY));
    let ahead = harbor
        .parts
        .iter()
        .filter(|p| !is_out(*p, &harbor.parts, None, None, TODAY))
        .count();
    assert!(ahead > 0, "a show airing now has episodes not out yet");
}

#[tokio::test]
async fn an_anime_has_its_romaji_name_as_an_alias() {
    let comet = found(Kind::Show, "Paper Comet", None).await.unwrap();
    assert_eq!(comet.ids.tmdb_id, Some(9_400_003));
    one_part_per_episode(&comet);
    assert!(
        comet.aliases.iter().any(|a| a == "Kami no Suisei"),
        "{:?}",
        comet.aliases
    );
    assert!(
        comet
            .aliases
            .iter()
            .all(|a| a.is_ascii() || a.chars().all(|c| (c as u32) < 0x250)),
        "Latin only: {:?}",
        comet.aliases
    );
    let tags = tags(&comet);
    for tag in ["animation", "japanese"] {
        assert!(tags.iter().any(|t| t == tag), "{tag} in {tags:?}");
    }
}

#[tokio::test]
async fn a_daily_show_is_numbered_by_season_not_by_date() {
    let nightly = found(Kind::Show, "Nightly with Orla Penn", None)
        .await
        .unwrap();
    assert_eq!(nightly.status, Some(ShowStatus::Ended), "Canceled");
    one_part_per_episode(&nightly);
    assert_eq!(nightly.parts.len(), 4);
    let last = nightly.parts.last().unwrap();
    assert_eq!((last.season, last.number), (Some(1), Some(4)));
}

#[tokio::test]
async fn a_show_without_a_tvdb_or_imdb_id_has_only_its_tmdb_id() {
    let ghosts = by_id(Kind::Show, 9_400_008).await;
    assert_eq!(
        ghosts.ids,
        ExternalIds {
            tmdb_id: Some(9_400_008),
            ..ExternalIds::default()
        }
    );
    assert_eq!(ghosts.parts.len(), 2);
    assert!(ghosts.facts.genres.is_empty());
}

#[tokio::test]
async fn two_shows_of_one_name_take_the_first_listed() {
    // Another show has this English name and a Russian original name.
    let by_name = found(Kind::Show, "Cold Reactor", None).await.unwrap();
    assert_eq!(by_name.ids.tmdb_id, Some(9_400_005));
    let reactor = by_id(Kind::Show, 9_400_005).await;
    assert_eq!(reactor.status, Some(ShowStatus::Ended));
    let episodes: Vec<_> = reactor
        .parts
        .iter()
        .filter(|p| p.season == Some(1))
        .collect();
    assert_eq!(episodes.len(), 3);
    assert!((episodes.iter()).all(|p| is_out(*p, &reactor.parts, None, None, TODAY)));
}

#[tokio::test]
async fn a_name_several_shows_share_waits_for_a_match_unless_the_year_says() {
    // "The Ledger (SA)" agrees only without its suffix: not an exact tie.
    let ledger = found(Kind::Show, "The Ledger", None).await.unwrap_err();
    assert!(ledger.needs_pick, "{}", ledger.reason);
    let years: BTreeSet<Option<u16>> = ledger
        .candidates
        .iter()
        .filter(|c| c.name == "The Ledger")
        .map(|c| c.year)
        .collect();
    assert!(
        years.contains(&Some(2001)) && years.contains(&Some(2005)),
        "{years:?}"
    );
    // Only the search with the year lists this one.
    let newest = found(Kind::Show, "The Ledger", Some(2013)).await.unwrap();
    assert_eq!(newest.ids.tmdb_id, Some(9_400_006));
}

#[tokio::test]
async fn a_show_asked_by_its_original_name_takes_the_first() {
    // The Clock House by its original name, and another show with it as its name.
    let asked = found(Kind::Show, "La casa del reloj", None).await.unwrap();
    assert_eq!(asked.ids.tmdb_id, Some(9_400_007));
    let clock = by_id(Kind::Show, 9_400_007).await;
    assert_eq!(clock.name, "The Clock House");
    assert_eq!(clock.original_name.as_deref(), Some("La casa del reloj"));
    assert!(clock.aliases.iter().any(|a| a == "La casa del reloj"));
    let tags = tags(&clock);
    assert!(tags.iter().any(|t| t == "spanish"), "{tags:?}");
}

#[tokio::test]
async fn a_show_is_found_by_its_tvdb_id() {
    let replay = replay().await;
    let ids = ExternalIds {
        tvdb_id: Some(9_700_002),
        ..ExternalIds::default()
    };
    let compass = replay.tmdb.lookup(Kind::Show, &ids).await.unwrap();
    assert_eq!(compass.ids.tmdb_id, Some(9_400_002));
    assert_eq!(compass.ids.tvdb_id, Some(9_700_002));
    one_part_per_episode(&compass);
}

#[tokio::test]
async fn a_film_with_only_a_tvdb_id_is_not_found_with_no_call() {
    let replay = replay().await;
    let ids = ExternalIds {
        tvdb_id: Some(9_700_002),
        ..ExternalIds::default()
    };
    let film = Title {
        ids,
        ..wanted(Kind::Film, "Velvet Quarry", None)
    };
    let miss = find(&replay.tmdb, &film, &[]).await.unwrap_err();
    assert!(miss.not_found(), "{}", miss.reason);
    assert_eq!(miss.ids_tried, ["tvdb:9700002"], "the warning names it");
    assert_eq!(replay.tmdb.requests_sent(), 0);
}

#[tokio::test]
async fn a_remake_waits_for_a_match_unless_the_year_says() {
    let orchard = found(Kind::Film, "The Glass Orchard", None)
        .await
        .unwrap_err();
    assert!(orchard.needs_pick, "{}", orchard.reason);
    let remake = found(Kind::Film, "The Glass Orchard", Some(2016))
        .await
        .unwrap();
    assert_eq!(remake.ids.tmdb_id, Some(9_300_003));
    assert_eq!(remake.parts.len(), 1);
    assert!(remake.parts[0].release_dates.digital.is_some());
}

#[tokio::test]
async fn a_name_without_its_accent_finds_the_film() {
    // Another film of another year is "Zoé" too.
    let no_year = found(Kind::Film, "Zoe", None).await.unwrap_err();
    assert!(no_year.needs_pick, "{}", no_year.reason);
    let zoe = found(Kind::Film, "Zoe", Some(2003)).await.unwrap();
    assert_eq!(zoe.ids.tmdb_id, Some(9_300_004));
    assert_eq!(zoe.name, "Zoé");
    assert!(tags(&zoe).iter().any(|t| t == "french"));
    tags_say_what_not_where_or_who(&zoe);
    let replay = replay().await;
    let ids = ExternalIds {
        imdb_id: Some("tt99300004".into()),
        ..ExternalIds::default()
    };
    let by_imdb = replay.tmdb.lookup(Kind::Film, &ids).await.unwrap();
    assert_eq!(by_imdb.ids.tmdb_id, Some(9_300_004));
}

#[tokio::test]
async fn an_ampersand_in_a_name_is_sent_whole_and_matches_and() {
    let salt = found(Kind::Film, "Salt & Ember", Some(2009)).await.unwrap();
    assert_eq!(salt.ids.tmdb_id, Some(9_300_005));
}

#[tokio::test]
async fn a_stand_up_special_has_the_standup_tag() {
    let special = by_id(Kind::Film, 9_300_006).await;
    assert!(tags(&special).iter().any(|t| t == "standup"));
}

/// Size alone breaks a reader that stops early: a long season, a long list of names.
#[tokio::test]
async fn a_season_past_episode_99_and_a_twelfth_name_are_read_whole() {
    let episodes: Vec<Value> = (1..=120)
        .map(|number| json!({"season_number": 1, "episode_number": number, "name": format!("Night {number}")}))
        .collect();
    let names: Vec<Value> = (1..=12)
        .map(|number| json!({"iso_3166_1": "US", "title": format!("Late Lamp {number}"), "type": ""}))
        .collect();
    let show = json!({
        "id": 9_400_101, "name": "The Late Lamp", "original_name": "The Late Lamp",
        "seasons": [{"season_number": 1}], "season/1": {"episodes": episodes},
        "alternative_titles": {"results": names},
    });
    let replay = answering(vec![("/3/tv/9400101", show)]).await;
    let ids = ExternalIds {
        tmdb_id: Some(9_400_101),
        ..ExternalIds::default()
    };
    let lamp = replay.tmdb.lookup(Kind::Show, &ids).await.unwrap();
    one_part_per_episode(&lamp);
    assert_eq!(lamp.parts.len(), 120);
    let last = lamp.parts.last().unwrap();
    assert_eq!((last.season, last.number), (Some(1), Some(120)));
    let twelfth = lamp.aliases.iter().any(|alias| alias == "Late Lamp 12");
    assert!(twelfth, "{:?}", lamp.aliases);
}

/// Nineteen namesakes of other years are listed around the one asked for.
#[tokio::test]
async fn a_show_listed_fifteenth_of_twenty_is_found_by_its_year() {
    let rows: Vec<Value> = (1..=20)
        .map(|row| {
            let year = if row == 15 { 2013 } else { 1960 + row };
            json!({"id": 9_400_200 + row, "name": "The Tin Ledger", "original_name": "The Tin Ledger",
                "first_air_date": format!("{year}-03-01"), "vote_count": 40})
        })
        .collect();
    let show = json!({"id": 9_400_215, "name": "The Tin Ledger", "first_air_date": "2013-03-01"});
    let replay = answering(vec![
        ("/3/search/tv", json!({"results": rows})),
        ("/3/tv/9400215", show),
    ])
    .await;
    let asked = wanted(Kind::Show, "The Tin Ledger", Some(2013));
    let ledger = find(&replay.tmdb, &asked, &[]).await.unwrap().metadata;
    assert_eq!(ledger.ids.tmdb_id, Some(9_400_215));
}
