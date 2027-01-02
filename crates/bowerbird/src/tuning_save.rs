//! What a save changes past itself: one that edits a Profile's Levels says how many running
//! Downloads the edit rules out, one that changes a Profile, a point, a language, an
//! upgrade threshold or a Tracker's points offers a search of the Titles it judges anew,
//! refused while such a search runs.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_config::SettingsSection;
use bowerbird_config::config::{
    ItemNote, Joint, JointCheck, JointSave, LikelyReplacement, ReplacementFile, SaveFieldError,
    SaveNote,
};
use bowerbird_core::id::{ProfileId, TrackerId};
use bowerbird_core::title::name_and_year;
use bowerbird_core::{Caller, ConfigKind, Kind, OperationError, Profile, Scoring, Title, date};
use bowerbird_engine::{
    Engine, EngineSettings, RankedRelease, ScoringSettings, SearchedFor, Tuning,
};
use bowerbird_trackers::{Adapter, Tracker, Trackers};
use serde_json::{Map, Value};

pub(crate) fn joint_check(engine: Engine, trackers: Arc<Trackers>) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let (engine, trackers) = (engine.clone(), Arc::clone(&trackers));
        Box::pin(async move {
            let mut joint = Joint::default();
            let mut tuning = Tuning {
                engine: section(&save.after, EngineSettings::KEY),
                scoring: section(&save.after, ScoringSettings::KEY),
                ..Tuning::default()
            };
            let mut changed = numbers_changed(&save.before, &save.after);
            tuning.numbers = !changed.is_empty();
            let mut rule_out = BTreeSet::new();
            let missing = (engine.first_read_searches(feeds_on(&save, &trackers))).await?;
            joint.missing_searches = u32::try_from(missing).unwrap_or(u32::MAX);
            for change in &save.changes {
                if change.kind == Tracker::KEY {
                    let id = TrackerId::from(change.id.clone());
                    let after =
                        (change.item.clone()).and_then(|item| serde_json::from_value(item).ok());
                    let points = |tracker: Option<&Tracker>| {
                        tracker.map_or((0, 0), |t| (t.points(Kind::Film), t.points(Kind::Show)))
                    };
                    let edited = points(after.as_ref());
                    if points(trackers.get(&id).as_ref()) != edited {
                        tuning.numbers = true;
                        changed.insert(format!("{}.{id}", Tracker::KEY));
                        tuning.trackers.insert(id, edited);
                    }
                    continue;
                }
                if change.kind != Profile::KEY {
                    continue;
                }
                // A delete, or an item its own check refuses.
                let Some(Ok(edited)) = (change.item.clone()).map(serde_json::from_value::<Profile>)
                else {
                    continue;
                };
                // A renamed Profile's Titles are still on its old id here.
                let id = ProfileId::from(
                    (change.renamed_from.clone()).unwrap_or_else(|| change.id.clone()),
                );
                if !engine.judges_anew(&id, &edited) {
                    continue;
                }
                changed.insert(format!("{}.{}", Profile::KEY, change.id));
                let ruled_out = engine.ruled_out_by_edit(&id, &edited).await?;
                tuning.profiles.insert(id, edited);
                if ruled_out > 0 {
                    rule_out.insert(ProfileId::from(change.id.clone()));
                    joint.notes.push(ItemNote {
                        kind: change.kind.clone(),
                        id: change.id.clone(),
                        note: SaveNote {
                            ruled_out,
                            ..SaveNote::default()
                        },
                    });
                }
            }
            if tuning.profiles.is_empty() && !tuning.numbers {
                return Ok(joint);
            }
            if save.search && matches!(save.caller, Caller::Token { .. }) {
                joint.refused.push(SaveFieldError::new(
                    None,
                    None,
                    "search",
                    "a tuner save by an agent starts no search",
                ));
                return Ok(joint);
            }
            engine.library_search_lets_tune().await?;
            let work = engine.tuning_work(tuning, save.plan).await?;
            joint.searches = u32::try_from(work.searches.len()).unwrap_or(u32::MAX);
            joint.unknown = work.estimate.unknown;
            joint.replacements = (work.estimate.replacements.into_iter())
                .map(|one| LikelyReplacement {
                    title_id: one.title.id.to_string(),
                    title: name_and_year(&one.title.name, one.title.year),
                    parts: one.parts,
                    held: one.held.map(side),
                    release: side(one.release),
                    searched_at: date::timestamp(one.searched_at),
                })
                .collect();
            let by = save.caller.to_string();
            joint.then.push(Box::pin(async move {
                let titles = work.searches;
                let done = if save.search {
                    engine.search_tuned(titles, rule_out, &by).await
                } else {
                    engine.offer_library_search(changed, titles).await
                };
                if let Err(error) = done {
                    tracing::error!(%error, "searching the library after a tuning save");
                }
            }));
            Ok::<_, OperationError>(joint)
        })
    })
}

