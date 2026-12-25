//! A save of an item as someone read it, onto the item as it is now: two pages open on one
//! item each keep what they changed, and neither undoes the other's change unseen.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

pub(crate) const CHANGED_SINCE: &str = "changed elsewhere since you opened it: open it again";

/// `now` with what differs between `was` and `item`; or the dotted path of each part both
/// changed, each its own way. A list whose entries all have an `id`, as `media_paths`, is
/// merged entry by entry; any other value is one part.
pub(crate) fn merge(was: &Value, item: &Value, now: &Value) -> Result<Value, Vec<String>> {
    let mut clashes = Vec::new();
    let merged = part("", Some(was), Some(item), Some(now), &mut clashes);
    if clashes.is_empty() {
        Ok(merged.unwrap_or_default())
    } else {
        Err(clashes)
    }
}

/// `None` is a key or an entry that is not there.
fn part(
    path: &str,
    was: Option<&Value>,
    item: Option<&Value>,
    now: Option<&Value>,
    clashes: &mut Vec<String>,
) -> Option<Value> {
    if item == was {
        return now.cloned();
    }
    if now == was || now == item {
        return item.cloned();
    }
    let maps = |value: Option<&'_ Value>| value.and_then(Value::as_object).cloned();
    if let (Some(was), Some(item), Some(now)) = (maps(was), maps(item), maps(now)) {
        let keys: BTreeSet<&String> = item.keys().chain(now.keys()).collect();
        let merged = keys.into_iter().filter_map(|key| {
            let path = under(path, key);
            let value = part(&path, was.get(key), item.get(key), now.get(key), clashes)?;
            Some((key.clone(), value))
        });
        return Some(Value::Object(merged.collect::<Map<_, _>>()));
    }
    if let (Some(was), Some(item), Some(now)) = (by_id(was), by_id(item), by_id(now)) {
        let moved = |list: &Entries| list.common(&was) != was.common(list);
        let (first, second) = if moved(&item) {
            if moved(&now) && item.common(&now) != now.common(&item) {
                clashes.push(path.to_owned());
            }
            (&item, &now)
        } else {
            (&now, &item)
        };
        let merged = with_added(first, second).into_iter().filter_map(|id| {
            let path = under(path, id);
            part(&path, was.get(id), item.get(id), now.get(id), clashes)
        });
        return Some(Value::Array(merged.collect()));
    }
    clashes.push(path.to_owned());
    now.cloned()
}

/// The ids of `first`, and each of `second`'s alone right above the entry it stands above there: a
/// Media path added above the last one leaves that one last.
fn with_added<'a>(first: &Entries<'a>, second: &Entries<'a>) -> Vec<&'a str> {
    let mut ids: Vec<&str> = first.ids().collect();
    let mut below = None;
    for (id, _) in second.0.iter().rev() {
        if first.get(id).is_none() {
            let at = (ids.iter().position(|other| Some(other) == below)).unwrap_or(ids.len());
            ids.insert(at, id);
        }
        below = Some(id);
    }
    ids
}

fn under(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// A list's entries by their `id`, in its order.
struct Entries<'a>(Vec<(&'a str, &'a Value)>);

impl<'a> Entries<'a> {
    fn ids(&self) -> impl Iterator<Item = &'a str> {
        self.0.iter().map(|(id, _)| *id)
    }

    fn get(&self, id: &str) -> Option<&'a Value> {
        (self.0.iter()).find_map(|(other, entry)| (*other == id).then_some(*entry))
    }

    /// Its ids `other` has too.
    fn common(&self, other: &Self) -> Vec<&'a str> {
        (self.ids()).filter(|id| other.get(id).is_some()).collect()
    }
}

