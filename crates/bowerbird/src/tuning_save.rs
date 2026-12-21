//! A tuning save: one that edits a Profile's Levels says how many running Downloads the edit
//! rules out (#2777), and one that changes a Profile's Levels or tolerance, a Point, an upgrade
//! gap or a Tracker's numbers queues one search per Title it can judge anew (#2792).

use std::sync::Arc;

use bowerbird_core::id::{IndexerId, ProfileId};
use bowerbird_core::{ConfigKind, Kind, OperationError, Profile, Scoring};
use bowerbird_engine::{Engine, Tuned};
use bowerbird_indexers::{Indexers, Tracker};
use bowerbird_settings::config::{ItemNote, Joint, JointCheck, JointSave, SaveNote};
use serde_json::{Map, Value};

pub(crate) fn joint_check(engine: Engine, indexers: Arc<Indexers>) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let (engine, indexers) = (engine.clone(), Arc::clone(&indexers));
        Box::pin(async move {
            let mut joint = Joint::default();
            let mut tuned = Tuned {
                kinds: kinds_tuned(&save.before, &save.after),
                ..Tuned::default()
            };
            for change in &save.changes {
                if change.kind == Tracker::KEY {
                    let id = IndexerId::from(change.id.clone());
                    let after =
                        (change.item.clone()).and_then(|item| serde_json::from_value(item).ok());
                    for &kind in Kind::ALL {
                        let points =
                            |tracker: Option<&Tracker>| tracker.map_or(0, |t| t.points(kind));
                        if points(indexers.get(&id).as_ref()) != points(after.as_ref())
                            && !tuned.kinds.contains(&kind)
                        {
                            tuned.kinds.push(kind);
                        }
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
                tuned.profiles.insert(id.clone());
                let ruled_out = engine.ruled_out_by_edit(&id, &edited).await?;
                if ruled_out > 0 {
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
            if tuned.profiles.is_empty() && tuned.kinds.is_empty() {
                return Ok(joint);
            }
            let titles = engine.tuned_titles(tuned).await?;
            let searching = engine.searching_titles(titles).await?;
            joint.searches = u32::try_from(searching.len()).unwrap_or(u32::MAX);
            let by = save.caller.to_string();
            joint.then.push(Box::pin(async move {
                if let Err(error) = engine.queue_searches(searching, &by).await {
                    tracing::error!(%error, "queuing a tuning save's searches");
                }
            }));
            Ok::<_, OperationError>(joint)
        })
    })
}

/// The Kinds a Point or an upgrade threshold changed for: every Kind for a Point, one scale for
/// every Profile.
fn kinds_tuned(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<Kind> {
    let (before, after) = (Value::Object(before.clone()), Value::Object(after.clone()));
    let changed = |pointer: &str| before.pointer(pointer) != after.pointer(pointer);
    let gaps = [
        (Kind::Film, "films_upgrade_threshold"),
        (Kind::Show, "shows_upgrade_threshold"),
    ];
    let known = serde_json::to_value(Scoring::default()).unwrap_or_default();
    let point_changed = (known.as_object().into_iter().flat_map(Map::keys))
        .filter(|key| gaps.iter().all(|(_, gap)| gap != key))
        .any(|key| changed(&format!("/scoring/{key}")));
    (gaps.into_iter())
        .filter(|(_, gap)| point_changed || changed(&format!("/scoring/{gap}")))
        .map(|(kind, _)| kind)
        .collect()
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{ProfileId, TitleId, UserId};
    use bowerbird_core::{CallContext, Caller, EventBus, ExternalIds, Kind, PartState, Scope};
    use bowerbird_wants::want::{self, NewWant};
    use serde_json::{Value, json};

    async fn call(app: &crate::App, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let answer = app.registry.call(context, name, input).await;
        answer.expect("operation answers")
    }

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
                // An id of its own keeps its Want matched (#2904).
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

    /// The `title.search` Tasks waiting, by Title.
    async fn searches(app: &crate::App) -> Vec<String> {
        let listed = call(app, "task_list", json!({})).await;
        let items = listed["items"].as_array().expect("items").iter();
        let searching = items.filter(|task| task["change"]["kind"] == "title.search");
        let mut names: Vec<String> = searching
            .map(|task| task["name"].as_str().expect("name").to_owned())
            .collect();
        names.sort();
        names
    }

    fn tracker(film_points: i64) -> Value {
        let access = json!({"username": "tracker.ok.username", "password": "tracker.ok.password"});
        json!({"kind": "tracker", "id": "ok", "item": {"adapter": "tracker_three",
            "site": {"url": "http://127.0.0.1:1/"}, "username": access["username"], "password": access["password"],
            "searching": {"film_points": film_points}}})
    }

    /// A Library of films with a Tracker on a closed port: Amber Field and Birch Lane under
    /// `mine`, Cedar Point under it Locked, and Other Film under `hd`, all missing. No Task
    /// runs: the engine is not started.
    async fn films(dir: &std::path::Path) -> crate::App {
        let app = crate::app_in(dir);
        let films = dir.join("films");
        std::fs::create_dir_all(&films).expect("films folder");
        let library = json!({"kind": "library", "id": "library", "item": {
            "media_paths": [{"id": "films", "path": films, "placement": [{"kind": "film"}]}],
            "default_for_films": "films", "default_for_shows": "films"}});
        let secrets = json!({"tracker.ok.username": "x", "tracker.ok.password": "x"});
        let setup = json!({"config": [library, tracker(0), mine(&["1080p"])], "secrets": secrets});
        let saved = call(&app, "settings_save", setup).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        film(&app, "Amber Field", "mine").await;
        film(&app, "Birch Lane", "mine").await;
        let locked = film(&app, "Cedar Point", "mine").await;
        call(
            &app,
            "title_set",
            json!({"title_id": locked, "locked": true}),
        )
        .await;
        film(&app, "Other Film", "hd").await;
        app
    }

    /// #2792: a save that changes one Profile's Levels says, planned and saved, one search per
    /// unlocked Title under it, and queues each once; another Profile's Title and a Locked one
    /// get none, and a second save while they wait queues no second. Mutations: `tuned_titles`
    /// taking every Profile's Titles: Other Film is queued; `searching_titles` without its
    /// waiting check: the second save counts 2.
    #[tokio::test]
    async fn a_profile_save_queues_one_search_per_unlocked_title_under_it_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = films(dir.path()).await;

        let edit = json!({"config": [mine(&["2160p", "1080p"])], "plan": true});
        let planned = call(&app, "settings_save", edit).await;
        assert_eq!(planned["searches"], 2, "{planned}");
        assert_eq!(
            searches(&app).await,
            Vec::<String>::new(),
            "a plan queues nothing"
        );

        let saved = call(
            &app,
            "settings_save",
            json!({"config": [mine(&["2160p", "1080p"])]}),
        )
        .await;
        assert_eq!(saved["searches"], 2, "{saved}");
        assert_eq!(searches(&app).await, ["Amber Field", "Birch Lane"]);

        let again = call(&app, "settings_save", json!({"config": [mine(&["2160p"])]})).await;
        assert_eq!(again["searches"], Value::Null, "{again}");
        assert_eq!(searches(&app).await, ["Amber Field", "Birch Lane"]);
    }

    /// #2792: a film's upgrade threshold or a Tracker's film points, planned or saved, counts one
    /// search for every unlocked film under any Profile. Mutations: `kinds_tuned` answering no
    /// Kind: the plan counts none; the Tracker's points left out: the save counts none.
    #[tokio::test]
    async fn a_number_for_films_searches_every_unlocked_film() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = films(dir.path()).await;

        let raised = json!({"values": {"scoring.films_upgrade_threshold": 300}, "plan": true});
        let planned = call(&app, "settings_save", raised).await;
        assert_eq!(
            (&planned["errors"], &planned["searches"]),
            (&json!([]), &json!(3)),
            "{planned}"
        );

        let saved = call(&app, "settings_save", json!({"config": [tracker(50)]})).await;
        assert_eq!(saved["searches"], 3, "{saved}");
        assert_eq!(
            searches(&app).await,
            ["Amber Field", "Birch Lane", "Other Film"]
        );
    }
}
