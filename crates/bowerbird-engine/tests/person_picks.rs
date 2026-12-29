//! BEHAVIORS.md 4.8: a person's pick takes a Release read as another film or show, or as
//! extras. An agent's does not.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ShowStatus, TitleMetadata};
use bowerbird_core::{CallContext, ErrorKind, ExternalIds, Kind, OperationError};
use common::{GB, Rig, World, agent, now, unsized_release as release, user};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const TMDB: u64 = 700_411;
const OTHER_FILM: &str = "Brightwater.2020.1080p.WEB-DL-GROUP";
const FILM_EXTRAS: &str = "Larkspur.2020.EXTRAS.1080p.WEB-DL-GROUP";
const OTHER_SHOW: &str = "Lantern.Hill.S01E01.1080p.WEB-DL-GROUP";
const SHOW_EXTRAS: &str = "Fernhollow.S01.EXTRAS.1080p.WEB-DL-GROUP";

struct Harness {
    rig: Rig,
    title_id: Value,
    season: Option<u32>,
}

impl Harness {
    /// The film Larkspur or the show Fernhollow, wanted, with only `listed` to find.
    async fn new(kind: Kind, listed: &str) -> Self {
        let (title, scope) = match kind {
            Kind::Film => {
                let show = common::show("", TMDB, ShowStatus::Ended, &[(1, 1, "2020-03-01")]);
                let mut parts = show.parts;
                parts[0].season = None;
                parts[0].number = None;
                parts[0].release_dates.digital = Some("2020-03-01".into());
                let title = TitleMetadata {
                    ids: ExternalIds {
                        tmdb_id: Some(TMDB),
                        ..ExternalIds::default()
                    },
                    parts,
                    ..TitleMetadata::new(Kind::Film, "Larkspur", Some(2020))
                };
                (title, None)
            }
            Kind::Show => {
                let episodes = [(1, 1, "2020-03-01")];
                let title = TitleMetadata {
                    year: Some(2020),
                    ..common::show("Fernhollow", TMDB, ShowStatus::Ended, &episodes)
                };
                let scope = json!({"selection": {"seasons": [1]}, "future": false});
                (title, Some(scope))
            }
        };
        let mut input = json!({
            "kind": kind, "name": title.name, "year": 2020, "ids": {"tmdb_id": TMDB},
            "profile_id": "hd",
        });
        let season = scope.is_some().then_some(1);
        if let Some(scope) = scope {
            input["scope"] = scope;
        }
        let rig = Rig::with(World::new(), common::hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![title],
            });
            let found = FakeFeed::finding(vec![release(listed)]);
            plugins.indexers = common::indexers(vec![("tracker", found)]);
        });
        let added = rig.call("title_create", input).await;
        for minute in 0..3 {
            rig.run(now() + minute * MINUTE).await;
        }
        assert_eq!(rig.taken(), Vec::<String>::new(), "{listed}: never Best");
        let title_id = added["title"]["id"].clone();
        Self {
            rig,
            title_id,
            season,
        }
    }

    /// The one row of the pick list `caller` reads.
    async fn row(&self, caller: CallContext) -> Value {
        let mut input = json!({ "title_id": self.title_id });
        if let Some(season) = self.season {
            input["season"] = json!(season);
        }
        let registry = self.rig.registry();
        let listed = registry.call(caller, "title_list_releases", input).await;
        listed.unwrap()["releases"][0].clone()
    }

    async fn pick(&self, caller: CallContext, name: &str) -> Result<Value, OperationError> {
        let input = json!({ "title_id": self.title_id, "release_name": name });
        let registry = self.rig.registry();
        registry.call(caller, "title_set_pick", input).await
    }

    /// The Download of `name` completes with one video, `file`.
    async fn finish(&self, name: &str, file: &str) {
        self.rig.tick().await;
        assert_eq!(self.rig.taken(), [name], "{name}: sent");
        let path = self.rig.path("downloads").join(name).join(file);
        let video = DownloadFile {
            path,
            bytes: 4 * GB,
        };
        let id = ClientDownloadId::new("fake-1");
        self.rig.client.complete(&id, vec![video]);
        self.rig.tick().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_person_picks_another_titles_release_or_extras_and_an_agent_may_not() {
    for (kind, name, says, file) in [
        (
            Kind::Film,
            OTHER_FILM,
            "Other Title",
            "Brightwater.2020.mkv",
        ),
        (Kind::Film, FILM_EXTRAS, "Extras", "Larkspur-featurette.mkv"),
        (
            Kind::Show,
            OTHER_SHOW,
            "Other Title",
            // The show's name in the file is not its Release's.
            "Lantern.Hill.US.S01E01.mkv",
        ),
        (
            Kind::Show,
            SHOW_EXTRAS,
            "Extras",
            "Fernhollow.S01.EXTRAS.mkv",
        ),
    ] {
        let h = Harness::new(kind, name).await;

        let row = h.row(agent()).await;
        assert_eq!(row["ruled_out"], says, "{name}: {row:#}");
        assert_eq!(row["pickable"], false, "{name}: {row:#}");
        let refused = h.pick(agent(), name).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Conflict, "{name}: {refused:?}");
        assert!(refused.message.contains(says), "{name}: {refused:?}");

        let row = h.row(user()).await;
        assert_eq!(row["ruled_out"], says, "{name}: {row:#}");
        assert_eq!(row["pickable"], true, "{name}: {row:#}");
        assert_eq!(row["best"], false, "{name}: {row:#}");
        h.pick(user(), name).await.unwrap();
        h.finish(name, file).await;
        assert_eq!(h.rig.placer.destinations().len(), 1, "{name}: placed");
    }
}

/// The pick says it is this show, not that any episode will do. The Release refused for it is
/// not taken again.
#[tokio::test(start_paused = true)]
async fn another_episode_in_a_persons_pick_is_refused_and_not_picked_again() {
    let h = Harness::new(Kind::Show, OTHER_SHOW).await;
    h.pick(user(), OTHER_SHOW).await.unwrap();
    h.finish(OTHER_SHOW, "Lantern.Hill.S01E04.mkv").await;
    assert_eq!(h.rig.placer.destinations().len(), 0, "S01E04 for S01E01");

    let row = h.row(user()).await;
    assert_eq!(row["ruled_out"], "Refused", "{row:#}");
    assert_eq!(row["pickable"], false, "{row:#}");
    let refused = h.pick(user(), OTHER_SHOW).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
}

/// Extras of a season name no episode, so they are picked for the season asked alone.
#[tokio::test(start_paused = true)]
async fn extras_of_another_season_are_not_pickable() {
    let name = "Fernhollow.S02.EXTRAS.1080p.WEB-DL-GROUP";
    let h = Harness::new(Kind::Show, name).await;
    let row = h.row(user()).await;
    assert_eq!(row["pickable"], false, "{row:#}");
}
