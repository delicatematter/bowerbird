//! What a scan finds on disk is fetched only through a Want. A file a person deleted
//! fetches nothing until its `file_gone` is answered, whatever the Title's Want, which reads
//! Missing meanwhile (BEHAVIORS.md 8.4);
//! a Title with no Want, or one set Locked, is never searched and takes nothing
//! from a Feed (BEHAVIORS.md 8.8). Real scans and the real Placer over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out and delete their own Library files"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{LibraryId, MediaPathId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{
    Announced, ExternalIds, Kind, Library, Part, PartState, Percent, Scope, Want, WantState,
    WarningKind,
};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::gauges::Statting;
use bowerbird_library::{LibraryConfig, LibraryScanInput, LibraryScanOutput};
use bowerbird_wants::want;
use common::{DAY, Rig, World, levels, now, release_gb as release};
use serde_json::{Value, json};
use tokio::sync::watch;

const MINUTE: i64 = 60;

const FILM: &str = "Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv";
const HIGHER: &str = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";

struct Harness {
    rig: Rig,
    library: watch::Sender<Arc<BTreeMap<LibraryId, Library>>>,
    indexer: Arc<FakeFeed>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// `change` to each Library `library` holds.
fn change_library(
    library: &watch::Sender<Arc<BTreeMap<LibraryId, Library>>>,
    change: impl Fn(&mut Library),
) {
    library.send_modify(|libraries| {
        let mut changed = (**libraries).clone();
        changed.values_mut().for_each(&change);
        *libraries = Arc::new(changed);
    });
}

impl Harness {
    /// Media path `films`, taking films and shows; a scan may find every file gone. 2160p over
    /// 1080p, no size range: [`HIGHER`] moves a 1080p file up a Level.
    fn new() -> Self {
        let mut world = World::new();
        let films = common::library(&[("films", world.path("films"))]);
        let (library, receiver) = watch::channel(films);
        world.library_config = LibraryConfig::new(receiver);
        let indexer = FakeFeed::new(true);
        let two = json!({ "two": levels(&["2160p", "1080p"]) });
        let rig = Rig::with(world, two, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", indexer.clone())]);
            plugins.placer = Arc::new(FilePlacer);
        });
        let h = Self {
            rig,
            library,
            indexer,
        };
        h.ask_when_missing_more_than(100);
        h
    }

    fn ask_when_missing_more_than(&self, percent: u8) {
        change_library(&self.library, |library| {
            library.ask_when_missing_more_than = Percent::whole(percent);
        });
    }

    /// Each Title's `not_found` in `title_list`, by name.
    async fn not_found(&self) -> BTreeMap<String, u64> {
        let listed = self.call("title_list", json!({ "held": null })).await;
        let titles = listed["items"].as_array().unwrap();
        titles
            .iter()
            .map(|t| {
                let name = t["title"]["name"].as_str().unwrap().to_owned();
                (name, t["not_found"].as_u64().unwrap())
            })
            .collect()
    }

    /// The paths of the Title's files `title_get` serves `not_found`, and its own count.
    async fn not_found_files(&self, title_id: &TitleId) -> (Vec<String>, u64) {
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
        let got = self.call("title_get", input).await;
        let files = got["media_files"].as_array().unwrap().iter();
        let paths = files
            .filter(|file| file["not_found"] == true)
            .map(|file| file["path"].as_str().unwrap().to_owned())
            .collect();
        (paths, got["not_found"].as_u64().unwrap())
    }

    fn write(&self, relative: &str) {
        let path = self.path("films").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
    }

    fn delete(&self, relative: &str) {
        std::fs::remove_file(self.path("films").join(relative)).unwrap();
    }

    async fn scan(&self) -> LibraryScanOutput {
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
        scanned
    }

