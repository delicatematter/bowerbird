//! Tag rule sets past Config itself: the built-in one, the stored copy matches and refreshes
//! read, and what a save changes on the Titles there are.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;

use bowerbird_core::config::KindReceiver;
use bowerbird_core::id::TagRuleSetId;
use bowerbird_core::store::Store;
use bowerbird_core::{ConfigKind, EventBus, Library, TagRuleSet, Title};
use bowerbird_engine::Engine;
use bowerbird_library::{LibraryConfig, TitleMediaPaths, media_path_choice};
use bowerbird_settings::config::{
    Config, Joint, JointCheck, JointSave, MediaPathShift, SaveFieldError, TagChange,
    rewrite_before_load, write_before_load,
};
use bowerbird_wants::{tag, want};

/// Writes the built-in set as this build ships it, before Config loads it. Only its `enabled`
/// is a person's, and stays.
pub(crate) fn place_built_in(config_dir: &Path) -> anyhow::Result<()> {
    let shipped = serde_json::to_value(TagRuleSet::built_in())?;
    let read = Cell::new(false);
    rewrite_before_load::<TagRuleSet>(config_dir, TagRuleSet::BUILT_IN, |item| {
        read.set(true);
        let mut placed = shipped.clone();
        if let Some(enabled) = item.get("enabled").filter(|enabled| enabled.is_boolean()) {
            placed["enabled"] = enabled.clone();
        }
        (placed != *item).then_some(placed)
    })?;
    if !read.get() {
        write_before_load::<TagRuleSet>(config_dir, TagRuleSet::BUILT_IN, &shipped)?;
    }
    Ok(())
}

/// Claims the kind and keeps the store's copy of its items the same as Config's.
pub(crate) fn claim(
    config: &mut Config,
    store: &Store,
) -> anyhow::Result<KindReceiver<TagRuleSet>> {
    let sets = config.kind::<TagRuleSet>()?;
    let loaded = sets.borrow().clone();
    store.call_at_start(|connection| tag::replace_rule_sets(connection, &loaded))?;
    config.save_with::<TagRuleSet>(|connection, id, item| {
        let set: TagRuleSet = serde_json::from_value(item.clone())?;
        tag::write_rule_set(connection, &TagRuleSetId::new(id.as_str()), &set)
    });
    config.delete_with::<TagRuleSet>(|connection, id, _| {
        tag::delete_rule_set(connection, &TagRuleSetId::new(id.as_str()))
    });
    config.refuse_delete_in_use::<TagRuleSet>(|_, id| {
        Ok((id.as_str() == TagRuleSet::BUILT_IN)
            .then(|| "the built-in set stays: `enabled: false` turns it off".to_owned()))
    });
    Ok(sets)
}

