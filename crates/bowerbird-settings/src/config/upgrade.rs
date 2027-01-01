//! Brings the items of a config file to what this Bowerbird ships. Nothing here reads or writes.
//!
//! The patches a file lacks run one after another, so a file many versions behind ends as one that
//! took each release. No value inside a patch is ever converted.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

/// A file's items by id.
pub type Items = Map<String, Value>;

/// What a release changed in one config file: the first in the file's list makes version 2. Never
/// edited or removed once released.
pub struct ConfigPatch {
    /// One line for Activity.
    pub note: &'static str,
    /// What it changed in the shipped items.
    pub changed: &'static [Changed],
    /// It runs after what changed, on every item of the file, a person's own too.
    pub migrate: Option<Migrate>,
}

/// Turns an item from the old format into the new one, such as `tolerance_percent: 10` into
/// `tolerance: 10%`, or says what it cannot read. It runs at every start, on items in any format:
/// docs/architecture/config.md has the rules, and [`move_key`] is the usual case.
pub type Migrate = fn(&mut Map<String, Value>) -> Result<(), String>;

impl ConfigPatch {
    /// The id of each item with a changed field, once per field.
    pub(crate) fn changed_items(&self) -> impl Iterator<Item = &'static str> {
        self.changed.iter().filter_map(|change| match change {
            Changed::Field { item, .. } => Some(*item),
            Changed::NewItem(_) => None,
        })
    }
}

pub enum Changed {
    /// Values in YAML. An empty text is a field that is not set.
    Field {
        item: &'static str,
        field: &'static str,
        from: &'static str,
        /// The same as in the shipped file, until a later patch changes the field or its format.
        to: &'static str,
    },
    /// The id of an item it adds.
    NewItem(&'static str),
}

/// A field that a person and a release both changed: the person's stays until they pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub id: String,
    pub field: String,
    /// Of the patches that changed the item.
    pub notes: Vec<&'static str>,
}

/// Brings `items` to the newest version: what each patch after the first `applied` changed, and
/// every `migrate`, as an item in an older format can get into a newer file. `read` gives an item
/// as its kind reads it. Those in `held` keep each value: a person takes ours over by hand. Also
/// answers each item that a `migrate` could not read, with why. It stays as it was.
pub(crate) fn upgrade(
    patches: &[ConfigPatch],
    applied: usize,
    shipped: &Items,
    read: &dyn Fn(&Value) -> Value,
    held: &BTreeSet<&str>,
    items: &mut Items,
) -> (Vec<Conflict>, BTreeMap<String, String>) {
    let missing = patches.get(applied..).unwrap_or_default();
    let mut failed = BTreeMap::new();
    // The same items with every `to`: what differs from it in the end is a value a person kept,
    // under the name `migrate` gave it.
    let mut changed = items.clone();
    let mut new_items = Vec::new();
    for (at, patch) in patches.iter().enumerate() {
        for change in patch.changed.iter().filter(|_| at >= applied) {
            let (item, field, from, to) = match change {
                Changed::Field {
                    item,
                    field,
                    from,
                    to,
                } => (item, field, from, to),
                Changed::NewItem(id) => {
                    new_items.push(*id);
                    continue;
                }
            };
            let (Some(Value::Object(yours)), Some(Value::Object(changed)), false) = (
                items.get_mut(*item),
                changed.get_mut(*item),
                failed.contains_key(*item),
            ) else {
                continue; // Deleted or renamed by the person, or in an older format.
            };
            let (from, to) = (yaml(from), yaml(to));
            let value = |value| read_field(read, shipped.get(*item), field, value);
            if !held.contains(item) && value(yours.get(*field)) == value(from.as_ref()) {
                set_field(yours, field, to.as_ref());
            }
            set_field(changed, field, to.as_ref());
        }
        if let Some(migrate) = patch.migrate {
            for (id, item) in items.iter_mut() {
                let (Value::Object(yours), false) = (item, failed.contains_key(id)) else {
                    continue;
                };
                let mut migrated = yours.clone();
                match migrate(&mut migrated) {
                    Ok(()) => *yours = migrated,
                    Err(message) => drop(failed.insert(id.clone(), message)),
                }
            }
            for item in changed.values_mut().filter_map(Value::as_object_mut) {
                // One that fails is not compared.
                let _ = migrate(item);
            }
        }
    }
    for id in new_items {
        if let Some(ours) = shipped.get(id) {
            // An id the person uses stays theirs.
            items.entry(id).or_insert_with(|| ours.clone());
        }
    }
    let mut conflicts = Vec::new();
    for (id, ours) in shipped.iter().filter(|(id, _)| !failed.contains_key(*id)) {
        let (Some(Value::Object(yours)), Some(Value::Object(changed))) =
            (items.get(id), changed.get(id))
        else {
            continue;
        };
        let fields: BTreeSet<&String> = yours.keys().chain(changed.keys()).collect();
        for field in fields {
            let value = |value| read_field(read, Some(ours), field, value);
            let yours = value(yours.get(field));
            if yours != value(changed.get(field)) && yours != value(ours.get(field)) {
                conflicts.push(Conflict {
                    id: id.clone(),
                    field: field.clone(),
                    notes: notes(missing, id),
                });
            }
        }
    }
    (conflicts, failed)
}