    /// A scan that finds one file gone.
    async fn scan_one_gone(&self) {
        let scanned = self.scan().await;
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.gone, 1, "{scanned:#?}");
    }

    /// [`FILM`] on disk, adopted by a scan and matched, as the worker's match leaves it.
    async fn adopted_film(&self) -> TitleId {
        self.write(FILM);
        let scanned = self.scan().await;
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 1, "{scanned:#?}");
        self.store
            .call(|c| {
                let ids = ExternalIds::default();
                let found = want::title_for(c, Kind::Film, "Arrow Lake", Some(2019), &ids)?;
                let (title_id, _) = found.unwrap();
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.metadata_at', '2026-01-01T00:00:00Z',
                         '$.ids.tmdb_id', json(?2))
                     WHERE id = ?1",
                    (&title_id, common::matched_id().to_string()),
                )?;
                Ok(title_id)
            })
            .await
            .unwrap()
    }

    /// `relative` on disk and recorded as `part`'s file at `resolution`, the Want done if it
    /// now is, as a placement leaves it.
    async fn hold(&self, part: PartId, relative: &str, resolution: &str) {
        self.write(relative);
        let relative = relative.to_owned();
        let quality =
            format!(r#"{{"source":"web_dl","resolution":"{resolution}","modifier":null}}"#);
        self.store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                common::hold(c, &part, "films", &relative, 0, &quality)?;
                let title_id = want::part(c, &part)?.title_id;
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Arrow Lake wanted under `two` and held at `relative` in `resolution`.
    async fn held_film(&self, relative: &str, resolution: &str) -> Want {
        let (want, part) = self
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        self.hold(part, relative, resolution).await;
        want
    }

    /// Copper Street wanted under `two`, each of its season 1's episodes held in the
    /// resolution given: its Want and their paths.
    async fn held_show(&self, resolutions: &[&str]) -> (Want, Vec<String>) {
        let episodes: Vec<(u32, u32)> = (1..).take(resolutions.len()).map(|n| (1, n)).collect();
        let want = self
            .matched_show("Copper Street", 2019, "two", &episodes, Some(60))
            .await;
        let title_id = want.title.id.clone();
        let parts = self.store.call(move |c| want::parts(c, &title_id)).await;
        let mut paths = Vec::new();
        for ((part, resolution), n) in parts.unwrap().into_iter().zip(resolutions).zip(1..) {
            let path = format!(
                "Copper Street (2019)/Season 01/Copper Street - S01E0{n} {resolution} WEB-DL.mkv"
            );
            self.hold(part.id, &path, resolution).await;
            paths.push(path);
        }
        (want, paths)
    }

    async fn state(&self, title_id: &TitleId) -> Option<WantState> {
        let title_id = title_id.clone();
        let want = self.store.call(move |c| want::of_title(c, &title_id));
        want.await.unwrap().map(|want| want.state)
    }

    async fn part_state(&self, title_id: &TitleId) -> Vec<PartState> {
        let title_id = title_id.clone();
        let parts = self.store.call(move |c| want::parts(c, &title_id));
        parts.await.unwrap().into_iter().map(|p| p.state).collect()
    }

    async fn change_title(&self, title_id: &TitleId, change: want::TitleChange) {
        let title_id = title_id.clone();
        self.store
            .call(move |c| want::set_title_in(c, &title_id, &change))
            .await
            .unwrap();
    }

    /// The worker for a day from `start`.
    async fn rounds_for_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(common::LOOK) {
            self.pace(start + at).await;
        }
        self.pace(start + DAY).await;
    }

    /// `releases` appear in the Feed and the worker takes what it takes.
    async fn feed(&self, now: i64, releases: Vec<bowerbird_core::Release>) {
        self.indexer.publish(releases);
        self.engine.follow(now).await;
        self.engine.tick_at(now).await.unwrap();
        self.engine.tick_at(now).await.unwrap();
    }

    /// A day of searches from `start` and then `offered` in the Feed fetch nothing.
    async fn fetches_nothing(&self, start: i64, offered: Vec<bowerbird_core::Release>, when: &str) {
        self.rounds_for_a_day(start).await;
        self.feed(start + DAY, offered).await;
        assert_eq!(
            (self.indexer.searches(), self.taken()),
            (0, vec![]),
            "{when}"
        );
    }

    async fn answer(&self, answer: &str) -> Value {
        let gone = self.open_warnings(WarningKind::FileGone).await;
        assert_eq!(gone.len(), 1, "{gone:#?}");
        let input = json!({ "warning_id": gone[0].id, "answer": answer });
        self.call("warning_answer", input).await
    }

    /// The Want's state as `want_list`, `want_get`, `title_get` and the open `file_gone`'s
    /// `title_want` serve it.
    async fn served_states(&self, want_id: &WantId, title_id: &TitleId) -> [Value; 4] {
        let states = json!({ "states": ["missing", "available"] });
        let listed = self.call("want_list", states).await;
        let listed = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|want| want["id"] == want_id.as_str())
            .map(|want| want["state"].clone());
        let got = self.call("want_get", json!({ "want_id": want_id })).await;
        let title = self
            .call("title_get", json!({ "title_id": title_id }))
            .await;
        let warnings = self.call("warning_list", json!({})).await;
        let gone = warnings["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|warning| warning["kind"] == "file_gone")
            .map(|warning| warning["title_want"]["state"].clone());
        [
            listed.unwrap_or_default(),
            got["want"]["state"].clone(),
            title["want"]["state"].clone(),
            gone.unwrap_or_default(),
        ]
    }

    async fn events(&self, name: &'static str) -> i64 {
        let count = self.store.call(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM event WHERE name = ?1",
                [name],
                |row| row.get(0),
            )?)
        });
        count.await.unwrap()
    }

    /// `library_adopt` of the row a scan lists at `listed`, as `metadata`'s Title under `two`,
    /// then the match the worker makes: its Parts.
    async fn import(&self, listed: &str, metadata: TitleMetadata) -> Vec<Part> {
        self.import_wanting(listed, metadata, json!({})).await.1
    }

    /// [`Self::import`] with what a person chose on its row: its Want's Scope too.
    async fn import_wanting(
        &self,
        listed: &str,
        metadata: TitleMetadata,
        chosen: serde_json::Value,
    ) -> (Scope, Vec<Part>) {
        self.adopt(listed, &metadata, chosen).await;
        self.matched(metadata).await
    }

    /// `library_adopt` of the row a scan lists at `listed`.
    async fn adopt(&self, listed: &str, metadata: &TitleMetadata, chosen: serde_json::Value) {
        let scan = self.engine.library_scan();
        scan.scan(LibraryScanInput::default()).await.unwrap();
        let mut registry = self.rig.registry();
        bowerbird_library::register(
            &mut registry,
            &self.store,
            &self.bus,
            &self.library_config,
            &self.profiles,
            scan,
            &Statting::default(),
            &bowerbird_wants::testing::no_remove_refused(),
            &self.engine.facts_of(),
        )
        .unwrap();
        let mut input = json!({"media_path_id": "films", "path": listed, "kind": metadata.kind,
            "name": metadata.name, "year": metadata.year, "ids": metadata.ids,
            "profile_id": "two"});
        let chosen = chosen.as_object().unwrap().clone();
        input.as_object_mut().unwrap().extend(chosen);
        common::call(&registry, "library_adopt", input).await;
    }

    /// The match the worker makes of the Want.
    async fn matched(&self, metadata: TitleMetadata) -> (Scope, Vec<Part>) {
        let (bus, today) = (self.bus.clone(), bowerbird_core::date::today());
        self.store
            .call(move |c| {
                let found = want::find(c, metadata.kind, &metadata.name, None, &metadata.ids)?;
                let title = found.unwrap();
                let want = want::of_title(c, &title.id)?.unwrap();
                let (none, now) = (want::adopts_nothing(), now());
                let matched = want::match_title(
                    c, &bus, &want.id, &metadata, None, &today, now, &none, None,
                )?;
                Ok((matched.scope, want::parts(c, &title.id)?))
            })
            .await
            .unwrap()
    }

    async fn wanted(&self, metadata: &TitleMetadata) -> (Scope, Vec<Part>) {
        let (name, ids) = (metadata.name.clone(), metadata.ids.clone());
        self.store
            .call(move |c| {
                let title = want::find(c, Kind::Show, &name, None, &ids)?.unwrap();
                let want = want::of_title(c, &title.id)?.unwrap();
                Ok((want.scope, want::parts(c, &title.id)?))
            })
            .await
            .unwrap()
    }

    /// A person's own Scope for the show.
    async fn rescope(&self, metadata: &TitleMetadata, scope: Scope) {
        let (name, ids) = (metadata.name.clone(), metadata.ids.clone());
        self.store
            .call(move |c| {
                let title = want::find(c, Kind::Show, &name, None, &ids)?.unwrap();
                let today = bowerbird_core::date::today();
                want::ask_scope(c, &title.id, &scope, &today, "user_a").map(drop)
            })
            .await
            .unwrap();
    }
}

