//! Brings the items of a config file to what this Bowerbird ships. Nothing here reads or writes.
//!
//! An item a release changed is compared once, however many versions behind the file is: what it
//! was when the file's version shipped, what it is now, and what the person's file holds.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

/// A file's items by id.
pub type Items = Map<String, Value>;

/// What a release changed in one config file: the first in the file's list makes version 2. Never
/// edited or removed once released.
pub struct ConfigPatch {
    /// One line for Activity.
    pub note: &'static str,
    /// Each shipped item it changed, by id, as its file was before; empty for one it adds.
    pub before: &'static [(&'static str, &'static str)],
    /// A key renamed or removed, or a new form of a value, in every item of the file. It always
    /// applies, to a person's own items too.
    pub shape: Option<fn(&mut Map<String, Value>)>,
}

/// A field that a person and a release both changed: the person's stays until they pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub id: String,
    pub field: String,
    /// Of the patches that changed the item.
    pub notes: Vec<&'static str>,
}

/// Brings `items` through `missing`, the patches their file lacks. `read` gives an item as its
/// kind reads it, under the keys it has: what two items are compared by.
pub(crate) fn upgrade(
    missing: &[ConfigPatch],
    shipped: &Items,
    read: &dyn Fn(&Value) -> Value,
    items: &mut Items,
) -> Vec<Conflict> {
    for item in items.values_mut() {
        shape(missing, item);
    }
    let mut conflicts = Vec::new();
    for (id, ours) in shipped {
        let Some(was) = before(missing, id) else {
            continue;
        };
        match items.get_mut(id) {
            None if was.is_null() => {
                items.insert(id.clone(), ours.clone());
            }
            Some(Value::Object(yours)) if !was.is_null() => {
                let fields = merge(&read(&was), ours, yours, read);
                conflicts.extend(fields.into_iter().map(|field| Conflict {
                    id: id.clone(),
                    field,
                    notes: notes(missing, id),
                }));
            }
            // Deleted or renamed by the person, or a new one's id the person uses.
            _ => {}
        }
    }
    conflicts
}

/// Gives `yours` each field that only `ours` changed, whole, and names those both did.
fn merge(
    was: &Value,
    ours: &Value,
    yours: &mut Map<String, Value>,
    read: &dyn Fn(&Value) -> Value,
) -> Vec<String> {
    let (ours_read, yours_read) = (read(ours), read(&Value::Object(yours.clone())));
    let fields: BTreeSet<&String> = ([&ours_read, &yours_read].into_iter())
        .filter_map(Value::as_object)
        .flat_map(Map::keys)
        .collect();
    let mut conflicts = Vec::new();
    for field in fields {
        let (our, your) = (ours_read.get(field), yours_read.get(field));
        if our == was.get(field) || our == your {
            continue;
        }
        if your != was.get(field) {
            conflicts.push(field.clone());
        } else {
            set_field(yours, field, ours.get(field));
        }
    }
    conflicts
}

fn notes(patches: &[ConfigPatch], id: &str) -> Vec<&'static str> {
    (patches.iter())
        .filter(|patch| patch.before.iter().any(|(changed, _)| *changed == id))
        .map(|patch| patch.note)
        .collect()
}

/// Gives `item` the value `ours` has in `field`: none removes it.
pub(crate) fn set_field(item: &mut Map<String, Value>, field: &str, ours: Option<&Value>) {
    match ours {
        Some(value) => item.insert(field.to_owned(), value.clone()),
        None => item.remove(field),
    };
}

/// The shipped item `id` before the first of `patches` that changed it, in today's shape: null
/// for one they add, `None` for one they leave alone.
fn before(patches: &[ConfigPatch], id: &str) -> Option<Value> {
    let (at, text) = patches.iter().enumerate().find_map(|(at, patch)| {
        let (_, text) = patch.before.iter().find(|(changed, _)| *changed == id)?;
        Some((at, *text))
    })?;
    // The tests read every one.
    let mut was = crate::settings::read_yaml(text).unwrap_or_default();
    shape(&patches[at..], &mut was);
    Some(was)
}