/// The Trackers the save leaves on with their Feed, each with the Titles it is searched for.
fn feeds_on(save: &JointSave, trackers: &Trackers) -> Vec<(TrackerId, SearchedFor)> {
    let mut on: Vec<(TrackerId, SearchedFor)> = Vec::new();
    for change in save.changes.iter().filter(|c| c.kind == Tracker::KEY) {
        let item = change.item.clone();
        let Some(Ok(tracker)) = item.map(serde_json::from_value::<Tracker>) else {
            continue;
        };
        let brought = (save.changes.iter())
            .filter(|c| c.kind == Adapter::KEY && c.id.as_str() == tracker.adapter.as_str())
            .find_map(|c| serde_json::from_value::<Adapter>(c.item.clone()?).ok());
        let Some(adapter) = brought.or_else(|| trackers.adapters().get(&tracker.adapter)) else {
            continue;
        };
        if tracker.enabled && tracker.check_new_releases {
            let searched = move |title: &Title| tracker.searched_for(title, &adapter.search);
            on.push((TrackerId::from(change.id.clone()), Box::new(searched)));
        }
    }
    on
}

fn side(release: RankedRelease) -> ReplacementFile {
    ReplacementFile {
        name: release.name,
        bytes: release.bytes,
        score: release.score.total,
    }
}

fn section(settings: &Map<String, Value>, key: &str) -> Map<String, Value> {
    (settings.get(key).and_then(Value::as_object))
        .cloned()
        .unwrap_or_default()
}