/// The metadata of a show whose Parts are `episodes`: season, number and air date.
fn show_metadata(name: &str, year: u16, episodes: &[(u32, u32, &str)]) -> TitleMetadata {
    let parts = episodes.iter().map(|&(season, number, air)| PartMetadata {
        season: Some(season),
        number: Some(number),
        release_dates: ReleaseDates {
            air: Some(air.to_owned()),
            ..ReleaseDates::default()
        },
        running_minutes: Some(60),
        ..PartMetadata::default()
    });
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(common::matched_id()),
            ..ExternalIds::default()
        },
        parts: parts.collect(),
        ..TitleMetadata::new(Kind::Show, name, Some(year))
    }
}

/// A film imported from disk is done at once: never searched, and a higher Level from a Feed is
/// taken (BEHAVIORS.md 8.8).
#[tokio::test(start_paused = true)]
async fn an_imported_film_is_never_searched_and_a_feed_upgrades_it() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    h.write(FILM);
    let film = TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(common::matched_id()),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: Some(120),
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Film, "Arrow Lake", Some(2019))
    };
    let parts = h.import(FILM, film).await;
    assert_eq!(
        h.state(&parts[0].title_id).await,
        Some(WantState::Available)
    );

    h.rounds_for_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0);
    h.feed(start + DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!(h.taken(), [HIGHER]);
}

