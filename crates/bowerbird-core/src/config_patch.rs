//! How a release changes a config file. What runs the patches is `bowerbird_settings::config`.

use serde_json::{Map, Value};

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
    pub fn changed_items(&self) -> impl Iterator<Item = &'static str> {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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
}
