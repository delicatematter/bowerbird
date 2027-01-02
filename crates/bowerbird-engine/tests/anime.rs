//! A show tagged `anime` missing several episodes of a season: one Job asks
//! by name, takes a batch named by Absolute number, and places each file on its episode.
//! One missing episode is asked for by its Absolute number, then as `SxxEyy` when that
//! finds nothing that holds it.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, SearchQuery, TitleMetadata,
    TrackerProtocol,
};
use bowerbird_core::{ExternalIds, Kind, PartState, Scope, Tag, TagOrigin, Want, WantState};
use bowerbird_titles::want::{self, NewWant};
use common::{Answering, Rig, World, hd, unsized_release};
use futures::FutureExt;
use serde_json::json;

/// Two seasons of three episodes, so S02E02 is Absolute number 5.
fn metadata() -> TitleMetadata {
    let episode = |season, number| PartMetadata {
        season: Some(season),
        number: Some(number),
        release_dates: ReleaseDates {
            air: Some(format!("2024-0{season}-0{number}")),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(123_456),
            ..ExternalIds::default()
        },
        parts: (1..=3)
            .map(|n| episode(1, n))
            .chain((1..=3).map(|n| episode(2, n)))
            .collect(),
        ..TitleMetadata::new(Kind::Show, "Hollow Lantern", Some(2023))
    }
}

fn rig(metadata: TitleMetadata, tracker: Arc<dyn TrackerProtocol>) -> Rig {
    let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    Rig::with(world, hd(), |plugins| {
        plugins.metadata_source = Arc::new(FakeMetadataSource {
            titles: vec![metadata],
        });
        plugins.trackers = common::trackers(vec![("tracker", tracker)]);
    })
}

/// A Want of season 2 of the show, tagged `anime` if `tagged`.
async fn season_two_wanted(rig: &Rig, tagged: bool) -> Want {
    let input = NewWant {
        kind: Kind::Show,
        name: "Hollow Lantern".into(),
        year: Some(2023),
        ids: ExternalIds::default(),
        scope: Scope {
            selection: Scope::seasons([2].into(), false).selection,
            future: false,
            specials: false,
        },
        profile_id: ProfileId::new("hd"),
    };
    let bus = rig.bus.clone();
    rig.store
        .call(move |c| {
            let want = want::add(c, &bus, input, "local")?;
            if tagged {
                let anime = Tag::new("anime").unwrap();
                bowerbird_titles::tag::set(c, &want.title.id, &anime, TagOrigin::Added)?;
            }
            Ok(want)
        })
        .await
        .unwrap()
}

/// Paces once, then ticks enough to send every Release found.
async fn search(rig: &Rig) {
    rig.engine.pace_at(common::now()).await;
    rig.tick().await;
    rig.tick().await;
}

/// The names sent to the client, sorted.
fn taken(rig: &Rig) -> Vec<String> {
    let mut taken = rig.taken();
    taken.sort();
    taken
}

/// `(season, number, absolute)` of each query, all by the show's name.
type Asked = Vec<(Option<u32>, Option<u32>, Option<u32>)>;

fn asked(queries: Vec<SearchQuery>) -> Asked {
    (queries.into_iter())
        .map(|query| {
            assert_eq!(query.name, "Hollow Lantern", "each query is by name");
            (query.season, query.number, query.absolute)
        })
        .collect()
}