/// An imported show is wanted by season, each one it has a file of whole, whether the files are
/// numbered or named by air date, its specials like any other. Other seasons are not, and what
/// is missing is not searched (BEHAVIORS.md 8.8).
#[tokio::test(start_paused = true)]
async fn an_imported_show_wants_whole_each_season_it_has_a_file_of() {
    use PartState::{Available, Missing, Skipped};
    let numbered = "Copper Street (2019)";
    let dated = "Harbor Nightly (2019)";
    let files = [
        format!("{numbered}/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv"),
        format!("{numbered}/Specials/Copper Street - S00E01 1080p WEB-DL.mkv"),
        format!("{dated}/Season 2020/Harbor Nightly - 2020-03-05 1080p WEB-DL.mkv"),
    ];
    let numbered_episodes = [
        (0, 1, "2019-01-01"),
        (0, 2, "2019-01-01"),
        (1, 1, "2019-01-01"),
        (1, 2, "2019-01-08"),
        (2, 1, "2020-01-01"),
    ];
    let dated_episodes = [
        (2019, 1, "2019-03-04"),
        (2020, 1, "2020-03-04"),
        (2020, 2, "2020-03-05"),
    ];
    for (folder, name, episodes, wanted) in [
        (
            numbered,
            "Copper Street",
            &numbered_episodes[..],
            vec![Available, Missing, Available, Missing, Skipped],
        ),
        (
            dated,
            "Harbor Nightly",
            &dated_episodes[..],
            vec![Skipped, Missing, Available],
        ),
    ] {
        let h = Harness::new();
        let start = now();
        h.engine.follow(start).await;
        files.iter().for_each(|file| h.write(file));
        let parts = h.import(folder, show_metadata(name, 2019, episodes)).await;
        let mut states: Vec<_> = (parts.iter())
            .map(|part| (part.season, part.number, part.state))
            .collect();
        states.sort_by_key(|&(season, number, _)| (season, number));
        let expected: Vec<_> = (episodes.iter().zip(wanted))
            .map(|(&(season, number, _), state)| (Some(season), Some(number), state))
            .collect();
        assert_eq!(states, expected, "{name}");

        h.rounds_for_a_day(start).await;
        assert_eq!(h.indexer.searches(), 0, "{name}");
    }
}

/// The seasons a person chose on the row are what is wanted, whatever is on disk, and New
/// episodes is on unless it was turned off (BEHAVIORS.md 8.8).
#[tokio::test(start_paused = true)]
async fn an_imported_show_wants_the_seasons_a_person_chose() {
    use PartState::{Available, Missing, Skipped};
    let folder = "Copper Street (2019)";
    let dated = "Harbor Nightly (2019)";
    let episodes = [
        (0, 1, "2019-01-01"),
        (1, 1, "2019-01-08"),
        (2, 1, "2020-01-01"),
    ];
    let held = vec![Skipped, Available, Skipped];
    for (folder, chosen, future, wanted) in [
        (folder, json!({}), true, held.clone()),
        (folder, json!({"new_episodes": false}), false, held.clone()),
        (dated, json!({"new_episodes": false}), false, held),
        (
            folder,
            json!({"seasons": [0, 2]}),
            true,
            vec![Missing, Skipped, Missing],
        ),
        (
            dated,
            json!({"seasons": [2]}),
            true,
            vec![Skipped, Skipped, Missing],
        ),
    ] {
        let h = Harness::new();
        h.engine.follow(now()).await;
        h.write("Copper Street (2019)/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv");
        h.write("Harbor Nightly (2019)/Harbor Nightly - 2019-01-08 1080p WEB-DL.mkv");
        let name = folder.trim_end_matches(" (2019)");
        let metadata = show_metadata(name, 2019, &episodes);
        let (scope, mut parts) = h.import_wanting(folder, metadata, chosen.clone()).await;
        parts.sort_by_key(|part| part.season);
        // A held episode of a season left out still reads In Library.
        let states: Vec<_> = (parts.iter())
            .map(|part| match scope.includes(part, Announced::Before) {
                true => part.state,
                false => Skipped,
            })
            .collect();
        assert_eq!((scope.future, states), (future, wanted), "{name} {chosen}");
    }
}

