//! The one-time rewrite of a `library.yaml` written before placement rules: each Media path's
//! `holds` and the Library's `default_media_path` become an ordered list of Media paths with
//! rules that choose as they did (#952's "Old state").

use bowerbird_core::Tag;
use serde_json::{Map, Value, json};

/// The item in the new shape, or `None` when it has neither old key: a second run changes
/// nothing. A Title carries `film` or `show` and no two Media paths held one Tag, so every
/// Title goes where it did, but for one case: a default holding a narrower Tag while another
/// Media path holds `film` or `show`. A Title with that Tag and Kind went to the default and
/// now goes to the broad one, which comes first.
pub fn rewrite(item: &Value) -> Option<Value> {
    let Value::Object(item) = item else {
        return None;
    };
    let old_map = item.get("media_paths").and_then(Value::as_object);
    let holds_any =
        old_map.is_some_and(|paths| paths.values().any(|path| path.get("holds").is_some()));
    if !holds_any && !item.contains_key("default_media_path") {
        return None;
    }
    let mut item = item.clone();
    let default = item
        .remove("default_media_path")
        .and_then(|id| id.as_str().map(str::to_owned));
    let Some(old_map) = old_map else {
        return Some(Value::Object(item));
    };
    let holds = |path: &Value| path.get("holds").and_then(Value::as_str).and_then(Tag::new);
    let broad_held: Vec<Tag> = old_map
        .values()
        .filter_map(holds)
        .filter(Tag::is_broad)
        .collect();
    // Narrower Tags first, then `film` and `show`, then nothing; by id within each, the
    // default last.
    let group = |id: &str, path: &Value| -> u8 {
        if Some(id) == default.as_deref() {
            return 3;
        }
        match holds(path) {
            Some(tag) if !tag.is_broad() => 0,
            Some(_) => 1,
            None => 2,
        }
    };
    let mut ids: Vec<&String> = old_map.keys().collect();
    ids.sort_by_key(|id| (group(id, &old_map[id.as_str()]), id.as_str()));
    let media_paths = ids
        .into_iter()
        .map(|id| {
            let old = &old_map[id.as_str()];
            let mut placement: Vec<Value> = match holds(old) {
                Some(tag) if tag.is_broad() => vec![json!({"kind": tag.as_str()})],
                Some(tag) => vec![
                    json!({"kind": "film", "tags": [tag.as_str()]}),
                    json!({"kind": "show", "tags": [tag.as_str()]}),
                ],
                None => Vec::new(),
            };
            if Some(id.as_str()) == default.as_deref() {
                for broad in Tag::broad() {
                    if !broad_held.contains(&broad) {
                        placement.push(json!({"kind": broad.as_str()}));
                    }
                }
            }
            let mut path = Map::new();
            path.insert("id".into(), Value::String(id.clone()));
            if let Value::Object(fields) = old {
                for (key, value) in fields {
                    if key != "holds" {
                        path.insert(key.clone(), value.clone());
                    }
                }
            }
            path.insert("placement".into(), Value::Array(placement));
            Value::Object(path)
        })
        .collect();
    item.insert("media_paths".into(), Value::Array(media_paths));
    Some(Value::Object(item))
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{MediaPathId, TitleId};
    use bowerbird_core::{Kind, Library, Title};

    use super::*;
    use crate::media_path_choice::{TitleMediaPaths, choose};

    fn title(kind: Kind, tags: &[&str]) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: "Inside".into(),
            year: Some(2021),
            ids: Default::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            locked: false,
            removed: false,
            needs_pick: false,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
            language_names: Vec::new(),
        }
    }

    fn chosen(library: &Library, kind: Kind, tags: &[&str]) -> Option<String> {
        choose(library, &title(kind, tags), &TitleMediaPaths::default())
            .map(|choice| choice.media_path_id.as_str().to_owned())
    }

    /// As the start reads it: placement rules first, then #1213's `max_gone`.
    fn library(item: &Value) -> Library {
        let placed = rewrite(item).expect("rewritten");
        let item = bowerbird_core::library::rewrite_max_gone_percent(&placed).unwrap_or(placed);
        serde_json::from_value(item).expect("a Library")
    }

    /// A Library with three Media paths, as `kept_state` holds it.
    #[test]
    fn library_places_as_before() {
        let old = json!({
            "default_media_path": "movies",
            "media_paths": {
                "movies": {"path": "/library/movies", "holds": "film"},
                "series": {"path": "/library/series", "holds": "show", "storage": {"filesystem": "zfs"}},
                "standup": {"path": "/library/standup", "holds": "standup"},
            },
            "max_gone_percent": 20,
        });
        let new = rewrite(&old).expect("rewritten");
        assert_eq!(
            new,
            json!({
                "media_paths": [
                    {"id": "standup", "path": "/library/standup", "placement": [
                        {"kind": "film", "tags": ["standup"]},
                        {"kind": "show", "tags": ["standup"]},
                    ]},
                    {"id": "series", "path": "/library/series", "storage": {"filesystem": "zfs"},
                     "placement": [{"kind": "show"}]},
                    {"id": "movies", "path": "/library/movies", "placement": [{"kind": "film"}]},
                ],
                "max_gone_percent": 20,
            })
        );
        assert_eq!(rewrite(&new), None, "a second run changes nothing");
        let library = library(&old);
        assert_eq!(
            chosen(&library, Kind::Film, &["film", "standup", "comedy"]).as_deref(),
            Some("standup")
        );
        assert_eq!(
            chosen(&library, Kind::Film, &["film", "drama"]).as_deref(),
            Some("movies")
        );
        assert_eq!(
            chosen(&library, Kind::Show, &["show", "drama"]).as_deref(),
            Some("series")
        );
        assert_eq!(
            chosen(&library, Kind::Show, &["show", "standup"]).as_deref(),
            Some("standup")
        );
    }

    /// The default takes every Kind no Media path held, so a show still lands somewhere.
    #[test]
    fn a_default_holding_nothing_takes_the_kinds_no_media_path_held() {
        let old = json!({
            "default_media_path": "misc",
            "media_paths": {
                "misc": {"path": "/misc"},
                "movies": {"path": "/movies", "holds": "film"},
                "kept": {"path": "/kept"},
                "anime": {"path": "/anime", "holds": "anime"},
            },
        });
        let new = rewrite(&old).expect("rewritten");
        let order: Vec<&str> = new["media_paths"]
            .as_array()
            .expect("a list")
            .iter()
            .filter_map(|path| path["id"].as_str())
            .collect();
        assert_eq!(order, ["anime", "movies", "kept", "misc"]);
        assert_eq!(
            new["media_paths"][3]["placement"],
            json!([{"kind": "show"}])
        );
        assert_eq!(new["media_paths"][2]["placement"], json!([]));
        let library = library(&old);
        assert_eq!(
            chosen(&library, Kind::Show, &["show"]).as_deref(),
            Some("misc")
        );
        assert_eq!(
            chosen(&library, Kind::Show, &["show", "anime"]).as_deref(),
            Some("anime")
        );
        assert_eq!(
            chosen(&library, Kind::Film, &["film"]).as_deref(),
            Some("movies")
        );
    }

    /// Inexact: a default holding a narrower Tag now comes after every other path. A stand-up
    /// film went to the default `standup`, ahead of `movies` holding `film`; now `movies` wins.
    /// Likewise a Title tagged both `comedy` (the default) and `standup` went to `comedy` and
    /// now goes to `standup`.
    #[test]
    fn a_default_holding_a_narrower_tag_comes_after_a_broad_one() {
        let old = json!({
            "default_media_path": "standup",
            "media_paths": {
                "movies": {"path": "/movies", "holds": "film"},
                "standup": {"path": "/standup", "holds": "standup"},
            },
        });
        let library = library(&old);
        let order: Vec<&str> = library.media_path_ids().map(MediaPathId::as_str).collect();
        assert_eq!(order, ["movies", "standup"]);
        assert_eq!(
            chosen(&library, Kind::Film, &["film", "standup"]).as_deref(),
            Some("movies")
        );
        assert_eq!(
            chosen(&library, Kind::Show, &["show", "standup"]).as_deref(),
            Some("standup")
        );
        assert_eq!(
            chosen(&library, Kind::Show, &["show"]).as_deref(),
            Some("standup")
        );
    }

    #[test]
    fn a_library_in_the_new_shape_is_left_alone() {
        let new = json!({"media_paths": [{"id": "media", "path": "/media"}]});
        assert_eq!(rewrite(&new), None);
    }
}