/// The points, upgrade thresholds and languages that changed, as `scoring.hdr`.
fn numbers_changed(before: &Map<String, Value>, after: &Map<String, Value>) -> BTreeSet<String> {
    let changed = |key: &str, name: &str| {
        let at = |settings| section(settings, key).get(name).cloned();
        at(before) != at(after)
    };
    let known = serde_json::to_value(Scoring::default()).unwrap_or_default();
    let points = known.as_object().into_iter().flat_map(Map::keys);
    (points.map(|name| (ScoringSettings::KEY, name.as_str())))
        .chain([(EngineSettings::KEY, "languages")])
        .filter(|(key, name)| changed(key, name))
        .map(|(key, name)| format!("{key}.{name}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{
        MediaPathId, PartId, ProfileId, ReleaseId, TitleId, TokenId, TrackerId, UserId,
    };
    use bowerbird_core::{
        Access, CallContext, Caller, DownloadLink, EventBus, ExternalIds, FileNumbering, Kind,
        LibraryPath, PartNumber, PartState, Quality, Release, Resolution, Scope, Source,
    };
    use bowerbird_library::media_file;
    use bowerbird_titles::want::{self, NewWant};
    use serde_json::{Value, json};

    use crate::testing::call;

    fn mine(resolutions: &[&str]) -> Value {
        let levels: Vec<Value> = (resolutions.iter())
            .map(|resolution| json!({"resolution": resolution}))
            .collect();
        json!({"kind": "profile", "id": "mine", "item": {"levels": levels}})
    }

    /// A missing film under `profile`, matched.
    async fn film(app: &crate::App, name: &str, profile: &str) -> TitleId {
        let (name, profile) = (name.to_owned(), ProfileId::new(profile));
        (app.store)
            .call(move |c| {
                // An id of its own keeps its Want matched.
                let tmdb_id = name.bytes().map(u64::from).sum::<u64>();
                let new = NewWant {
                    kind: Kind::Film,
                    name,
                    year: Some(2019),
                    ids: ExternalIds {
                        tmdb_id: Some(tmdb_id),
                        ..ExternalIds::default()
                    },
                    scope: Scope::default(),
                    profile_id: profile,
                };
                let added = want::add(c, &EventBus::default(), new, "local")?;
                c.execute(
                    "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                     WHERE id = ?1",
                    [&added.id],
                )?;
                let part_id = want::film_part(c, &added.title.id)?;
                want::set_part_state(c, &part_id, PartState::Missing)?;
                Ok(added.title.id)
            })
            .await
            .expect("film added")
    }

    /// The Titles the saves offer to search, by name. No Task waits for any of them.
    async fn offered(app: &crate::App) -> Vec<String> {
        let listed = call(app, "task_list", json!({})).await;
        assert_eq!(listed["queued"], 0, "a save queues nothing: {listed}");
        let search = call(app, "library_search_get", json!({})).await;
        let names: Vec<String> = (app.store)
            .call(|c| {
                Ok(c.prepare(
                    "SELECT json_extract(title.body, '$.name') FROM library_search_title
                     JOIN title ON title.id = title_id ORDER BY 1",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?)
            })
            .await
            .expect("offered titles");
        assert_eq!(search["titles"], names.len(), "{search}");
        let state = if names.is_empty() { "none" } else { "offered" };
        assert_eq!(search["state"], state, "{search}");
        names
    }

    fn tracker(film_points: i64) -> Value {
        let access = json!({"username": "tracker.ok.username", "password": "tracker.ok.password"});
        json!({"kind": "tracker", "id": "ok", "item": {"name": "Site", "adapter": "example-form",
            "url": "http://127.0.0.1:1/", "username": access["username"], "password": access["password"],
            "film_points": film_points}})
    }

    /// A Library of films with a Tracker on a closed port: Amber Field and Birch Lane under
    /// `mine` and Other Film under `hd`, all missing, and Cedar Point under `mine` held and Locked.
    /// No Task runs: the engine is not started.
    async fn films(dir: &std::path::Path) -> crate::App {
        let app = crate::app_in(dir);
        let films = dir.join("films");
        std::fs::create_dir_all(&films).expect("films folder");
        let library = json!({"kind": "library", "id": "library", "item": {
            "media_paths": [{"id": "films", "path": films, "download_folder": crate::testing::DOWNLOADS, "films": true}]}});
        let secrets = json!({"tracker.ok.username": "x", "tracker.ok.password": "x"});
        let setup = json!({"config": [library, tracker(0), mine(&["1080p"])], "secrets": secrets});
        let saved = call(&app, "settings_save", setup).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        film(&app, "Amber Field", "mine").await;
        film(&app, "Birch Lane", "mine").await;
        let locked = film(&app, "Cedar Point", "mine").await;
        hold(&app, &locked, Source::WebDl, None).await;
        lock(&app, &locked).await;
        film(&app, "Other Film", "hd").await;
        app
    }

    /// A Tracker saved with its Feed on tells, in the plan and in the save, how many searches its
    /// first read starts: Amber Field, Birch Lane and Other Film, which an import found missing.
    #[tokio::test]
    async fn a_saved_tracker_tells_how_many_missing_searches_it_starts() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = films(dir.path()).await;
        let found = (app.store).call(|c| {
            let missing: Vec<PartId> = (c.prepare("SELECT id FROM part")?)
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            want::found_missing(c, &missing)
        });
        found.await.expect("found missing");
        for (case, feed, enabled, starts) in [
            ("feed off", false, true, None),
            ("tracker off", true, false, None),
            ("turned on", true, true, Some(3)),
        ] {
            let mut item = tracker(1);
            item["item"]["check_new_releases"] = json!(feed);
            item["item"]["enabled"] = json!(enabled);
            for plan in [true, false] {
                let save = json!({"config": [item.clone()], "plan": plan});
                let answer = call(&app, "settings_save", save).await;
                assert_eq!(answer["errors"], json!([]), "{case}: {answer}");
                let told = answer["missing_searches"].as_u64();
                assert_eq!(told, starts, "{case}, plan: {plan}");
            }
        }
    }

    async fn lock(app: &crate::App, title_id: &TitleId) {
        let set = json!({"title_id": title_id, "locked": true});
        call(app, "title_update", set).await;
    }

    /// A save that changes one Profile's Levels searches for nothing: it offers each Title under
    /// it once, a missing Locked one too. Another Profile's Title and a Locked one with its file
    /// are not offered.
    #[tokio::test]
    async fn a_profile_save_searches_nothing_and_offers_each_title_under_it_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = films(dir.path()).await;
        lock(&app, &film(&app, "Dale End", "mine").await).await;

        let edit = json!({"config": [mine(&["2160p", "1080p"])], "plan": true});
        let planned = call(&app, "settings_save", edit).await;
        assert_eq!(planned["searches"], 3, "{planned}");
        assert_eq!(
            offered(&app).await,
            Vec::<String>::new(),
            "a plan offers nothing"
        );

        let saved = call(
            &app,
            "settings_save",
            json!({"config": [mine(&["2160p", "1080p"])]}),
        )
        .await;
        assert_eq!(saved["searches"], 3, "{saved}");
        assert_eq!(
            offered(&app).await,
            ["Amber Field", "Birch Lane", "Dale End"]
        );

        let again = call(&app, "settings_save", json!({"config": [mine(&["2160p"])]})).await;
        assert_eq!(again["searches"], 3, "{again}");
        assert_eq!(
            offered(&app).await,
            ["Amber Field", "Birch Lane", "Dale End"]
        );
    }

    fn release(tracker: &str, name: &str, gb: u64) -> Release {
        let tracker_id = TrackerId::new(tracker);
        Release {
            id: ReleaseId::of(&tracker_id, name),
            tracker_id,
            name: name.to_owned(),
            link: DownloadLink::marked("", &Access::default()),
            bytes: Some(gb * 1_000_000_000),
            seeders: Some(50),
            peers: None,
            published_at: None,
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        }
    }

    /// Gives the film an English 1080p file of 8 GB, from `source`, off `tracker` when it came
    /// from one.
    async fn hold(app: &crate::App, title_id: &TitleId, source: Source, tracker: Option<&str>) {
        let title_id = title_id.clone();
        let part_id = (app.store)
            .call(move |c| want::film_part(c, &title_id))
            .await
            .expect("film's part");
        hold_part(app, part_id, source, tracker).await;
    }

    async fn hold_part(app: &crate::App, part_id: PartId, source: Source, tracker: Option<&str>) {
        let from = tracker.map(|id| release(id, "Some.Film.2019.1080p.English-X", 8));
        (app.store)
            .call(move |c| {
                let path = LibraryPath::new(format!("{part_id}/Some.Film.2019.1080p.English.mkv"));
                let media_path = MediaPathId::new("films");
                let file = media_file::NewMediaFile {
                    quality: Quality {
                        resolution: Some(Resolution::P1080),
                        source: Some(source),
                        ..Quality::default()
                    },
                    ..media_file::NewMediaFile::new(
                        part_id.clone(),
                        media_path,
                        path,
                        8_000_000_000,
                    )
                };
                match &from {
                    Some(from) => media_file::record_placed(c, &file, from)?,
                    None => media_file::record(c, &file)?,
                };
                want::set_part_state(c, &part_id, PartState::Available)?;
                Ok(())
            })
            .await
            .expect("file held");
    }

    /// [`films`], then held: Dun Hill, a broadcast capture found on disk, and Elm Road, a
    /// WEB-DL from Tracker `ok`, both under `mine`.
    async fn held_films(dir: &std::path::Path) -> crate::App {
        let app = films(dir).await;
        let thresholds = json!({"values": {"scoring.films_upgrade_threshold": 100,
            "scoring.shows_upgrade_threshold": 100}});
        call(&app, "settings_save", thresholds).await;
        let dun = film(&app, "Dun Hill", "mine").await;
        hold(&app, &dun, Source::Tv, None).await;
        let elm = film(&app, "Elm Road", "mine").await;
        hold(&app, &elm, Source::WebDl, Some("ok")).await;
        app
    }

    /// A number offers only the films whose file a Release could not replace before and may
    /// now, and none that holds nothing. The plan counts what the save then offers.
    #[tokio::test]
    async fn a_number_offers_only_the_films_whose_file_it_lets_be_replaced() {
        let value = |key: &str, to: i64| json!({"values": {key: to}, "config": []});
        let points = |to: i64| json!({"config": [tracker(to)]});
        let cases = [
            (
                "a higher threshold",
                value("scoring.films_upgrade_threshold", 300),
                vec![],
            ),
            (
                "a lower threshold",
                value("scoring.films_upgrade_threshold", 50),
                vec!["Dun Hill", "Elm Road"],
            ),
            (
                "the threshold of shows",
                value("scoring.shows_upgrade_threshold", 50),
                vec![],
            ),
            (
                "more for the tracker one came from",
                points(50),
                vec!["Dun Hill"],
            ),
            ("less for it", points(-50), vec!["Elm Road"]),
            (
                "less for captures",
                value("scoring.recorded_from_tv", -400),
                vec!["Dun Hill"],
            ),
            (
                "more for captures",
                value("scoring.recorded_from_tv", -200),
                vec!["Elm Road"],
            ),
            ("a season", value("scoring.full_season", 5000), vec![]),
            (
                "HDR where no level prefers it",
                value("scoring.hdr", 900),
                vec![],
            ),
        ];
        for (what, save, expected) in cases {
            let dir = tempfile::tempdir().expect("temp dir");
            let app = held_films(dir.path()).await;
            let mut plan = save.clone();
            plan["plan"] = true.into();
            let planned = call(&app, "settings_save", plan).await;
            assert_eq!(planned["errors"], json!([]), "{what}: {planned}");
            assert_eq!(offered(&app).await, Vec::<String>::new(), "{what}: planned");
            call(&app, "settings_save", save).await;
            let offered = offered(&app).await;
            assert_eq!(offered, expected, "{what}");
            let count = planned["searches"].as_u64().unwrap_or(0);
            assert_eq!(count, offered.len() as u64, "{what}: {planned}");
        }
    }

    /// The points of a Tracker that is off count for the film held from it: with only
    /// another Tracker on, 100 more offer nothing, and taking them away offers that film.
    #[tokio::test]
    async fn a_held_file_keeps_the_points_of_a_tracker_that_is_off() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = held_films(dir.path()).await;
        let mut other = tracker(0);
        other["id"] = json!("other");
        other["item"]["username"] = json!("tracker.other.username");
        other["item"]["password"] = json!("tracker.other.password");
        let secrets = json!({"tracker.other.username": "x", "tracker.other.password": "x"});
        let add = json!({"config": [other], "secrets": secrets});
        let added = call(&app, "settings_save", add).await;
        assert_eq!(added["errors"], json!([]), "{added}");
        for (points, expected) in [(0, &[][..]), (100, &[]), (0, &["Elm Road"])] {
            let mut off = tracker(points);
            off["item"]["enabled"] = json!(false);
            let saved = call(&app, "settings_save", json!({"config": [off]})).await;
            assert_eq!(saved["errors"], json!([]), "{saved}");
            assert_eq!(offered(&app).await, expected, "{points}");
        }
    }

    /// A show whose only episode off Tracker `ok` was picked: less for that Tracker lets no
    /// other of its files be replaced, so the show is offered only while nothing is picked.
    #[tokio::test]
    async fn a_number_that_reaches_only_a_picked_episode_offers_no_show() {
        for picked in [false, true] {
            let dir = tempfile::tempdir().expect("temp dir");
            let app = films(dir.path()).await;
            let threshold = json!({"values": {"scoring.shows_upgrade_threshold": 100}});
            call(&app, "settings_save", threshold).await;
            let parts = (app.store)
                .call(move |c| {
                    let new = NewWant {
                        kind: Kind::Show,
                        name: "Fir Cove".to_owned(),
                        year: Some(2019),
                        ids: ExternalIds {
                            tmdb_id: Some(7),
                            ..ExternalIds::default()
                        },
                        scope: Scope::seasons([1].into(), false),
                        profile_id: ProfileId::new("mine"),
                    };
                    let added = want::add(c, &EventBus::default(), new, "local")?;
                    c.execute(
                        "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                         WHERE id = ?1",
                        [&added.id],
                    )?;
                    let mut parts = Vec::new();
                    for number in [1, 2] {
                        let at = FileNumbering::Numbered(PartNumber { season: 1, number });
                        parts.push(want::show_part(c, &added.title.id, &at)?);
                    }
                    Ok(parts)
                })
                .await
                .expect("show added");
            hold_part(&app, parts[0].clone(), Source::WebDl, Some("ok")).await;
            hold_part(&app, parts[1].clone(), Source::WebDl, None).await;
            (app.store)
                .call(move |c| want::set_picked(c, &parts[..1], picked))
                .await
                .expect("first episode picked");

            let mut less = tracker(0);
            less["item"]["show_points"] = json!(-50);
            let saved = call(&app, "settings_save", json!({"config": [less]})).await;
            assert_eq!(saved["errors"], json!([]), "{saved}");
            let expected: &[&str] = if picked { &[] } else { &["Fir Cove"] };
            assert_eq!(offered(&app).await, expected, "picked: {picked}");
        }
    }

    /// A language only adds points to what a Feed brings: whatever its points, no film is offered.
    #[tokio::test]
    async fn a_language_offers_no_film() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = held_films(dir.path()).await;
        for german in [50, 2000] {
            let listed = json!({"values": {"engine.languages": [
                {"language": "english", "points": 100},
                {"language": "german", "points": german}]}});
            let saved = call(&app, "settings_save", listed).await;
            assert_eq!(saved["errors"], json!([]), "{saved}");
            assert_eq!(offered(&app).await, Vec::<String>::new(), "{german}");
        }
    }

    /// A plan lists the held files a Release of their last search, however old, now replaces,
    /// each with that search's date; a film never searched is counted apart.
    #[tokio::test]
    async fn a_plan_lists_the_replacements_the_last_searches_hold() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = held_films(dir.path()).await;
        // The held file's name says English.
        let english = json!({"values": {"engine.languages": [{"language": "english"}]}});
        call(&app, "settings_save", english).await;
        let search = json!({"part_ids": [], "answered": ["ok"], "releases": [
            release("ok", "Dun.Hill.2019.1080p.English.HDTV.x264-A", 8)]});
        (app.store)
            .call(move |c| {
                let title_id: TitleId = c.query_row(
                    "SELECT id FROM title WHERE json_extract(body, '$.name') = 'Dun Hill'",
                    [],
                    |row| row.get(0),
                )?;
                let part_id = want::film_part(c, &title_id)?;
                // A Tracker's points count only against a file whose own Tracker is known.
                c.execute(
                    r#"UPDATE media_file SET body = json_set(body, '$.tracker_id', 'other',
                         '$.release_name', 'Dun.Hill.2019.1080p.English.HDTV.x264-B')
                       WHERE part_id = ?1"#,
                    [&part_id],
                )?;
                let mut search = search;
                search["part_ids"] = json!([part_id]);
                search["ids"] = json!(want::title(c, &title_id)?.ids);
                c.execute(
                    "INSERT INTO last_search_result (title_id, asked_for, searched_at, body)
                     VALUES (?1, ?2, 1, ?3)",
                    (title_id, part_id, search.to_string()),
                )?;
                Ok(())
            })
            .await
            .expect("search kept");
        let plan = |points: i64| json!({"config": [tracker(points)], "plan": true});
        let enough = call(&app, "settings_save", plan(150)).await;
        let listed = enough["replacements"].as_array().expect("replacements");
        assert_eq!(
            (&enough["searches"], listed.len()),
            (&json!(1), 1),
            "{enough}"
        );
        assert_eq!(listed[0]["searched_at"], "1970-01-01T00:00:01Z", "{enough}");
        assert_eq!(
            (
                &listed[0]["title"],
                &listed[0]["held"]["bytes"],
                &listed[0]["release"]["name"]
            ),
            (
                &json!("Dun Hill (2019)"),
                &json!(8_000_000_000_u64),
                &json!("Dun.Hill.2019.1080p.English.HDTV.x264-A")
            ),
            "{enough}"
        );
        let short = call(&app, "settings_save", plan(50)).await;
        assert_eq!(
            (&short["searches"], &short["replacements"]),
            (&json!(1), &Value::Null),
            "{short}"
        );
        let edit = json!({"config": [mine(&["2160p", "1080p"])], "plan": true});
        let levels = call(&app, "settings_save", edit).await;
        assert_eq!(
            (&levels["searches"], &levels["unknown"]),
            (&json!(4), &json!(3)),
            "{levels}"
        );
    }

    /// With `search`, a save queues a search of each Title it judges anew and offers none; an
    /// agent's is refused whole.
    #[tokio::test]
    async fn a_profile_save_with_its_searches_on_searches_each_title_and_an_agent_may_not() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = films(dir.path()).await;
        let edit = json!({"config": [mine(&["2160p", "1080p"])], "search": true});
        let context = CallContext {
            caller: Caller::Token {
                user: UserId::generate(),
                token: TokenId::generate(),
                scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
            },
        };
        let agents = app.registry.call(context, "settings_save", edit.clone());
        let refused = agents.await.expect("operation answers");
        assert_eq!(refused["errors"][0]["field"], "search", "{refused}");
        assert_eq!(offered(&app).await, Vec::<String>::new(), "nothing saved");

        let saved = call(&app, "settings_save", edit).await;
        assert_eq!(saved["searches"], 2, "{saved}");
        let listed = call(&app, "task_list", json!({})).await;
        assert_eq!(listed["queued"], 2, "{listed}");
        let search = call(&app, "library_search_get", json!({})).await;
        assert_eq!(search["state"], "none", "{search}");
    }

    /// While the Library is searched no value it judges by is saved, and every other one is.
    #[tokio::test]
    async fn no_tuning_value_is_saved_while_the_library_is_searched() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = films(dir.path()).await;
        let edit = |levels: &[&str]| json!({"config": [mine(levels)]});
        call(&app, "settings_save", edit(&["2160p", "1080p"])).await;
        let started = call(&app, "library_search", json!({"action": "start"})).await;
        assert_eq!(started["started"], 2, "{started}");

        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let refused = (app.registry)
            .call(context, "settings_save", edit(&["2160p"]))
            .await
            .expect_err("refused while it searches");
        assert_eq!(
            refused.kind,
            bowerbird_core::ErrorKind::Conflict,
            "{refused:?}"
        );
        let theme = json!({"values": {"appearance.theme": "classic"}});
        let other = call(&app, "settings_save", theme).await;
        assert_eq!(other["errors"], json!([]), "{other}");

        call(&app, "library_search", json!({"action": "cancel"})).await;
        assert_eq!(offered(&app).await, ["Amber Field", "Birch Lane"]);
        let saved = call(&app, "settings_save", edit(&["2160p"])).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        call(&app, "library_search", json!({"action": "dismiss"})).await;
        assert_eq!(offered(&app).await, Vec::<String>::new());
    }
}