/// The season is one Job asking by name, whichever way the Releases are named: a batch, or
/// single episodes, of which each is taken, not just the best one.
#[tokio::test]
async fn a_season_of_an_anime_is_one_search_by_name_and_each_file_is_placed_on_its_episode() {
    let batch = "[Group] Hollow Lantern (04-06) (1080p) [Batch]";
    let batch_files = (4..=6)
        .map(|n| format!("{batch}/[Group] Hollow Lantern - {n:02} (1080p).mkv"))
        .collect();
    let singles = [
        "Hollow.Lantern.S02E03.1080p.WEB-DL.x264-Grp",
        "[Group] Hollow Lantern - 04 (1080p)",
        "[Group] Hollow Lantern - 05 (1080p)",
    ];
    // Each Release, sorted, and the files of each Download.
    for (names, downloads) in [
        (&[batch][..], vec![batch_files]),
        (
            &singles[..],
            (1..=3).map(|n| vec![format!("{n}/episode.mkv")]).collect(),
        ),
    ] {
        let found = names.iter().map(|name| unsized_release(name)).collect();
        let tracker = FakeFeed::finding(found);
        let rig = rig(metadata(), tracker.clone());
        let want = season_two_wanted(&rig, true).await;
        search(&rig).await;
        let queries = asked(tracker.queries());
        assert_eq!(queries, [(None, None, None)], "{names:?}: one search");
        assert_eq!(taken(&rig), names, "one download per release");

        for (index, files) in downloads.into_iter().enumerate() {
            let files = (files.into_iter())
                .map(|file| DownloadFile {
                    path: PathBuf::from("/downloads").join(file),
                    bytes: 1000,
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            rig.client.complete(&id, files);
        }
        rig.tick().await;
        let (parts, state) = rig
            .store
            .call(move |c| {
                let parts = want::parts(c, &want.title.id)?;
                Ok((parts, want::get(c, &want.id)?.state))
            })
            .await
            .unwrap();
        let states: Vec<(u32, PartState)> = (parts.iter())
            .filter(|part| part.season == Some(2))
            .map(|part| (part.number.unwrap(), part.state))
            .collect();
        let placed = [1, 2, 3].map(|number| (number, PartState::Available));
        assert_eq!(states, placed, "{names:?}: placed");
        // Season 2 is the last listed.
        assert_eq!(state, WantState::MayReturn, "{names:?}: placed");
    }
}

/// A site's word search over `names`, asked as an Adapter asks with `episode_tag`: the Absolute
/// number when the query has one, else `SxxEyy`, else the name alone. It finds a Release when a
/// word of its name is that tag. A tag shorter than `shortest` is dropped, as some sites'
/// full-text search does, so the name alone is searched.
fn word_search(names: &'static [&'static str], shortest: usize) -> Arc<Answering> {
    Answering::new(move |query| {
        let tag = match (query.absolute, query.season, query.number) {
            (Some(absolute), _, _) => Some(format!("{absolute:02}")),
            (None, Some(season), Some(number)) => Some(format!("S{season:02}E{number:02}")),
            _ => None,
        };
        let tag = tag.filter(|tag| tag.len() >= shortest);
        (names.iter())
            .filter(|name| {
                tag.as_ref().is_none_or(|tag| {
                    (name.split(|c: char| !c.is_ascii_alphanumeric()))
                        .any(|word| word.eq_ignore_ascii_case(tag))
                })
            })
            .map(|name| unsized_release(name))
            .collect()
    })
}

/// S02E02 alone is asked for by its Absolute number, and again as S02E02 only when the first
/// answer holds no Release of it.
#[tokio::test(start_paused = true)]
async fn one_episode_is_asked_for_as_sxxeyy_when_its_absolute_number_finds_none_of_it() {
    const OTHER: &str = "[Group] Hollow Lantern - 04 (1080p)";
    const AS_EPISODE: &str = "Hollow.Lantern.S02E02.1080p.WEB.H264-Grp";
    const AS_ABSOLUTE: &str = "[Group] Hollow Lantern - 05 (1080p)";
    // At 3 the site drops the short tag `05` and answers by name.
    for (offered, shortest, again, sent) in [
        (&[AS_EPISODE][..], 1, true, Some(AS_EPISODE)),
        (&[AS_ABSOLUTE], 1, false, Some(AS_ABSOLUTE)),
        (&[OTHER], 3, true, None),
        (&[OTHER, AS_EPISODE], 3, false, Some(AS_EPISODE)),
    ] {
        let case = format!("{offered:?}, tags of {shortest}");
        let site = word_search(offered, shortest);
        let rig = rig(metadata(), site.clone());
        let want = season_two_wanted(&rig, true).await;
        rig.match_keeping(&want.id, metadata(), &[(2, 2)]).await;
        search(&rig).await;
        let mut expected = vec![(Some(2), Some(2), Some(5))];
        if again {
            expected.push((Some(2), Some(2), None));
        }
        assert_eq!(asked(site.asked()), expected, "{case}");
        assert_eq!(taken(&rig), Vec::from_iter(sent), "{case}");
    }
}

/// A season its name does not find is asked for once more by its other name, with no id: a site
/// that finds by id answered already. One the first answer holds is asked for once.
#[tokio::test(start_paused = true)]
async fn an_anime_season_not_found_is_asked_for_once_more_by_its_other_name() {
    const BATCH: &str = "[Group] Kurai Toro (04-06) (1080p) [Batch]";
    const NAMES: [&str; 2] = ["Hollow Lantern", "Kurai Toro"];
    for (found_by, asked) in [(NAMES[1], &NAMES[..]), (NAMES[0], &NAMES[..1])] {
        // It says what it asks for: a later query of the same words is left out.
        let words = Arc::new(FakeFeed {
            by_id: Some(Vec::new()),
            ..FakeFeed::default()
        });
        let site = Answering::over(words, move |query| {
            let found = (query.name == found_by).then(|| unsized_release(BATCH));
            futures::future::ready(Ok(Vec::from_iter(found))).boxed()
        });
        let mut metadata = metadata();
        metadata.ids.tvdb_id = Some(900_010);
        metadata.aliases = vec!["Hollow Lantern (2023)".into(), NAMES[1].into()];
        let rig = rig(metadata, site.clone());
        season_two_wanted(&rig, true).await;
        search(&rig).await;
        let queries = site.asked();
        let names: Vec<&str> = queries.iter().map(|query| query.name.as_str()).collect();
        assert_eq!(names, asked, "found by {found_by}");
        assert_eq!(
            queries[0].ids.tvdb_id,
            Some(900_010),
            "the first has the id"
        );
        for again in &queries[1..] {
            assert_eq!(again.ids, ExternalIds::default(), "the second has none");
        }
        assert_eq!(taken(&rig), [BATCH], "found by {found_by}");
    }
}

/// Through `title_create` as the add dialog calls it: a show added tagged
/// `anime`, wanting two episodes of a season but not the one between, finds both in one
/// search by name and takes neither the unwanted episode nor a pack.
#[tokio::test(start_paused = true)]
async fn title_create_tagged_anime_finds_several_missing_episodes_of_a_season() {
    // S02E01 and S02E03.
    let wanted = [
        "[Group] Hollow Lantern - 04 (1080p)",
        "[Group] Hollow Lantern - 06 (1080p)",
    ];
    let offered = [
        wanted[0],
        "[Group] Hollow Lantern - 05 (1080p)",
        wanted[1],
        "[Group] Hollow Lantern (01-06) (1080p) [Batch]",
    ];
    let tracker = FakeFeed::finding(offered.map(unsized_release).to_vec());
    let rig = rig(metadata(), tracker.clone());
    let input = json!({
        "kind": "show", "name": "Hollow Lantern", "year": 2023, "profile_id": "hd",
        "tags": ["anime"],
        "scope": { "selection": {"seasons": [2]}, "future": false },
    });
    let added = rig.call("title_create", input).await;
    let want_id = serde_json::from_value(added["id"].clone()).unwrap();
    rig.match_keeping(&want_id, metadata(), &[(2, 1), (2, 3)])
        .await;
    search(&rig).await;

    let queries = asked(tracker.queries());
    assert_eq!(queries, [(None, None, None)], "one search for both");
    assert_eq!(taken(&rig), wanted);
}

/// A shipped Automation tags an animated show from Japan. With the Tag taken off it is searched by
/// season and episode.
#[tokio::test]
async fn a_show_with_its_anime_tag_taken_off_is_searched_by_season_and_episode() {
    let tracker = FakeFeed::finding(Vec::new());
    let mut anime = metadata();
    anime.facts.genres = vec!["Animation".into()];
    anime.facts.countries = vec!["JP".into()];
    let rig = rig(anime.clone(), tracker.clone());
    let want = season_two_wanted(&rig, false).await;
    rig.match_keeping(&want.id, anime, &[(2, 2)]).await;
    let off = move |c: &mut rusqlite::Connection| {
        let anime = Tag::new("anime").unwrap();
        bowerbird_titles::tag::set(c, &want.title.id, &anime, TagOrigin::Removed)
    };
    assert!(rig.store.call(off).await.unwrap(), "it had the tag");
    search(&rig).await;

    // Finding nothing, the episode is then asked as its season, as any show's is.
    assert_eq!(
        asked(tracker.queries()),
        [(Some(2), Some(2), None), (Some(2), None, None)]
    );
}