/// A show found in two folders is wanted by the seasons of both, whichever is matched when the
/// second comes in, and nothing is searched. A Want a person set or canceled since stays theirs
/// (BEHAVIORS.md 8.8).
#[tokio::test(start_paused = true)]
async fn a_show_found_in_two_folders_wants_the_seasons_of_both() {
    use PartState::{Available, Missing, Skipped};
    let first = "Copper Street (2019)";
    let second = "Copper Street 2019";
    let episodes = [
        (1, 1, "2019-01-01"),
        (1, 2, "2019-01-08"),
        (2, 1, "2020-01-01"),
        (2, 2, "2020-01-08"),
        (3, 1, "2021-01-01"),
    ];
    let numbered = "Season 02/Copper Street - S02E01 1080p WEB-DL.mkv";
    let dated = "Copper Street - 2020-01-01 1080p WEB-DL.mkv";
    let none = json!({});
    let both = [Available, Missing, Available, Missing, Skipped];
    let one = [Available, Missing, Skipped, Skipped, Skipped];
    let nothing = json!({"seasons": [], "new_episodes": false});
    for (case, file, chosen, matched_between, then, wanted) in [
        ("both at once", numbered, [&none, &none], false, "", both),
        ("matched between", numbered, [&none, &none], true, "", both),
        ("named by date", dated, [&none, &none], false, "", both),
        (
            "season 1 left out of the first",
            dated,
            [&json!({"seasons": [3]}), &none],
            false,
            "",
            [Skipped, Skipped, Available, Missing, Missing],
        ),
        (
            "nothing of the first",
            numbered,
            [&nothing, &none],
            false,
            "",
            [Skipped, Skipped, Available, Missing, Skipped],
        ),
        (
            "set by a person",
            numbered,
            [&none, &none],
            true,
            "set",
            one,
        ),
    ] {
        let h = Harness::new();
        let start = now();
        h.engine.follow(start).await;
        h.write(&format!(
            "{first}/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv"
        ));
        h.write(&format!("{second}/{file}"));
        let metadata = show_metadata("Copper Street", 2019, &episodes);
        h.adopt(first, &metadata, chosen[0].clone()).await;
        if matched_between {
            h.matched(metadata.clone()).await;
        }
        if then == "set" {
            h.rescope(&metadata, Scope::seasons([1].into(), true)).await;
        }
        h.adopt(second, &metadata, chosen[1].clone()).await;
        let (scope, mut parts) = if matched_between {
            h.wanted(&metadata).await
        } else {
            h.matched(metadata).await
        };
        parts.sort_by_key(|part| (part.season, part.number));
        let states: Vec<_> = (parts.iter())
            .map(|part| match scope.includes(part, Announced::Before) {
                true => part.state,
                false => Skipped,
            })
            .collect();
        assert_eq!(states, wanted, "{case}");
        h.rounds_for_a_day(start).await;
        assert_eq!(h.indexer.searches(), 0, "{case}");
    }

    let h = Harness::new();
    h.write(&format!(
        "{first}/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv"
    ));
    h.write(&format!("{second}/{numbered}"));
    let metadata = show_metadata("Copper Street", 2019, &episodes);
    h.adopt(first, &metadata, none.clone()).await;
    h.matched(metadata.clone()).await;
    h.rescope(&metadata, Scope::nothing()).await;
    h.adopt(second, &metadata, none).await;
    assert!(h.wanted(&metadata).await.0.is_empty(), "canceled stays so");
}