fn shape(patches: &[ConfigPatch], item: &mut Value) {
    if let Value::Object(item) = item {
        for shape in patches.iter().filter_map(|patch| patch.shape) {
            shape(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Profile;
    use serde_json::json;

    use super::*;
    use crate::config::file::KindFile;
    use crate::settings::read_yaml;

    const PLAIN: ConfigPatch = ConfigPatch {
        note: "",
        before: &[],
        shape: None,
    };

    /// `tolerance_percent: 10` became `tolerance: 10%`. Today's wins where both are there.
    fn name_tolerance(profile: &mut Map<String, Value>) {
        if let Some(percent) = profile.remove("tolerance_percent") {
            (profile.entry("tolerance")).or_insert_with(|| json!(format!("{percent}%")));
        }
    }

    /// `range: 3-20` in a Level became `min` and `max`.
    fn split_range(profile: &mut Map<String, Value>) {
        let levels = profile.get_mut("levels").and_then(Value::as_array_mut);
        for level in levels.into_iter().flatten() {
            let level = level.as_object_mut().unwrap();
            if let Some(range) = level.remove("range") {
                let (min, max) = range.as_str().unwrap().split_once('-').unwrap();
                level.insert("min".to_owned(), json!(format!("{min}GB/h")));
                level.insert("max".to_owned(), json!(format!("{max}GB/h")));
            }
        }
    }

    const PATCHES: &[ConfigPatch] = &[
        ConfigPatch {
            before: &[
                (
                    "web",
                    "{tolerance_percent: 10, levels: [{resolution: 2160p, range: 3-20}]}",
                ),
                (
                    "gone",
                    "{tolerance_percent: 10, levels: [{resolution: sd}]}",
                ),
            ],
            ..PLAIN
        },
        ConfigPatch {
            shape: Some(name_tolerance),
            ..PLAIN
        },
        ConfigPatch {
            shape: Some(split_range),
            before: &[("new", "")],
            ..PLAIN
        },
        ConfigPatch {
            before: &[
                (
                    "web",
                    "{tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 23GB/h}]}",
                ),
                ("new", "levels: [{resolution: 720p, max: 2GB/h}]"),
            ],
            ..PLAIN
        },
        ConfigPatch {
            before: &[(
                "web",
                "{tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}]}",
            )],
            ..PLAIN
        },
    ];

    const WEB: &str = "{tolerance: 15%, levels: [{resolution: 2160p, min: 800MB/h, max: 25GB/h}]}";
    const NEW: &str = "levels: [{resolution: 720p, max: 3GB/h}]";

    fn items(text: &str) -> Items {
        match read_yaml(text).unwrap() {
            Value::Object(items) => items,
            _ => Items::new(),
        }
    }

    /// Name, version, the file's items, those after, and `id.field` of each conflict. `{web}` and
    /// `{new}` stand for what ships.
    type Case = (
        &'static str,
        u32,
        &'static str,
        &'static str,
        &'static [&'static str],
    );

    const CASES: &[Case] = &[
        // No edits.
        (
            "one behind",
            5,
            "{web: {tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}]}, new: {new}}",
            "{web: {web}, new: {new}}",
            &[],
        ),
        (
            "five behind",
            1,
            "web: {tolerance_percent: 10, levels: [{resolution: 2160p, range: 3-20}]}",
            "{web: {web}, new: {new}}",
            &[],
        ),
        (
            "the newest already",
            6,
            "{web: {web}, new: {new}}",
            "{web: {web}, new: {new}}",
            &[],
        ),
        (
            "keys in another order",
            5,
            "{new: {new}, web: {levels: [{max: 25GB/h, min: 3GB/h, resolution: 2160p}], tolerance: 10%}}",
            "{web: {web}, new: {new}}",
            &[],
        ),
        (
            "the old size in another unit",
            5,
            "{web: {tolerance: 10%, levels: [{resolution: 2160p, min: 3000MB/h, max: 25GB/h}]}, new: {new}}",
            "{web: {web}, new: {new}}",
            &[],
        ),
        (
            "our size in another unit stays as written",
            5,
            "{web: {tolerance: 10%, levels: [{resolution: 2160p, min: 0.8GB/h, max: 25GB/h}]}, new: {new}}",
            "{web: {tolerance: 15%, levels: [{resolution: 2160p, min: 0.8GB/h, max: 25GB/h}]}, new: {new}}",
            &[],
        ),
        // Edits.
        (
            "a field no patch changed",
            5,
            "{web: {description: x, tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}]}, new: {new}}",
            "{web: {description: x, tolerance: 15%, levels: [{resolution: 2160p, min: 800MB/h, max: 25GB/h}]}, new: {new}}",
            &[],
        ),
        (
            "a field both changed holds back that field alone",
            1,
            "web: {tolerance_percent: 10, levels: [{resolution: 2160p, range: 5-20}]}",
            "{web: {tolerance: 15%, levels: [{resolution: 2160p, min: 5GB/h, max: 20GB/h}]}, new: {new}}",
            &["web.levels"],
        ),
        (
            "a field set to ours",
            1,
            "web: {tolerance_percent: 15, levels: [{resolution: 2160p, range: 3-20}]}",
            "{web: {web}, new: {new}}",
            &[],
        ),
        (
            "an own level",
            5,
            "{web: {tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}, {resolution: sd}]}, new: {new}}",
            "{web: {tolerance: 15%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}, {resolution: sd}]}, new: {new}}",
            &["web.levels"],
        ),
        (
            "a field removed",
            5,
            "{web: {levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}]}, new: {new}}",
            "{web: {levels: [{resolution: 2160p, min: 800MB/h, max: 25GB/h}]}, new: {new}}",
            &["web.tolerance"],
        ),
        (
            "a field kept before, changed again",
            5,
            "{web: {tolerance: 15%, levels: [{resolution: 2160p, min: 5GB/h, max: 20GB/h}]}, new: {new}}",
            "{web: {tolerance: 15%, levels: [{resolution: 2160p, min: 5GB/h, max: 20GB/h}]}, new: {new}}",
            &["web.levels"],
        ),
        // Items.
        (
            "a new one whose id is in use",
            3,
            "new: {levels: [{resolution: 1080p}]}",
            "new: {levels: [{resolution: 1080p}]}",
            &[],
        ),
        ("a deleted one", 4, "{}", "{}", &[]),
        (
            "a renamed one",
            5,
            "mine: {tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}]}",
            "mine: {tolerance: 10%, levels: [{resolution: 2160p, min: 3GB/h, max: 25GB/h}]}",
            &[],
        ),
        (
            "a person's own gets the shape alone",
            1,
            "mine: {tolerance_percent: 5, levels: [{resolution: 2160p, range: 1-2}]}",
            "{mine: {tolerance: 5%, levels: [{resolution: 2160p, min: 1GB/h, max: 2GB/h}]}, new: {new}}",
            &[],
        ),
        (
            "one no longer shipped",
            1,
            "gone: {tolerance_percent: 10, levels: [{resolution: sd}]}",
            "{gone: {tolerance: 10%, levels: [{resolution: sd}]}, new: {new}}",
            &[],
        ),
        (
            "one this Bowerbird cannot read",
            2,
            "{mine: {tolerance_percent: 5, levels: 7}, web: null}",
            "{mine: {tolerance: 5%, levels: 7}, web: null, new: {new}}",
            &[],
        ),
        // Shape.
        (
            "the old and the new name both there",
            2,
            "mine: {tolerance_percent: 5, tolerance: 7%}",
            "{mine: {tolerance: 7%}, new: {new}}",
            &[],
        ),
    ];

    #[test]
    fn a_file_is_brought_to_what_ships() {
        let text = |text: &str| {
            let item = |yaml: &str| serde_json::to_string(&read_yaml(yaml).unwrap()).unwrap();
            items(&(text.replace("{web}", &item(WEB))).replace("{new}", &item(NEW)))
        };
        let profiles = KindFile::of::<Profile>(PATCHES, &[("web", WEB), ("new", NEW)]);
        for (case, version, file, want, conflicts) in CASES {
            let mut file = text(file);
            let found = profiles.upgrade(*version, &mut file);
            let found: Vec<String> = (found.iter())
                .map(|found| format!("{}.{}", found.id, found.field))
                .collect();
            assert_eq!(file, text(want), "{case}");
            assert_eq!(found, *conflicts, "{case}");
            assert_eq!(profiles.upgrade(6, &mut file), [], "{case}: again");
            assert_eq!(file, text(want), "{case}: again");
        }
    }

    /// Texts this repository shipped: each side of one change to an adapter and to an automation.
    #[test]
    fn a_shipped_script_is_replaced_or_kept_whole() {
        const TORZNAB: [&str; 2] = [
            include_str!("../../tests/fixtures/shipped/torznab.1.yaml"),
            include_str!("../../tests/fixtures/shipped/torznab.2.yaml"),
        ];
        const GENRES: [&str; 2] = [
            include_str!("../../tests/fixtures/shipped/genres.1.yaml"),
            include_str!("../../tests/fixtures/shipped/genres.2.yaml"),
        ];
        const SCRIPTS: &[ConfigPatch] = &[ConfigPatch {
            before: &[("torznab", TORZNAB[0]), ("genres", GENRES[0])],
            ..PLAIN
        }];
        for (id, [old, new], edited) in [("torznab", TORZNAB, "source"), ("genres", GENRES, "form")]
        {
            let (old, new) = (read_yaml(old).unwrap(), read_yaml(new).unwrap());
            assert_ne!(old[edited], new[edited], "{id}");
            let shipped = Items::from_iter([(id.to_owned(), new.clone())]);
            let upgraded = |item: &Value| {
                let mut file = Items::from_iter([(id.to_owned(), item.clone())]);
                let conflicts = upgrade(SCRIPTS, &shipped, &Value::clone, &mut file);
                let fields: Vec<String> = conflicts.into_iter().map(|one| one.field).collect();
                (file[id].clone(), fields)
            };
            assert_eq!(upgraded(&old), (new.clone(), vec![]), "{id}");
            let with = |item: &Value, key: &str| {
                let mut item = item.clone();
                item[key] = json!("mine");
                item
            };
            assert_eq!(
                upgraded(&with(&old, "own")),
                (with(&new, "own"), vec![]),
                "{id}"
            );
            let kept = (with(&new, edited), vec![edited.to_owned()]);
            assert_eq!(upgraded(&with(&old, edited)), kept, "{id}");
        }
    }
}