/// Moves the value of `from` to `to`, read by `convert`. Where both are set, `to` wins.
pub fn move_key(
    item: &mut Map<String, Value>,
    from: &str,
    to: &str,
    convert: impl Fn(&Value) -> Option<Value>,
) -> Result<(), String> {
    let set = |key: &str| item.get(key).filter(|value| !value.is_null());
    if let (Some(old), None) = (set(from), set(to)) {
        let new = convert(old).ok_or_else(|| format!("{from}: cannot read {old}"))?;
        item.insert(to.to_owned(), new);
    }
    item.remove(from);
    Ok(())
}

fn yaml(text: &str) -> Option<Value> {
    // A test reads every one.
    crate::settings::read_yaml(text).ok()
}

/// `value` as the kind reads it in `field`: what two values are compared by. It is read inside
/// the shipped item, so that no other field of the person's can spoil it. Null for none.
pub(crate) fn read_field(
    read: &dyn Fn(&Value) -> Value,
    ours: Option<&Value>,
    field: &str,
    value: Option<&Value>,
) -> Value {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Value::Null;
    };
    let mut item = ours.cloned().unwrap_or_else(|| Map::new().into());
    item[field] = value.clone();
    read(&item).get(field).unwrap_or(value).clone()
}

fn notes(patches: &[ConfigPatch], id: &str) -> Vec<&'static str> {
    (patches.iter())
        .filter(|patch| patch.changed_items().any(|item| item == id))
        .map(|patch| patch.note)
        .collect()
}

/// Gives `item` the value `ours` has in `field`: none removes it.
pub(crate) fn set_field(item: &mut Map<String, Value>, field: &str, ours: Option<&Value>) {
    match ours.filter(|value| !value.is_null()) {
        Some(value) => item.insert(field.to_owned(), value.clone()),
        None => item.remove(field),
    };
}