/// A film an older build's scan took in has no Want: a day of rounds and a
/// higher Level in the Feed fetch nothing, with no Profile, with one, and once its file is
/// deleted.
#[tokio::test(start_paused = true)]
async fn a_film_with_no_want_is_never_searched_before_or_after_its_file_goes() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let title_id = h.adopted_film().await;
    assert_eq!(h.state(&title_id).await, None);
    let higher = || vec![release(HIGHER, 20)];
    h.fetches_nothing(start, higher(), "no Profile").await;

    // title_set refuses a Profile with no Want; set one under it so `available` alone
    // keeps the film from a search.
    let change = want::TitleChange {
        profile_id: Some(ProfileId::new("two")),
        ..want::TitleChange::default()
    };
    h.change_title(&title_id, change).await;
    h.fetches_nothing(start + DAY, higher(), "a Profile").await;

    h.delete(FILM);
    h.scan_one_gone().await;
    assert_eq!(h.open_warnings(WarningKind::FileGone).await.len(), 1);
    h.fetches_nothing(start + 2 * DAY, higher(), "deleted")
        .await;
    assert_eq!(h.state(&title_id).await, None, "a scan asks for nothing");
}

/// A done film whose file a person deleted: its Part goes `skipped`, the Want reads Missing
/// everywhere it is served, and nothing is fetched, not even a higher Level from a Feed. Put
/// back, the next scan closes its `file_gone` and the Want is `available` again,
/// `want_fulfilled` logged once more. Deleted again, only `want`, answering its `file_gone`,
/// fetches it.
#[tokio::test(start_paused = true)]
async fn a_done_films_deleted_file_is_done_once_put_back_and_fetched_once_wanted_again() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let want = h.held_film(FILM, "1080p").await;
    let title_id = &want.title.id;
    assert_eq!(h.state(title_id).await, Some(WantState::Available), "held");

    h.delete(FILM);
    h.scan_one_gone().await;
    let served = h.served_states(&want.id, title_id).await;
    assert_eq!(served, [(); 4].map(|()| json!("missing")), "deleted");
    h.fetches_nothing(start, vec![release(HIGHER, 20)], "deleted")
        .await;
    assert_eq!(
        h.part_state(title_id).await,
        [PartState::Skipped],
        "deleted"
    );
    assert_eq!(h.state(title_id).await, Some(WantState::Missing), "deleted");
    assert_eq!(
        h.events("want_fulfilled").await,
        1,
        "deleted: only at first"
    );

    h.write(FILM);
    h.scan().await;
    let gone = h.open_warnings(WarningKind::FileGone).await;
    assert_eq!(gone, [], "put back");
    assert_eq!(
        h.state(title_id).await,
        Some(WantState::Available),
        "put back"
    );
    assert_eq!(h.events("want_fulfilled").await, 2, "put back");
    h.scan().await;
    assert_eq!(h.events("want_fulfilled").await, 2, "put back: logged once");
    h.rounds_for_a_day(start + DAY).await;
    assert_eq!(h.indexer.searches(), 0, "put back");

    h.delete(FILM);
    h.scan_one_gone().await;
    let answered = h.answer("want").await;
    let jobs = answered["jobs"].as_array().unwrap().len();
    assert_eq!(jobs, 1, "wanted again: {answered:#}");
    h.pace(start + 2 * DAY + MINUTE).await;
    assert_eq!(h.indexer.searches(), 1, "wanted again");
}

/// A Title no metadata source matched has no id to search by, so its `file_gone`
/// offers Remove only and refuses `want`.
#[tokio::test(start_paused = true)]
async fn a_gone_file_on_a_title_with_no_match_offers_no_want_it_again() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    let want = h.held_film(FILM, "1080p").await;
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', NULL) WHERE id = ?1",
                [&want.title.id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.delete(FILM);
    h.scan().await;
    let gone = h.open_warnings(WarningKind::FileGone).await;
    assert_eq!(gone.len(), 1, "{gone:#?}");
    let shown = h
        .call("warning_get", json!({ "warning_id": gone[0].id }))
        .await;
    assert_eq!(shown["answers"], json!(["remove"]), "{shown:#}");
    let input = json!({ "warning_id": gone[0].id, "answer": "want" });
    assert!(h.try_call("warning_answer", input).await.is_err());
}