pub(crate) fn joint_check(
    sets: KindReceiver<TagRuleSet>,
    store: Store,
    bus: EventBus,
    library_config: LibraryConfig,
    engine: Engine,
) -> JointCheck {
    std::sync::Arc::new(move |save: JointSave| {
        let current = sets.borrow().clone();
        let (store, bus, engine) = (store.clone(), bus.clone(), engine.clone());
        let library = library_config.library();
        Box::pin(async move {
            let mut joint = Joint::default();
            let mut after: BTreeMap<TagRuleSetId, TagRuleSet> = (*current).clone();
            for change in (save.changes.iter()).filter(|change| change.kind == TagRuleSet::KEY) {
                let id = TagRuleSetId::from(change.id.clone());
                let Some(item) = &change.item else {
                    after.remove(&id);
                    continue;
                };
                // Its own check refuses one that does not parse.
                let Ok(set) = serde_json::from_value::<TagRuleSet>(item.clone()) else {
                    return Ok(joint);
                };
                if id.as_str() == TagRuleSet::BUILT_IN
                    && (TagRuleSet {
                        enabled: true,
                        ..set.clone()
                    }) != TagRuleSet::built_in()
                {
                    joint.refused.push(SaveFieldError::new(
                        Some(change.kind.clone()),
                        Some(change.id.clone()),
                        "rules",
                        "the built-in set as it is: only `enabled` can change",
                    ));
                }
                after.insert(id, set);
            }
            if save.move_titles && !save.retag {
                let (field, takes) = ("move_titles", "only with `retag`");
                joint
                    .refused
                    .push(SaveFieldError::new(None, None, field, takes));
            }
            let changes = !tag::same_rules(&current, &after);
            if !(changes || save.retag) || save.refused || !joint.refused.is_empty() {
                return Ok(joint);
            }
            let mut moves = Vec::new();
            if save.plan || save.retag {
                let (changed, without_facts) = store
                    .read(move |connection| {
                        let plan = tag::plan_retag(connection, &after)?;
                        let ids: Vec<_> = plan.changed.iter().map(|(title, _)| &title.id).collect();
                        let mut placed = want::media_paths_of_titles(connection, &ids)?;
                        let changed: Vec<TagChange> = (plan.changed.into_iter())
                            .map(|(before, after)| {
                                let at = placed.remove(&before.id).unwrap_or_default();
                                let media_path = (library.as_ref())
                                    .map(|library| shift(library, &before, &after, &at))
                                    .unwrap_or_default();
                                TagChange {
                                    title_id: after.id,
                                    kind: after.kind,
                                    name: after.name,
                                    year: after.year,
                                    before: before.tags,
                                    after: after.tags,
                                    media_path,
                                }
                            })
                            .collect();
                        Ok((changed, plan.without_facts))
                    })
                    .await?;
                joint.tag_changes = changed;
                joint.without_facts = u32::try_from(without_facts).unwrap_or(u32::MAX);
            }
            if save.move_titles {
                moves = (joint.tag_changes.iter())
                    .filter(|change| change.media_path.has_files)
                    .filter(|change| change.media_path.from != change.media_path.to)
                    .filter_map(|change| {
                        Some((change.title_id.clone(), change.media_path.to.clone()?))
                    })
                    .collect();
                let refused = engine
                    .move_titles(&moves, save.caller.to_string(), true)
                    .await?;
                for change in &mut joint.tag_changes {
                    change.media_path.refused = refused.get(&change.title_id).cloned();
                }
                moves.retain(|(title_id, _)| !refused.contains_key(title_id));
            }
            if save.plan {
                return Ok(joint);
            }
            let by = save.caller.to_string();
            let retag = save.retag;
            joint.then.push(Box::pin(async move {
                let retagged_by = by.clone();
                let done = store
                    .call(move |connection| {
                        let transaction = connection.transaction()?;
                        let logged = if retag {
                            tag::retag(&transaction, &retagged_by)?
                        } else {
                            tag::hold(&transaction)?;
                            Vec::new()
                        };
                        transaction.commit()?;
                        Ok(logged)
                    })
                    .await;
                match done {
                    Ok(logged) => logged.into_iter().for_each(|event| bus.publish(event)),
                    Err(error) => {
                        tracing::error!(%error, "giving the Titles the saved Tag rules");
                        return;
                    }
                }
                match engine.move_titles(&moves, by, false).await {
                    Ok(refused) => {
                        for (title_id, why) in refused {
                            tracing::warn!(%title_id, %why, "a move by Tag rules was not queued");
                        }
                    }
                    Err(error) => tracing::error!(%error, "queuing the moves by Tag rules"),
                }
            }));
            Ok(joint)
        })
    })
}