/// `None` unless every entry has an `id` of its own.
fn by_id(value: Option<&Value>) -> Option<Entries<'_>> {
    let entries: Vec<(&str, &Value)> = (value?.as_array()?.iter())
        .map(|entry| Some((entry.get("id")?.as_str()?, entry)))
        .collect::<Option<_>>()?;
    let ids: BTreeSet<&str> = entries.iter().map(|(id, _)| *id).collect();
    (ids.len() == entries.len()).then_some(Entries(entries))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn path(id: &str, folder: &str) -> Value {
        json!({"id": id, "path": folder})
    }

    fn library(media_paths: &[Value]) -> Value {
        json!({"media_paths": media_paths, "watched": true})
    }

    /// `[films, shows, kids]`, each in its own folder.
    fn three() -> [Value; 3] {
        ["films", "shows", "kids"].map(|id| path(id, &format!("/{id}")))
    }

    #[test]
    fn two_media_paths_edited_apart_are_both_kept() {
        let [films, shows, kids] = three();
        let was = library(&[films.clone(), shows.clone(), kids.clone()]);
        let item = library(&[path("films", "/a"), shows.clone(), kids.clone()]);
        let now = library(&[films, path("shows", "/b"), kids.clone()]);
        let both = library(&[path("films", "/a"), path("shows", "/b"), kids]);
        assert_eq!(merge(&was, &item, &now), Ok(both));
    }

    #[test]
    fn an_added_a_removed_and_a_moved_media_path_keep_the_others_change() {
        let [films, shows, kids] = three();
        let was = library(&[films.clone(), shows.clone(), kids.clone()]);
        let anime = path("anime", "/anime");
        let added = library(&[films.clone(), shows.clone(), kids.clone(), anime.clone()]);
        let removed = library(&[films.clone(), kids.clone()]);
        let moved = library(&[shows.clone(), films.clone(), kids.clone()]);
        for (item, now, both) in [
            (&added, &removed, [&films, &kids, &anime].as_slice()),
            (&removed, &added, &[&films, &kids, &anime]),
            (&moved, &added, &[&shows, &films, &kids, &anime]),
            (&added, &moved, &[&shows, &films, &kids, &anime]),
            (&moved, &removed, &[&films, &kids]),
            (&moved, &moved, &[&shows, &films, &kids]),
        ] {
            let both: Vec<Value> = both.iter().map(|entry| (*entry).clone()).collect();
            assert_eq!(merge(&was, item, now), Ok(library(&both)));
        }
    }

    #[test]
    fn a_media_path_added_above_the_last_stays_above_it() {
        let [films, shows, kids] = three();
        let was = library(&[films.clone(), shows.clone()]);
        let added = library(&[films.clone(), kids.clone(), shows.clone()]);
        let edited = library(&[path("films", "/a"), shows.clone()]);
        let both = library(&[path("films", "/a"), kids, shows]);
        assert_eq!(merge(&was, &added, &edited), Ok(both.clone()));
        assert_eq!(merge(&was, &edited, &added), Ok(both));
    }

    #[test]
    fn a_part_both_changed_is_named_and_not_merged() {
        let [films, shows, kids] = three();
        let was = library(&[films.clone(), shows.clone(), kids.clone()]);
        let mine = library(&[path("films", "/a"), shows.clone(), kids.clone()]);
        let theirs = library(&[path("films", "/b"), shows.clone(), kids.clone()]);
        let gone = library(&[shows.clone(), kids.clone()]);
        let up = library(&[shows.clone(), films.clone(), kids.clone()]);
        let down = library(&[films, kids, shows]);
        for (item, now, clash) in [
            (&mine, &theirs, "media_paths.films.path"),
            (&mine, &gone, "media_paths.films"),
            (&gone, &mine, "media_paths.films"),
            (&up, &down, "media_paths"),
        ] {
            assert_eq!(merge(&was, item, now), Err(vec![clash.to_owned()]));
        }
    }

    #[test]
    fn a_key_set_unset_or_listed_without_ids_is_one_part() {
        let was = json!({"on": true, "tags": ["a"], "url": "x"});
        let item = json!({"on": false, "tags": ["a"], "url": "x", "note": "mine"});
        let now = json!({"on": true, "tags": ["a", "b"]});
        let both = json!({"on": false, "tags": ["a", "b"], "note": "mine"});
        assert_eq!(merge(&was, &item, &now), Ok(both));
        let tags = json!({"on": true, "tags": ["c"], "url": "x"});
        assert_eq!(merge(&was, &tags, &now), Err(vec!["tags".to_owned()]));
    }
}