/// An open Want, a running show with both episodes held: the episode whose file a person deleted is
/// neither searched by the worker nor taken from a Feed until `want` answers its
/// `file_gone`, and the Want reads Missing meanwhile. The `file_gone` carries no `want_id`, yet
/// `warning_list` by `want_id` lists it: a Want's Warnings are every open one about its Title.
#[tokio::test(start_paused = true)]
async fn an_open_wants_deleted_episode_is_fetched_only_once_wanted_again() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (want, paths) = h.held_show(&["1080p", "2160p"]).await;
    let title_id = &want.title.id;
    assert_eq!(h.state(title_id).await, Some(WantState::MayReturn), "held");

    h.delete(&paths[0]);
    h.scan_one_gone().await;
    let gone = h.open_warnings(WarningKind::FileGone).await;
    let listed = h.call("warning_list", json!({ "want_id": want.id })).await;
    let ids: Vec<&Value> = (listed["items"].as_array().unwrap().iter())
        .map(|warning| &warning["id"])
        .collect();
    assert_eq!(ids, [&json!(gone[0].id)], "deleted: {listed:#}");
    let offered = release("Copper.Street.S01E01.2160p.WEB-DL-GROUP", 5);
    h.fetches_nothing(start, vec![offered], "deleted").await;
    assert_eq!(
        h.part_state(title_id).await,
        [PartState::Skipped, PartState::Available],
        "deleted"
    );
    assert_eq!(h.state(title_id).await, Some(WantState::Missing), "deleted");
    let plan = json!({ "title_id": title_id, "plan": true });
    let planned = h.call("want_search", plan).await;
    let planned = planned["part_ids"].as_array().unwrap().len();
    assert_eq!(planned, 1, "a search takes in the held one alone");

    let answered = h.answer("want").await;
    let jobs = answered["jobs"].as_array().unwrap().len();
    assert_eq!(jobs, 2, "wanted again, and the held one: {answered:#}");
    h.pace(start + DAY + MINUTE).await;
    assert_eq!(
        h.indexer.searches(),
        3,
        "wanted again: each episode, then their season once"
    );
}

/// BEHAVIORS.md 7.6: a dismissed `file_gone` counts again among the Warnings when another
/// file of the show goes. Two show: the second file's new Warning, and the first raised
/// again, which `warning::raise` un-dismisses.
#[tokio::test(start_paused = true)]
async fn a_dismissed_file_gone_shows_again_when_another_file_goes() {
    let h = Harness::new();
    let (_, paths) = h.held_show(&["2160p", "2160p"]).await;
    let shown = || async {
        let input = json!({ "dismissed": false, "newest_first": true });
        let listed = h.call("warning_list", input).await;
        let items = listed["items"].as_array().unwrap().iter();
        let ids: Vec<String> = items
            .map(|w| w["id"].as_str().unwrap().to_owned())
            .collect();
        ids
    };

    h.delete(&paths[0]);
    h.scan().await;
    let gone = h.open_warnings(WarningKind::FileGone).await;
    let id = gone[0].id.to_string();
    h.call("warning_dismiss", json!({ "warning_id": id })).await;
    assert_eq!(shown().await, Vec::<String>::new(), "dismissed");
    h.scan().await;
    assert_eq!(shown().await, Vec::<String>::new(), "nothing more gone");

    h.delete(&paths[1]);
    h.scan().await;
    let shown = shown().await;
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown.contains(&id), "the dismissed one shows again");
}