/// Panics on a `from` or `to` that is not YAML, and on a last `to` that is not what ships. One
/// that a `migrate` runs after is in an older format, and is not compared. Panics too on what no
/// patch of an Automation does (docs/architecture/config.md): change `enabled`, or switch between
/// conditions and code.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn assert_shipped(
    patches: &[ConfigPatch],
    shipped: &Items,
    read: &dyn Fn(&Value) -> Value,
) {
    let (mut later, mut converted) = (BTreeSet::new(), false);
    for patch in patches.iter().rev() {
        converted |= patch.migrate.is_some();
        for change in patch.changed {
            let Changed::Field {
                item,
                field,
                from,
                to,
            } = change
            else {
                continue;
            };
            assert!(
                yaml(from).is_some() && yaml(to).is_some(),
                "{item}.{field}: not YAML"
            );
            assert!(
                *field != "enabled",
                "{item}.enabled: a person's off is on again"
            );
            assert!(
                *field != "code" || !(from.is_empty() || to.is_empty()),
                "{item}.code: code runs in place of a person's conditions"
            );
            let Some(ours) = shipped.get(*item) else {
                continue;
            };
            if later.insert((item, field)) && !converted {
                let value = |value| read_field(read, Some(ours), field, value);
                let (to, ships) = (value(yaml(to).as_ref()), value(ours.get(field)));
                assert_eq!(
                    to, ships,
                    "{item}.{field}: the last `to` and the shipped file"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{Level, Percent};
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::*;
    use crate::testing::sample_items;

    const fn field(
        item: &'static str,
        field: &'static str,
        from: &'static str,
        to: &'static str,
    ) -> Changed {
        Changed::Field {
            item,
            field,
            from,
            to,
        }
    }

    /// A Profile of a made-up later format, where `tolerance` is `above` and `below`.
    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Later {
        description: Option<String>,
        #[serde(default)]
        levels: Vec<Level>,
        above: Option<Percent>,
        below: Option<Percent>,
    }

    fn read(item: &Value) -> Value {
        let later = serde_json::from_value::<Later>(item.clone());
        later.map_or_else(|_| item.clone(), |later| json!(later))
    }

    fn split_tolerance(profile: &mut Map<String, Value>) -> Result<(), String> {
        if let Some(tolerance) = profile.get("tolerance").cloned() {
            profile.entry("below").or_insert(tolerance);
        }
        move_key(profile, "tolerance", "above", |value| Some(value.clone()))
    }

    const WEB: [&str; 3] = [
        "[{resolution: 2160p, min: 3GB/h, max: 23GB/h, target: 9GB/h, prefer_hdr: true}, {resolution: 1080p, min: 800MB/h, max: 30GB/h, target: 20GB/h}]",
        "[{resolution: 2160p, min: 3GB/h, max: 25GB/h, target: 9GB/h}]",
        "[{resolution: 2160p, min: 4GB/h, max: 25GB/h, target: 9GB/h}]",
    ];
    const SMALL: [&str; 2] = [
        "[{resolution: 1080p, min: 800MB/h, max: 12GB/h, target: 3.3GB/h}, {resolution: 720p, min: 600MB/h, max: 6GB/h, target: 1.7GB/h}]",
        "[{resolution: 1080p, min: 800MB/h, max: 12GB/h, target: 3GB/h}, {resolution: 720p, min: 600MB/h, max: 6GB/h, target: 1.7GB/h}]",
    ];
    const REMUX: [&str; 2] = [
        "[{resolution: 1080p, min: 7GB/h, max: 30GB/h, target: 20GB/h}, {resolution: 1080p, min: 800MB/h, max: 12GB/h, target: 3.3GB/h}, {resolution: 720p, min: 600MB/h, max: 6GB/h, target: 1.7GB/h}]",
        "[{resolution: 1080p, min: 7GB/h, max: 32GB/h, target: 20GB/h}]",
    ];
    const LOSSLESS: &str = "[{resolution: 2160p, min: 20GB/h, max: 70GB/h, target: 40GB/h, prefer_hdr: true}, {resolution: 2160p, min: 3GB/h, max: 23GB/h, target: 9GB/h, prefer_hdr: true}, {resolution: 1080p, min: 7GB/h, max: 30GB/h, target: 20GB/h}]";
    const ANY: &str = "[{resolution: any, min: 0B/h, max: 200GB/h}]";
    const COMPACT: [&str; 2] = [
        "[{resolution: 720p, max: 2GB/h}]",
        "[{resolution: 720p, max: 3GB/h}]",
    ];

    /// Made-up releases after that of the sample configs.
    const PATCHES: &[ConfigPatch] = &[
        ConfigPatch {
            note: "",
            changed: &[
                field("2160p-compressed", "levels", WEB[0], WEB[1]),
                field("1080p-compressed", "levels", SMALL[0], SMALL[1]),
                field("2160p-lossless", "levels", LOSSLESS, ANY),
                field("any", "tolerance", "", "5%"),
            ],
            migrate: None,
        },
        ConfigPatch {
            note: "",
            changed: &[Changed::NewItem("compact")],
            migrate: Some(split_tolerance),
        },
        ConfigPatch {
            note: "",
            changed: &[
                field("2160p-compressed", "levels", WEB[1], WEB[2]),
                field("1080p-lossless", "levels", REMUX[0], REMUX[1]),
                field("any", "above", "5%", "8%"),
                field("compact", "levels", COMPACT[0], COMPACT[1]),
            ],
            migrate: None,
        },
    ];

    /// What ships after them. `2160p-lossless` does not.
    fn shipped() -> Items {
        let items = [
            ("2160p-compressed", WEB[2]),
            ("1080p-lossless", REMUX[1]),
            ("1080p-compressed", SMALL[1]),
            ("any", ANY),
            ("compact", COMPACT[1]),
        ];
        let items = items.map(|(id, levels)| (id.to_owned(), json!({"levels": yaml(levels)})));
        let mut items = Items::from_iter(items);
        items["any"]["above"] = json!("8%");
        items["any"]["below"] = json!("5%");
        items
    }

    /// A sample, an item its file ends with, what it has in the fields that are not as shipped,
    /// and the fields in conflict.
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static [&'static str],
    );

    /// Every item of each sample named.
    const CASES: &[Case] = &[
        // No edits, and two patches of one field.
        ("new-install", "2160p-compressed", "{}", &[]),
        ("new-install", "1080p-lossless", "{}", &[]),
        ("new-install", "1080p-compressed", "{}", &[]),
        // A new value, a new name and a new value again.
        ("new-install", "any", "{}", &[]),
        ("new-install", "compact", "{}", &[]),
        // No longer shipped.
        (
            "new-install",
            "2160p-lossless",
            "{levels: [{resolution: any, min: 0B/h, max: 200GB/h}]}",
            &[],
        ),
        // A field no patch changes.
        (
            "tuned",
            "2160p-lossless",
            "{description: For the projector, levels: [{resolution: any, min: 0B/h, max: 200GB/h}]}",
            &[],
        ),
        // A level edited.
        (
            "tuned",
            "2160p-compressed",
            "{description: Mine, levels: [{resolution: 2160p, min: 3GB/h, max: 18GB/h, target: 9GB/h, prefer_hdr: true}, {resolution: 1080p, min: 800MB/h, max: 30GB/h, target: 20GB/h}]}",
            &["levels"],
        ),
        // A level added.
        (
            "tuned",
            "1080p-compressed",
            "{levels: [{resolution: 1080p, min: 800MB/h, max: 12GB/h, target: 3.3GB/h}, {resolution: 720p, min: 600MB/h, max: 6GB/h, target: 1.7GB/h}, {resolution: sd}]}",
            &["levels"],
        ),
        // The field removed.
        (
            "tuned",
            "1080p-lossless",
            "{description: Any size, levels: ~}",
            &["levels"],
        ),
        // One value that becomes two.
        (
            "tuned",
            "any",
            "{above: 6%, below: 6%}",
            &["above", "below"],
        ),
        ("tuned", "compact", "{}", &[]),
        // The shipped ones not named here are deleted, and stay so. An id that a new one has too.
        (
            "own-items",
            "compact",
            "{description: For the phone, levels: [{resolution: 720p, max: 1GB/h, target: 700MB/h}]}",
            &["levels"],
        ),
        // A shipped one that the person renamed.
        (
            "own-items",
            "films-2160p",
            "{levels: [{resolution: 2160p, min: 3GB/h, max: 23GB/h, target: 9GB/h, prefer_hdr: true}, {resolution: 1080p, min: 800MB/h, max: 30GB/h, target: 20GB/h}], above: 12%, below: 12%}",
            &[],
        ),
        // `above` is as shipped.
        ("own-items", "any", "{below: 8%}", &["below"]),
        // Keys in another order and sizes in other units: as `from`, then as `to`.
        ("by-hand", "2160p-compressed", "{}", &[]),
        (
            "by-hand",
            "1080p-compressed",
            "{levels: [{resolution: 1080p, min: 0.8GB/h, max: 12000MB/h, target: 3000MB/h}, {resolution: 720p, min: 0.6GB/h, max: 6000MB/h, target: 1700MB/h}]}",
            &[],
        ),
        ("by-hand", "compact", "{}", &[]),
    ];

    #[test]
    fn a_file_is_brought_to_what_ships() {
        let (shipped, none) = (shipped(), BTreeSet::new());
        let run = |patches: &[ConfigPatch], applied: usize, items: &mut Items| {
            let (conflicts, failed) = upgrade(patches, applied, &shipped, &read, &none, items);
            assert!(failed.is_empty(), "{failed:?}");
            (conflicts.into_iter())
                .map(|found| format!("{}.{}", found.id, found.field))
                .collect::<BTreeSet<_>>()
        };
        assert_shipped(PATCHES, &shipped, &read);
        let samples: BTreeSet<&str> = CASES.iter().map(|case| case.0).collect();
        for sample in samples {
            let (mut want, mut asked) = (Items::new(), BTreeSet::new());
            for (_, id, fields, conflicts) in CASES.iter().filter(|case| case.0 == sample) {
                let mut item = shipped.get(*id).cloned().unwrap_or_else(|| json!({}));
                let item_fields = item.as_object_mut().unwrap();
                for (field, value) in yaml(fields).unwrap().as_object().unwrap() {
                    set_field(item_fields, field, Some(value));
                }
                want.insert((*id).to_owned(), item);
                asked.extend(conflicts.iter().map(|field| format!("{id}.{field}")));
            }
            let mut file = sample_items(sample, "profiles");
            let mut each = file.clone();
            assert_eq!(run(PATCHES, 0, &mut file), asked, "{sample}");
            assert_eq!(file, want, "{sample}");
            for applied in 0..PATCHES.len() {
                run(&PATCHES[..=applied], applied, &mut each);
            }
            assert_eq!(each, want, "{sample}: one release at a time");
            assert!(run(PATCHES, PATCHES.len(), &mut file).is_empty());
            assert_eq!(file, want, "{sample}: the next start");
            assert!(run(PATCHES, 0, &mut file).is_subset(&asked), "{sample}");
            assert_eq!(file, want, "{sample}: set back");
        }
    }

    /// In the newest file too, as after a paste. A `migrate` that fails halfway changes nothing.
    #[test]
    fn an_item_in_an_older_format_is_migrated_or_stays_as_it_was() {
        const PATCHES: &[ConfigPatch] = &[ConfigPatch {
            note: "",
            changed: &[],
            migrate: Some(|profile| {
                profile.insert("half".to_owned(), json!("done"));
                move_key(profile, "tolerance", "above", |value| {
                    let number: u8 = value.as_str()?.strip_suffix('%')?.parse().ok()?;
                    (number > 10).then(|| number.into())
                })
            }),
        }];
        let none = BTreeSet::new();
        let before = sample_items("own-items", "profiles");
        let mut items = before.clone();
        let (_, failed) = upgrade(PATCHES, 1, &Items::new(), &read, &none, &mut items);
        let want = [("any".to_owned(), "tolerance: cannot read \"8%\"".to_owned())];
        assert_eq!(failed, BTreeMap::from(want));
        assert_eq!(items["any"], before["any"]);
        assert_eq!(items["films-2160p"]["above"], 12);
    }

    #[test]
    fn the_value_under_the_new_key_wins_and_one_that_cannot_be_read_stays() {
        let cases = [
            (json!({"old": 1}), json!({"new": "1"}), true),
            (json!({"new": "2"}), json!({"new": "2"}), true),
            (json!({"old": 1, "new": "2"}), json!({"new": "2"}), true),
            (json!({"old": "x", "new": "2"}), json!({"new": "2"}), true),
            (json!({"old": 1, "new": null}), json!({"new": "1"}), true),
            (json!({"old": null}), json!({}), true),
            (json!({}), json!({}), true),
            (json!({"old": "x"}), json!({"old": "x"}), false),
        ];
        for (item, want, read) in cases {
            let mut item = item.as_object().unwrap().clone();
            let to_text = |value: &Value| Some(value.as_u64()?.to_string().into());
            let moved = move_key(&mut item, "old", "new", to_text);
            assert_eq!(json!(item), want);
            assert_eq!(moved.is_ok(), read, "{want}");
        }
    }

    #[test]
    #[should_panic(expected = "any.above")]
    fn a_last_value_that_does_not_ship_is_found() {
        let mut shipped = shipped();
        shipped["any"]["above"] = json!("9%");
        assert_shipped(PATCHES, &shipped, &read);
    }

    #[test]
    fn a_patch_that_takes_over_an_automation_is_found() {
        static REFUSED: [[Changed; 1]; 3] = [
            [field("mine", "enabled", "false", "true")],
            [field("mine", "code", "", "fn run(event) { [] }")],
            [field("mine", "code", "fn run(event) { [] }", "")],
        ];
        for (at, changed) in REFUSED.iter().enumerate() {
            let found = std::panic::catch_unwind(|| {
                let (note, migrate) = ("", None);
                let patches = [ConfigPatch {
                    note,
                    changed,
                    migrate,
                }];
                assert_shipped(&patches, &Items::new(), &Value::clone);
            });
            assert!(found.is_err(), "{at}");
        }
    }

    #[test]
    fn a_script_is_replaced_unless_it_is_edited() {
        const FROM: &str = r"|
  fn feed_request(feed) {
      #{ url: feed.url }
  }

  fn parse(response) {
      #{ listings: [] }
  }
";
        const TO: &str = "fn parse(response) { [] }";
        const PATCHES: &[ConfigPatch] = &[ConfigPatch {
            note: "",
            changed: &[field("mine", "source", FROM, TO)],
            migrate: None,
        }];
        let shipped = Items::from_iter([("mine".to_owned(), json!({"source": TO}))]);
        for (sample, conflicts) in [("minimal", 0), ("full", 1)] {
            let mut items = sample_items(sample, "adapters");
            let mut want = items.clone();
            if conflicts == 0 {
                want["mine"]["source"] = json!(TO);
            }
            let none = BTreeSet::new();
            let (found, _) = upgrade(PATCHES, 0, &shipped, &Value::clone, &none, &mut items);
            assert_eq!(items, want, "{sample}");
            assert_eq!(found.len(), conflicts, "{sample}");
        }
    }
}