/// Where a Title's files are, or its next would go, and where its new Tags send them. Files a
/// scan found anywhere stay when only their Kind's default takes the new Tags, unless the old
/// Tags had put them where they are.
fn shift(library: &Library, before: &Title, after: &Title, at: &TitleMediaPaths) -> MediaPathShift {
    let Some(current) = &at.current else {
        let chosen = |title| {
            media_path_choice::choose(library, title, at).map(|choice| choice.media_path_id)
        };
        return MediaPathShift {
            from: chosen(before),
            to: chosen(after),
            ..MediaPathShift::default()
        };
    };
    let lands = |title| {
        (media_path_choice::by_rules(library, title).lands).map(|lands| lands.media_path_id)
    };
    let (was, new) = (lands(before), lands(after));
    let suggested = media_path_choice::suggested(library, after, Some(current));
    let sent = was != new && (was.as_ref() == Some(current) || suggested == new);
    // One whose files are where a person picked stays.
    let to = new.filter(|_| sent && at.current != at.picked);
    MediaPathShift {
        from: Some(current.clone()),
        to: to.or_else(|| Some(current.clone())),
        has_files: true,
        refused: None,
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{MediaPathId, ProfileId, TitleId};
    use bowerbird_core::plugin::{PartMetadata, TitleFacts, TitleMetadata};
    use bowerbird_core::{ExternalIds, Kind, LibraryPath, Scope, Tag, date};
    use bowerbird_library::media_file::{self, NewMediaFile};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{DOWNLOADS, call};

    /// A matched show of these genres, with no files.
    async fn show(
        app: &crate::App,
        name: &'static str,
        tmdb_id: u64,
        genre: &'static str,
    ) -> TitleId {
        let metadata = TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata {
                season: Some(1),
                number: Some(1),
                ..PartMetadata::default()
            }],
            facts: TitleFacts {
                genres: vec![genre.into()],
                ..TitleFacts::default()
            },
            ..TitleMetadata::new(Kind::Show, name, Some(2010))
        };
        (app.store)
            .call(move |c| {
                let bus = EventBus::default();
                let new = want::NewWant {
                    kind: Kind::Show,
                    name: name.into(),
                    year: Some(2010),
                    ids: metadata.ids.clone(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("any"),
                };
                let id = want::add(c, &bus, new, "local")?.id;
                let (today, now) = (date::today(), date::now_seconds());
                let adopts = want::adopts_nothing();
                want::match_title(c, &bus, &id, &metadata, None, &today, now, &adopts, None)
            })
            .await
            .expect("a matched show")
            .title
            .id
    }

    fn save(id: &str, item: Value) -> Value {
        json!({"config": [{"kind": TagRuleSet::KEY, "id": id, "item": item}]})
    }

    fn refused(answer: &Value) -> Vec<&str> {
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| error["field"].as_str().expect("field"))
            .collect()
    }

    async fn tags(app: &crate::App, id: &TitleId) -> Vec<String> {
        let id = id.clone();
        let title = app.store.read(move |c| want::title(c, &id)).await;
        let tags = title.expect("the show").tags;
        tags.iter().map(ToString::to_string).collect()
    }

    fn entry(dir: &Path, id: &str, tags: Value) -> Value {
        let path = dir.join(id);
        std::fs::create_dir_all(&path).expect("folder");
        json!({"id": id, "path": path, "download_folder": DOWNLOADS, "films": true, "shows": true, "tags": tags})
    }

    /// A plan lists what would change and writes nothing. A save alone is for new Titles, and
    /// one with `retag` for all, with nothing else to save too.
    #[tokio::test]
    async fn a_save_of_tag_rules_changes_the_titles_there_are_only_when_asked() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_in(dir.path());
        let media_paths = json!([
            entry(dir.path(), "manga", json!([["manga"]])),
            entry(dir.path(), "rest", json!([]))
        ]);
        let library = json!({"config": [{"kind": "library", "id": "library", "item": {"media_paths": media_paths}}]});
        let saved = call(&app, "settings_save", library).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let anime = show(&app, "Ember Blade", 1, "Anime").await;
        show(&app, "Quiet Harbor", 2, "Drama").await;
        let before = tags(&app, &anime).await;
        assert_eq!(before, ["2010s", "animation", "anime", "show"]);
        let ruled = ["2010s", "anime", "manga", "show"];

        let is_anime = json!({"fact": "tag", "test": "is", "values": ["anime"]});
        let rule = json!({"name": "Manga", "conditions": [is_anime], "add": ["manga"], "remove": ["animation"]});
        let mut input = save("mine", json!({"name": "My rules", "rules": [rule]}));
        input["plan"] = json!(true);
        let plan = call(&app, "settings_save", input.clone()).await;
        assert_eq!(plan["errors"], json!([]), "{plan}");
        let row = json!([{
            "title_id": anime, "kind": "show", "name": "Ember Blade", "year": 2010,
            "before": before, "after": ruled,
            "media_path": {"from": "rest", "to": "manga", "has_files": false},
        }]);
        assert_eq!(plan["tag_changes"], row);
        assert_eq!(tags(&app, &anime).await, before, "a plan");

        input["plan"] = json!(false);
        let saved = call(&app, "settings_save", input).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let metadata_again = show(&app, "Iron Lotus", 3, "Anime").await;
        assert_eq!(tags(&app, &metadata_again).await, ruled, "a new Title");
        assert_eq!(tags(&app, &anime).await, before, "one there was");

        let older = call(&app, "settings_save", json!({"plan": true, "retag": true})).await;
        assert_eq!(
            older["tag_changes"], row,
            "those with Tags from older rules"
        );
        let saved = call(&app, "settings_save", json!({"retag": true})).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        assert_eq!(tags(&app, &anime).await, ruled);
        let older = call(&app, "settings_save", json!({"plan": true, "retag": true})).await;
        assert_eq!(older.get("tag_changes"), None, "{older}");

        let answer = call(&app, "settings_save", json!({"move_titles": true})).await;
        assert_eq!(refused(&answer), ["move_titles"], "{answer}");
    }

    /// Files move only when the save asks, one Task each.
    #[tokio::test]
    async fn a_save_of_tag_rules_moves_files_only_when_asked() {
        for moves in [false, true] {
            let dir = tempfile::tempdir().expect("temp dir");
            let app = crate::app_in(dir.path());
            let media_paths = json!([
                entry(dir.path(), "manga", json!([["manga"]])),
                entry(dir.path(), "rest", json!([]))
            ]);
            let library = json!({"config": [{"kind": "library", "id": "library", "item": {"media_paths": media_paths}}]});
            call(&app, "settings_save", library).await;
            let anime = show(&app, "Ember Blade", 1, "Anime").await;
            let path = "Ember Blade/Ember Blade - S01E01.mkv";
            let file = dir.path().join("rest").join(path);
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("folder");
            std::fs::write(&file, b"an episode").expect("file");
            let id = anime.clone();
            let held = move |c: &mut rusqlite::Connection| {
                let part = want::parts(c, &id)?.remove(0);
                let (rest, path) = (MediaPathId::new("rest"), LibraryPath::new(path));
                media_file::record(c, &NewMediaFile::new(part.id, rest, path, 10))
            };
            app.store.call(held).await.expect("held");

            let rule = json!({"name": "Manga", "add": ["manga"]});
            let mut input = save("mine", json!({"name": "My rules", "rules": [rule]}));
            input["retag"] = json!(true);
            input["move_titles"] = json!(moves);
            let saved = call(&app, "settings_save", input).await;
            assert_eq!(saved["errors"], json!([]), "{saved}");
            let row = json!({"from": "rest", "to": "manga", "has_files": true});
            assert_eq!(saved["tag_changes"][0]["media_path"], row, "{saved}");
            let tasks = call(&app, "task_list", json!({})).await;
            let queued = tasks["items"].as_array().map(Vec::len);
            assert_eq!(queued, Some(usize::from(moves)), "{tasks}");
        }
    }

    #[test]
    fn new_tags_send_files_where_the_tags_put_them() {
        let library: Library = serde_json::from_value(json!({"media_paths": [
            {"id": "kids", "path": "/kids", "films": true, "shows": true, "tags": [["kids"]]},
            {"id": "docs", "path": "/docs", "films": true, "shows": true, "tags": [["documentary"]]},
            {"id": "rest", "path": "/rest", "films": true, "shows": true},
        ]}))
        .expect("a Library");
        let titled = |tags: &[&str]| Title {
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            ..Title::new(Kind::Film, "Paper Lanterns", Some(2010))
        };
        for (case, before, after, current, picked, to) in [
            ("a Tag gained", &[][..], &["kids"][..], "rest", None, "kids"),
            ("a Tag lost", &["kids"], &[], "kids", None, "rest"),
            (
                "a Tag lost, found elsewhere",
                &["kids"],
                &[],
                "docs",
                None,
                "docs",
            ),
            (
                "a Tag gained, found elsewhere",
                &[],
                &["kids"],
                "docs",
                None,
                "kids",
            ),
            (
                "not by this change",
                &["kids"],
                &["kids", "x"],
                "rest",
                None,
                "rest",
            ),
            ("there already", &[], &["kids"], "kids", None, "kids"),
            (
                "where a person picked",
                &[],
                &["kids"],
                "rest",
                Some("rest"),
                "rest",
            ),
        ] {
            let at = TitleMediaPaths {
                current: Some(MediaPathId::new(current)),
                picked: picked.map(MediaPathId::new),
            };
            let shift = shift(&library, &titled(before), &titled(after), &at);
            assert_eq!(shift.to, Some(MediaPathId::new(to)), "{case}");
        }
    }

    /// Each start writes the rules of its build and keeps the switch.
    #[tokio::test]
    async fn the_built_in_set_is_this_builds_and_only_its_switch_is_saved() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_in(dir.path());
        let shipped = serde_json::to_value(TagRuleSet::built_in()).expect("a set");
        let off = {
            let mut off = shipped.clone();
            off["enabled"] = json!(false);
            off
        };
        for (case, field, value, refuses) in [
            ("a rule", "rules", json!([]), &["rules"][..]),
            ("the name", "name", json!("Mine"), &["rules"]),
            ("the order", "priority", json!(7), &["rules"]),
            ("off", "enabled", json!(false), &[]),
        ] {
            let mut edited = shipped.clone();
            edited[field] = value;
            let answer = call(&app, "settings_save", save(TagRuleSet::BUILT_IN, edited)).await;
            assert_eq!(refused(&answer), refuses, "{case}: {answer}");
        }
        let delete = save(TagRuleSet::BUILT_IN, Value::Null);
        let answer = call(&app, "settings_save", delete).await;
        let errors = answer["errors"].as_array().map(Vec::len);
        assert_eq!(errors, Some(1), "{answer}");
        let untagged = show(&app, "Ember Blade", 1, "Anime").await;
        assert_eq!(tags(&app, &untagged).await, [""; 0], "off, it gives no Tag");

        let read = |dir: &Path| {
            let mut placed = None;
            rewrite_before_load::<TagRuleSet>(dir, TagRuleSet::BUILT_IN, |item| {
                placed = Some(item.clone());
                None
            })
            .expect("read");
            placed
        };
        let other = tempfile::tempdir().expect("temp dir");
        place_built_in(other.path()).expect("placed");
        assert_eq!(read(other.path()), Some(shipped), "a new install");
        let older = json!({"name": "Old", "enabled": false, "gone": 1, "rules": []});
        write_before_load::<TagRuleSet>(other.path(), TagRuleSet::BUILT_IN, &older)
            .expect("an older build's");
        place_built_in(other.path()).expect("placed");
        assert_eq!(read(other.path()), Some(off), "a newer build");
    }
}