/// A scan refused `too_many_gone` marks each missing file not found, counted beside
/// its film or show, and nothing else moves: Parts, Wants, Warnings and searches. The next
/// scan not refused clears every mark, whether the file is back, moved or gone.
#[tokio::test(start_paused = true)]
async fn a_refused_scan_counts_missing_files_not_found_until_a_scan_settles_them() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let film_path = "Arrow Lake (2019)/Arrow Lake (2019) 2160p WEB-DL.mkv";
    let film = h.held_film(film_path, "2160p").await;
    let (show, episodes) = h.held_show(&["2160p"; 3]).await;
    let states = (h.state(&film.title.id).await, h.state(&show.title.id).await);
    let none = BTreeMap::from([
        ("Arrow Lake".to_owned(), 0),
        ("Copper Street".to_owned(), 0),
    ]);
    assert_eq!(h.not_found().await, none);

    h.ask_when_missing_more_than(10);
    let outside = h.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let films = h.path("films");
    for (relative, aside) in [
        (film_path, "film"),
        (&episodes[0], "1"),
        (&episodes[1], "2"),
    ] {
        std::fs::rename(films.join(relative), outside.join(aside)).unwrap();
    }
    let refused = h.engine.scan_library().await;
    assert!(refused.is_err(), "{refused:#?}");
    let counted = BTreeMap::from([
        ("Arrow Lake".to_owned(), 1),
        ("Copper Street".to_owned(), 2),
    ]);
    assert_eq!(h.not_found().await, counted);
    assert_eq!(
        h.not_found_files(&film.title.id).await,
        (vec![film_path.to_owned()], 1)
    );
    assert_eq!(
        h.not_found_files(&show.title.id).await,
        (episodes[..2].to_vec(), 2)
    );
    assert_eq!(h.part_state(&film.title.id).await, [PartState::Available]);
    assert_eq!(
        h.part_state(&show.title.id).await,
        [PartState::Available; 3]
    );
    assert_eq!(
        (h.state(&film.title.id).await, h.state(&show.title.id).await),
        states
    );
    assert_eq!(h.open_warnings(WarningKind::FileGone).await, []);
    h.rounds_for_a_day(start).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));

    // Back at its path, moved within its season, and still away: found, paired, gone.
    h.ask_when_missing_more_than(100);
    std::fs::rename(outside.join("1"), films.join(&episodes[0])).unwrap();
    let renamed = "Copper Street (2019)/Season 01/Copper Street 1x02.mkv";
    std::fs::rename(outside.join("2"), films.join(renamed)).unwrap();
    let settled = h.scan().await;
    let scan = &settled.media_paths[&MediaPathId::new("films")];
    assert_eq!((scan.moved, scan.gone), (1, 1), "{settled:#?}");
    assert_eq!(h.not_found().await, none);
    assert_eq!(h.not_found_files(&show.title.id).await, (vec![], 0));
}

/// A Media path whose folder is missing, as a drive not mounted: every file in it is not
/// found until a scan of it succeeds.
#[tokio::test(start_paused = true)]
async fn a_missing_media_path_counts_its_files_not_found() {
    let h = Harness::new();
    let (film, part) = h
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    h.hold(part, FILM, "1080p").await;
    let (films, away) = (h.path("films"), h.path("away"));
    std::fs::rename(&films, &away).unwrap();
    assert!(h.engine.scan_library().await.is_err());
    assert_eq!(
        h.not_found_files(&film.title.id).await,
        (vec![FILM.to_owned()], 1)
    );
    assert_eq!(h.part_state(&film.title.id).await, [PartState::Available]);

    std::fs::rename(&away, &films).unwrap();
    h.scan().await;
    assert_eq!(h.not_found_files(&film.title.id).await, (vec![], 0));
}

/// An ended show, done with both episodes held, loses one: the Want reads Missing, nothing
/// is fetched for either episode, and `remove`, which keeps a show with a file on disk,
/// leaves the gone episode unwanted and the Want Done again.
#[tokio::test(start_paused = true)]
async fn a_done_shows_deleted_episode_reads_missing_until_removed() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (want, paths) = h.held_show(&["1080p", "1080p"]).await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.status', 'ended') WHERE id = ?1",
                [&id],
            )?;
            want::fulfill(c, &id)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(h.state(&title_id).await, Some(WantState::Available), "held");

    h.delete(&paths[0]);
    h.scan().await;
    let served = h.served_states(&want.id, &title_id).await;
    assert_eq!(served, [(); 4].map(|()| json!("missing")), "deleted");
    let offered = ["S01E01", "S01E02"]
        .map(|episode| release(&format!("Copper.Street.{episode}.2160p.WEB-DL-GROUP"), 5));
    h.fetches_nothing(start, offered.into(), "deleted").await;

    let answered = h.answer("remove").await;
    assert_eq!(answered["title_removed"], false, "removed: {answered:#}");
    assert_eq!(
        h.state(&title_id).await,
        Some(WantState::Available),
        "removed"
    );
    assert_eq!(
        h.part_state(&title_id).await,
        [PartState::Skipped, PartState::Available],
        "removed"
    );
    // Done again, its 1080p episode is not searched for better.
    h.rounds_for_a_day(start + 2 * DAY).await;
    assert_eq!(h.indexer.searches(), 0, "removed");
}
