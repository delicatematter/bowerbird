use std::time::Duration;

use bowerbird_core::config::entry_field;
use bowerbird_core::span::duration_words;
use bowerbird_core::{
    FieldCause, Frequency, Percent, Rate, Size, SizePer, Span, ValidationError, free_text,
};
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

bowerbird_core::text_enum! {
    /// What a field holds, and so which input edits it.
    pub enum Shape ("field shape") {
        Text = "text",
        Integer = "integer",
        Number = "number",
        Switch = "switch",
        /// A length of time, like `1w2d`, `6h` or `90s`.
        Span = "span",
        /// A size, like `700MB`.
        Size = "size",
        /// A size per hour of running time, like `1.8GB/h`.
        Rate = "rate",
        /// A size per day or week, like `500GB/d`.
        SizePer = "size_per",
        /// A number with `%`, like `10%`.
        Percent = "percent",
        /// A count per length of time, like `6/m` or `1000/d`.
        Frequency = "frequency",
        /// One of `choices`.
        Choice = "choice",
        /// A Secret's name; never its value.
        Secret = "secret",
        /// A Profile's id, one of profile_list's.
        Profile = "profile",
        /// A Media path's id, one of the Library's `media_paths`.
        MediaPath = "media_path",
        /// Items shaped as `item`.
        List = "list",
        /// Keys of the person's choosing, each value shaped as `item`.
        Map = "map",
        /// Named keys, as `fields`.
        Group = "group",
        /// Anything the shapes above cannot say, such as one of several objects; edited as JSON.
        Any = "any",
    }
}

/// `text`'s paragraphs, each on one line, a blank line between them.
fn paragraphs(text: &str) -> String {
    text.split("\n\n")
        .map(|paragraph| paragraph.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|paragraph| !paragraph.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// One key of a settings section or a config kind, read from its JSON Schema, so a page
/// draws an input for it without naming the key.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Field {
    /// The YAML key, dotted from the section (`tmdb.rate_limit.at_once`) or the
    /// item (`rate_limit.at_once`). Empty for a list's or map's `item`. A last `*` stands for every
    /// key no other field names, such as a tracker's `api_key`: its adapter names them.
    pub key: String,
    /// The field's doc comment. Its first paragraph is the form's tooltip, one short line;
    /// any later paragraphs, a blank line apart, are detail for agents.
    pub description: Option<String>,
    pub shape: Shape,
    /// Takes null: the key unset.
    pub nullable: bool,
    /// An item without it is refused.
    pub required: bool,
    /// The value when the key is left out; absent when it has none.
    pub default: Option<Value>,
    /// For `choice`.
    pub choices: Vec<String>,
    /// What a person reads for each of `choices`, in order; empty when the schema names none.
    pub choice_names: Vec<String>,
    /// A span's are in seconds, a size's in bytes.
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    /// A regular expression a `text` value matches.
    pub pattern: Option<String>,
    /// For `group`.
    pub fields: Vec<Field>,
    /// For `list` and `map`.
    pub item: Option<Box<Field>>,
    /// Why a save that changes it restarts `serve`; absent when a save applies it at once.
    pub restarts: Option<String>,
    /// What it takes, in the words a refused value gets: "a whole number, at least 0".
    pub expects: String,
    /// A value in the form it takes, which an empty input shows: the type's `example`, else
    /// its shape's. Absent for a shape picked rather than typed, and for a number: a gray
    /// number reads as a value that applies.
    pub example: Option<String>,
    /// Holds a script, from the schema's `x-code`: many lines of any length.
    #[serde(skip)]
    pub code: bool,
}

impl Field {
    fn wording(&self) -> String {
        let range = |kind: &str| self.range(kind, "");
        match self.shape {
            Shape::Text => "text".to_owned(),
            Shape::Integer => range("a whole number"),
            Shape::Number => range("a number"),
            Shape::Switch => "on or off".to_owned(),
            Shape::Span => match (self.minimum, self.maximum) {
                (Some(min), Some(max)) => {
                    format!("{}, from {} to {}", Span::EXPECTS, length(min), length(max))
                }
                (Some(min), None) => format!("{}, at least {}", Span::EXPECTS, length(min)),
                (None, Some(max)) => format!("{}, at most {}", Span::EXPECTS, length(max)),
                (None, None) => Span::EXPECTS.to_owned(),
            },
            Shape::Size if self.minimum.is_some() => {
                format!("{}, more than 0", Size::EXPECTS)
            }
            Shape::Size => Size::EXPECTS.to_owned(),
            Shape::Rate => Rate::EXPECTS.to_owned(),
            Shape::SizePer => SizePer::EXPECTS.to_owned(),
            Shape::Percent if self.minimum.is_none() && self.maximum.is_none() => {
                Percent::EXPECTS.to_owned()
            }
            Shape::Percent => self.range("a percentage", "%"),
            Shape::Frequency => Frequency::EXPECTS.to_owned(),
            Shape::Choice if self.choices.is_empty() => "nothing".to_owned(),
            Shape::Choice => format!("one of {}", self.choices.join(", ")),
            Shape::Secret => "a secret's name".to_owned(),
            Shape::Profile => "a profile's id".to_owned(),
            Shape::MediaPath => "a media path's id".to_owned(),
            Shape::List => "a list".to_owned(),
            Shape::Map | Shape::Group => "keys and values".to_owned(),
            Shape::Any => "a value".to_owned(),
        }
    }

    /// `kind` with its bounds, each followed by `unit`: "a whole number, at least 0".
    fn range(&self, kind: &str, unit: &str) -> String {
        let n = |bound: f64| format!("{bound}{unit}");
        match (self.minimum, self.maximum) {
            (Some(min), Some(max)) => format!("{kind} from {} to {}", n(min), n(max)),
            (Some(min), None) => format!("{kind}, at least {}", n(min)),
            (None, Some(max)) => format!("{kind}, at most {}", n(max)),
            (None, None) => kind.to_owned(),
        }
    }

    /// Bounds a whole number by its 32-bit Rust type where the key sets no bound. Not in
    /// [`Self::expects`]: only a number past one needs to be told.
    fn hold_in(&mut self, schema: &Value) {
        let (least, most) = match schema.get("format").and_then(Value::as_str) {
            Some("int32") => (f64::from(i32::MIN), f64::from(i32::MAX)),
            Some("uint32") => (0.0, f64::from(u32::MAX)),
            _ => return,
        };
        self.minimum.get_or_insert(least);
        self.maximum.get_or_insert(most);
    }

    /// What a refused `value` is told: the bound a whole number is past, else [`Self::expects`].
    fn refusal(&self, value: &Value) -> String {
        if self.shape == Shape::Span
            && let Some(Ok(span)) = value.as_str().map(str::parse::<Span>)
        {
            let seconds = span.seconds() as f64;
            return match (self.minimum, self.maximum) {
                (Some(min), _) if seconds < min => format!("at least {}", length(min)),
                (_, Some(max)) if seconds > max => format!("at most {}", length(max)),
                _ => self.expects.clone(),
            };
        }
        let number = value.as_f64().filter(|_| self.shape == Shape::Integer);
        match (number, self.minimum, self.maximum) {
            (Some(n), _, Some(max)) if n > max => format!("a whole number, at most {max}"),
            (Some(n), Some(min), _) if n < min => format!("a whole number, at least {min}"),
            _ => self.expects.clone(),
        }
    }

    /// The written shapes' one form each; a text or a number needs its key's own.
    fn shape_example(&self) -> Option<&'static str> {
        match self.shape {
            Shape::Span => Some("1d12h"),
            Shape::Size => Some("700MB"),
            Shape::Rate => Some("1.8GB/h"),
            Shape::SizePer => Some("500GB/d"),
            Shape::Percent => Some("10%"),
            Shape::Frequency => Some("10/m"),
            _ => None,
        }
    }

    /// Whether a person types this Field's value, so its input shows [`Self::example`].
    pub fn typed(&self) -> bool {
        matches!(
            self.shape,
            Shape::Text
                | Shape::Integer
                | Shape::Number
                | Shape::Span
                | Shape::Size
                | Shape::Rate
                | Shape::SizePer
                | Shape::Percent
                | Shape::Frequency
        )
    }

    /// Each value under `key` this Field's type refuses, by its dotted key, in
    /// [`Self::expects`]'s words. Checked before the type parses it, whose own words name
    /// Rust types. Config items loaded from disk go through it too, so a schema-only bound
    /// (`#[schemars(range(min = 1))]`) stops an item serde alone would accept.
    pub fn errors(&self, key: &str, value: &Value) -> Vec<ValidationError> {
        let mut out = Vec::new();
        self.check(key, value, &mut out);
        out
    }

    fn check(&self, key: &str, value: &Value, out: &mut Vec<ValidationError>) {
        if value.is_null() && (self.nullable || self.shape == Shape::Any) {
            return;
        }
        // A form sends an emptied field as null, a key left empty as an empty name, and an
        // emptied text as "": a required text left empty is as missing as one left out.
        if (value.is_null() && self.required)
            || (self.shape == Shape::Secret && value == "")
            || (self.shape == Shape::Text && self.required && value == "")
        {
            out.push(ValidationError::new(key, "required"));
            return;
        }
        let text = matches!(self.shape, Shape::Text | Shape::Profile | Shape::MediaPath);
        let written = value.as_str().filter(|_| text && !self.code);
        if let Some(why) = written.and_then(free_text::refused) {
            out.push(ValidationError::new(key, why));
            return;
        }
        let within = |n: f64| {
            self.minimum.is_none_or(|min| n >= min) && self.maximum.is_none_or(|max| n <= max)
        };
        let fits = match self.shape {
            Shape::Secret => value
                .as_str()
                .is_some_and(|raw| SecretName::try_new(raw).is_ok()),
            Shape::Text | Shape::Profile | Shape::MediaPath => value.is_string(),
            Shape::Integer => {
                (value.is_i64() || value.is_u64()) && value.as_f64().is_some_and(within)
            }
            Shape::Number => value.as_f64().is_some_and(within),
            Shape::Switch => value.is_boolean(),
            Shape::Span => value
                .as_str()
                .and_then(|text| text.parse::<Span>().ok())
                .is_some_and(|span| within(span.seconds() as f64)),
            Shape::Size => value
                .as_str()
                .and_then(|text| text.parse::<Size>().ok())
                .is_some_and(|size| within(size.bytes() as f64)),
            Shape::Rate => value
                .as_str()
                .is_some_and(|text| text.parse::<Rate>().is_ok()),
            Shape::SizePer => value
                .as_str()
                .is_some_and(|text| text.parse::<SizePer>().is_ok()),
            Shape::Percent => value
                .as_str()
                .and_then(|text| text.parse::<Percent>().ok())
                .is_some_and(|percent| within(percent.value())),
            Shape::Frequency => value
                .as_str()
                .is_some_and(|text| text.parse::<Frequency>().is_ok()),
            Shape::Choice => value
                .as_str()
                .is_some_and(|text| self.choices.iter().any(|choice| choice == text)),
            Shape::List => {
                if let (Some(items), Some(item)) = (value.as_array(), &self.item) {
                    for (index, entry) in items.iter().enumerate() {
                        item.check(&entry_key(key, index, entry), entry, out);
                    }
                }
                value.is_array()
            }
            Shape::Map => {
                if let (Some(entries), Some(item)) = (value.as_object(), &self.item) {
                    for (name, entry) in entries {
                        if let Some(why) = free_text::refused(name) {
                            out.push(ValidationError::new(key, why));
                            continue;
                        }
                        item.check(&format!("{key}.{name}"), entry, out);
                    }
                }
                value.is_object()
            }
            Shape::Group => {
                if let Some(map) = value.as_object() {
                    check_group(&self.fields, &self.key, key, map, out);
                }
                value.is_object()
            }
            Shape::Any => true,
        };
        if !fits {
            out.push(ValidationError::new(key, self.refusal(value)));
        }
    }
}

/// A Span's bound, in seconds, in words: "10 secs".
fn length(seconds: f64) -> String {
    duration_words(Duration::from_secs_f64(seconds))
}

fn entry_key(key: &str, index: usize, entry: &Value) -> String {
    entry_field(key, index, entry.get("id").and_then(Value::as_str))
}

/// Each value of `item` that `fields` refuses, as [`Field::errors`] does: a Config item
/// checked against its kind's Fields.
pub fn item_errors(fields: &[Field], item: &Value) -> Vec<ValidationError> {
    let mut out = Vec::new();
    match item.as_object() {
        Some(map) => check_group(fields, "", "", map, &mut out),
        None => out.push(ValidationError::new("", "keys and values")),
    }
    out
}

/// Each text under `group` that is not [`free_text`], by its dotted key: what a settings
/// section's own type cannot refuse. `group` sits at `key`, where `fields`' keys start.
pub(crate) fn text_errors(fields: &[Field], key: &str, group: &Value) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if let Some(map) = group.as_object() {
        check_group(fields, key, key, map, &mut errors);
    }
    errors.retain(|error| [free_text::ONE_LINE, free_text::TOO_LONG].contains(&&*error.message));
    errors
}

/// A key no Field names.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnknownKey {
    pub key: String,
    /// The known key it resembles.
    pub like: Option<String>,
}

impl UnknownKey {
    /// What is wrong, for an error that names the key itself.
    pub fn message(&self) -> String {
        match &self.like {
            Some(like) => format!("unknown key, did you mean `{like}`?"),
            None => "unknown key".to_owned(),
        }
    }

    pub(crate) fn error(&self) -> ValidationError {
        ValidationError::new(&self.key, self.message()).because(FieldCause::UnknownKey)
    }
}

/// The one of `known` closest to `typed`: at most a third of its letters differ, the groups
/// both sit in not counted.
pub(crate) fn closest<'a>(
    typed: &str,
    known: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    (known.into_iter())
        .filter_map(|name| {
            let (mut own, mut other) = (typed, name);
            while let (Some((group, inner)), Some((same, rest))) =
                (own.split_once('.'), other.split_once('.'))
                && group == same
            {
                (own, other) = (inner, rest);
            }
            let edits = edits(own, other);
            (edits <= own.chars().count().div_ceil(3)).then_some((edits, name))
        })
        .min_by_key(|(edits, _)| *edits)
        .map(|(_, name)| name)
}

/// The Levenshtein distance.
fn edits(from: &str, to: &str) -> usize {
    let to: Vec<char> = to.chars().collect();
    let mut row: Vec<usize> = (0..=to.len()).collect();
    for (index, letter) in from.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], index + 1);
        for (at, other) in to.iter().enumerate() {
            let replaced = diagonal + usize::from(letter != *other);
            diagonal = row[at + 1];
            row[at + 1] = replaced.min(diagonal + 1).min(row[at] + 1);
        }
    }
    row[to.len()]
}

/// Removes from `group` every key `fields` does not name, at any depth, and answers each
/// by its dotted key. `group` sits at `key`, where `fields`' keys start. A Map's keys and an
/// `any` value are the person's own.
pub fn drop_unknown(fields: &[Field], key: &str, group: &mut Value) -> Vec<UnknownKey> {
    let mut dropped = Vec::new();
    drop_in_group(fields, key, key, group, &mut dropped);
    dropped
}

fn drop_in_group(
    fields: &[Field],
    own: &str,
    key: &str,
    group: &mut Value,
    dropped: &mut Vec<UnknownKey>,
) {
    let Value::Object(map) = group else {
        return;
    };
    map.retain(|name, value| {
        let Some(field) = field_of(fields, own, name, value) else {
            let known = (fields.iter())
                .map(|field| field.key.rsplit('.').next().unwrap_or(&field.key))
                .filter(|known| *known != OTHER);
            dropped.push(UnknownKey {
                key: join(key, name),
                like: closest(name, known).map(|known| join(key, known)),
            });
            return false;
        };
        let before = dropped.len();
        field.drop_unknown(&join(key, name), value, dropped);
        // Left empty, a group would replace the default around it instead of filling in
        // from it.
        dropped.len() == before || !value.as_object().is_some_and(Map::is_empty)
    });
}

impl Field {
    fn drop_unknown(&self, key: &str, value: &mut Value, dropped: &mut Vec<UnknownKey>) {
        match (self.shape, value, &self.item) {
            (Shape::Group, value, _) => drop_in_group(&self.fields, &self.key, key, value, dropped),
            (Shape::List, Value::Array(items), Some(item)) => {
                for (index, entry) in items.iter_mut().enumerate() {
                    let at = entry_key(key, index, entry);
                    item.drop_unknown(&at, entry, dropped);
                }
            }
            (Shape::Map, Value::Object(entries), Some(item)) => {
                for (name, entry) in entries {
                    item.drop_unknown(&format!("{key}.{name}"), entry, dropped);
                }
            }
            _ => {}
        }
    }

    /// Whether `value` goes: a Secret field holding what `is_name` refuses.
    fn drop_value(
        &self,
        key: &str,
        value: &mut Value,
        is_name: &dyn Fn(&str) -> bool,
        dropped: &mut Vec<String>,
    ) -> bool {
        match (self.shape, value, &self.item) {
            (Shape::Secret, value, _) => {
                let refused = !value.is_null() && !value.as_str().is_some_and(is_name);
                if refused {
                    dropped.push(key.to_owned());
                }
                refused
            }
            (Shape::Group, value, _) => {
                values_in_group(&self.fields, &self.key, key, value, is_name, dropped);
                false
            }
            (Shape::List, Value::Array(items), Some(item)) => {
                let mut index = 0;
                items.retain_mut(|entry| {
                    let gone = item.drop_value(&format!("{key}.{index}"), entry, is_name, dropped);
                    index += 1;
                    !gone
                });
                false
            }
            (Shape::Map, Value::Object(entries), Some(item)) => {
                entries.retain(|name, entry| {
                    !item.drop_value(&format!("{key}.{name}"), entry, is_name, dropped)
                });
                false
            }
            _ => false,
        }
    }
}

/// Removes from `group` every value a Secret field holds that `is_name` refuses, at any
/// depth, and answers each by its dotted key, as [`drop_unknown`] does. Such a value is
/// most likely a secret typed where its name belongs: nothing may serve or log it.
pub fn drop_secret_values(
    fields: &[Field],
    key: &str,
    group: &mut Value,
    is_name: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut dropped = Vec::new();
    values_in_group(fields, key, key, group, is_name, &mut dropped);
    dropped
}

/// Gives each Secret field of `group` left empty its own name, `<prefix><dotted key>`,
/// while `is_set` says that Secret is set. Left empty is a key left out, `""`,
/// or null where null is not allowed: null on a nullable field is a choice of none. A
/// list's items have no name of their own. `group` sits at `key`, as in
/// [`drop_secret_values`].
pub fn take_own_secrets(
    fields: &[Field],
    key: &str,
    group: &mut Value,
    prefix: &str,
    is_set: &dyn Fn(&SecretName) -> bool,
) {
    let own = Own {
        prefix,
        is_set,
        required: false,
    };
    own_in_group(fields, key, key, group, &own);
}

/// Where [`take_own_secrets`] names a Secret field's own place.
pub(crate) struct Own<'a> {
    pub(crate) prefix: &'a str,
    pub(crate) is_set: &'a dyn Fn(&SecretName) -> bool,
    /// A field that cannot be none names its own place even while that Secret is unset, so
    /// a settings group loads until its Secret is filled on the page.
    pub(crate) required: bool,
}

impl Own<'_> {
    /// `<prefix><key>`, when it is a set Secret's name or `field` must name one.
    fn name(&self, key: &str, field: &Field) -> Option<String> {
        let name = SecretName::try_new(format!("{}{key}", self.prefix)).ok()?;
        let always = self.required && field.required && !field.nullable;
        (always || (self.is_set)(&name)).then(|| name.to_string())
    }
}

pub(crate) fn own_in_group(fields: &[Field], own: &str, key: &str, group: &mut Value, names: &Own) {
    let Value::Object(map) = group else {
        return;
    };
    for field in fields {
        let name = match own {
            "" => field.key.as_str(),
            own => match field
                .key
                .strip_prefix(own)
                .and_then(|k| k.strip_prefix('.'))
            {
                Some(name) => name,
                None => continue,
            },
        };
        let at = join(key, name);
        match map.get_mut(name) {
            Some(value) => field.take_own(&at, value, names),
            None if field.shape == Shape::Secret && name != OTHER => {
                if let Some(secret) = names.name(&at, field) {
                    map.insert(name.to_owned(), Value::String(secret));
                }
            }
            None => {}
        }
    }
    if let Some(other) = fields.iter().find(|field| field.key == join(own, OTHER)) {
        for (name, value) in map.iter_mut() {
            if !fields.iter().any(|field| field.key == join(own, name)) {
                other.take_own(&join(key, name), value, names);
            }
        }
    }
}

impl Field {
    pub(crate) fn take_own(&self, key: &str, value: &mut Value, names: &Own) {
        match (self.shape, &self.item) {
            (Shape::Secret, _) => {
                let empty = value == "" || (value.is_null() && !self.nullable);
                if let Some(secret) = names.name(key, self).filter(|_| empty) {
                    *value = Value::String(secret);
                }
            }
            (Shape::Group, _) => {
                own_in_group(&self.fields, &self.key, key, value, names);
            }
            (Shape::Map, Some(item)) => {
                for (name, entry) in value.as_object_mut().into_iter().flatten() {
                    item.take_own(&format!("{key}.{name}"), entry, names);
                }
            }
            _ => {}
        }
    }
}

fn values_in_group(
    fields: &[Field],
    own: &str,
    key: &str,
    group: &mut Value,
    is_name: &dyn Fn(&str) -> bool,
    dropped: &mut Vec<String>,
) {
    let Value::Object(map) = group else {
        return;
    };
    map.retain(|name, value| {
        field_of(fields, own, name, value)
            .is_none_or(|field| !field.drop_value(&join(key, name), value, is_name, dropped))
    });
}

/// The last segment of the Field for keys a group takes beside its named ones, from the
/// schema's `additionalProperties`: a Tracker's `api_key`, which its Adapter names.
const OTHER: &str = "*";

/// The Field `name` holds its value under. A switch, a list or a group is never a value of
/// [`OTHER`]'s, so its key is unknown.
fn field_of<'a>(fields: &'a [Field], own: &str, name: &str, value: &Value) -> Option<&'a Field> {
    let at = |name: &str| fields.iter().find(|field| field.key == join(own, name));
    at(name).filter(|_| name != OTHER).or_else(|| {
        let one = value.is_null() || value.is_string() || value.is_number();
        at(OTHER).filter(|_| one)
    })
}

fn join(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_owned()
    } else {
        format!("{at}.{name}")
    }
}

/// `fields`' keys sit under `own` (their own Field keys), and `key` is where this group is
/// in the value being checked.
fn check_group(
    fields: &[Field],
    own: &str,
    key: &str,
    map: &Map<String, Value>,
    out: &mut Vec<ValidationError>,
) {
    for child in fields {
        let name = if own.is_empty() {
            child.key.as_str()
        } else {
            child
                .key
                .strip_prefix(&format!("{own}."))
                .unwrap_or(&child.key)
        };
        let at = if key.is_empty() {
            name.to_owned()
        } else {
            format!("{key}.{name}")
        };
        match map.get(name) {
            Some(value) => child.check(&at, value, out),
            None if child.required => out.push(ValidationError::new(at, "required")),
            None => {}
        }
    }
    for (name, value) in map {
        let named = fields.iter().any(|field| field.key == join(own, name));
        if !named && let Some(other) = field_of(fields, own, name, value) {
            other.check(&join(key, name), value, out);
        }
    }
}

/// The Fields of `schema`'s properties under `prefix`, `$ref`s resolved against
/// `definitions`. `defaults` gives the default of each key by path, as a settings
/// section's `Default` does; without it, the schema's own `default`s.
pub fn fields_of(
    schema: &Value,
    definitions: &Map<String, Value>,
    prefix: &str,
    defaults: Option<&Value>,
) -> Vec<Field> {
    Walker { definitions }.properties(schema, prefix, defaults, 0)
}

struct Walker<'a> {
    definitions: &'a Map<String, Value>,
}

/// Deeper than any type here nests; it only guards against a recursive `$ref`.
const MAX_DEPTH: usize = 12;

impl Walker<'_> {
    fn resolve<'s>(&'s self, schema: &'s Value) -> (&'s Value, Option<&'s str>) {
        let name = schema
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|r| r.strip_prefix("#/$defs/"));
        match name.and_then(|name| self.definitions.get(name).map(|s| (s, name))) {
            Some((target, name)) => (target, Some(name)),
            None => (schema, None),
        }
    }

    fn properties(
        &self,
        schema: &Value,
        prefix: &str,
        defaults: Option<&Value>,
        depth: usize,
    ) -> Vec<Field> {
        let (schema, _) = self.resolve(schema);
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            return Vec::new();
        };
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        // serde_json's map sorts keys; a type names its order in `x-order`.
        let order: Vec<&str> = schema
            .get("x-order")
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut properties: Vec<(&String, &Value)> = properties.iter().collect();
        properties
            .sort_by_key(|(name, _)| order.iter().position(|n| n == name).unwrap_or(order.len()));
        properties
            .into_iter()
            .map(|(name, property)| {
                let key = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                let default = match defaults {
                    Some(defaults) => defaults.get(name).cloned(),
                    None => property.get("default").cloned(),
                };
                let mut field = self.field(property, key, default, depth + 1);
                // The property's own, never its type's: a type's doc is about the type. A doc
                // comment's line breaks are only wrapping; a blank line starts a paragraph.
                field.description = property
                    .get("description")
                    .and_then(Value::as_str)
                    .map(paragraphs);
                field.required = required.contains(&name.as_str());
                field.code = property.get("x-code") == Some(&Value::Bool(true));
                if let Some(example) = property.get("examples").and_then(|e| e.get(0)) {
                    field.set_example(example);
                }
                field
            })
            .chain(
                schema
                    .get("additionalProperties")
                    .filter(|a| a.is_object())
                    .map(|other| {
                        let key = if prefix.is_empty() {
                            OTHER.to_owned()
                        } else {
                            format!("{prefix}.{OTHER}")
                        };
                        let mut field = self.field(other, key, None, depth + 1);
                        field.description =
                            (other.get("description").and_then(Value::as_str)).map(paragraphs);
                        field
                    }),
            )
            .collect()
    }

    fn field(&self, schema: &Value, key: String, default: Option<Value>, depth: usize) -> Field {
        let mut field = self.read(schema, key, default, depth);
        field.expects = field.wording();
        if field.shape == Shape::Integer {
            field.hold_in(self.resolve(schema).0);
        }
        field.example = field.shape_example().map(str::to_owned);
        field
    }

    fn read(&self, schema: &Value, key: String, default: Option<Value>, depth: usize) -> Field {
        let mut field = Field {
            key,
            description: None,
            shape: Shape::Any,
            nullable: false,
            required: false,
            default,
            choices: Vec::new(),
            choice_names: Vec::new(),
            minimum: None,
            maximum: None,
            pattern: None,
            fields: Vec::new(),
            item: None,
            restarts: None,
            expects: String::new(),
            example: None,
            code: false,
        };
        if depth > MAX_DEPTH {
            return field;
        }
        let mut schema = schema;
        // `Option<T>`: `anyOf: [T, {type: null}]`.
        if let Some(Value::Array(branches)) = schema.get("anyOf") {
            let (null, other): (Vec<&Value>, Vec<&Value>) = branches
                .iter()
                .partition(|b| b.get("type").and_then(Value::as_str) == Some("null"));
            if !null.is_empty() && other.len() == 1 {
                field.nullable = true;
                schema = other[0];
            } else {
                return field;
            }
        }
        // A key's own bounds sit beside its type's `$ref`.
        let bounds = schema;
        let (schema, name) = self.resolve(schema);
        if name == Some("SecretName") {
            field.shape = Shape::Secret;
            return field;
        }
        if name == Some("ProfileId") {
            field.shape = Shape::Profile;
            return field;
        }
        if name == Some("MediaPathId") {
            field.shape = Shape::MediaPath;
            return field;
        }
        let written = match name {
            Some("Span") => Some(Shape::Span),
            Some("Size") => Some(Shape::Size),
            Some("Rate") => Some(Shape::Rate),
            Some("SizePer") => Some(Shape::SizePer),
            Some("Percent") => Some(Shape::Percent),
            Some("Frequency") => Some(Shape::Frequency),
            _ => None,
        };
        if let Some(shape) = written {
            field.shape = shape;
            field.minimum = bounds.get("minimum").and_then(Value::as_f64);
            field.maximum = bounds.get("maximum").and_then(Value::as_f64);
            return field;
        }
        let mut types: Vec<&str> = match schema.get("type") {
            Some(Value::String(t)) => vec![t.as_str()],
            Some(Value::Array(t)) => t.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if types.contains(&"null") {
            field.nullable = true;
            types.retain(|t| *t != "null");
        }
        if let Some(choices) = choices(schema) {
            field.shape = Shape::Choice;
            field.choices = choices;
            field.choice_names = choice_names(schema);
            return field;
        }
        field.minimum = schema.get("minimum").and_then(Value::as_f64);
        field.maximum = schema.get("maximum").and_then(Value::as_f64);
        match types.as_slice() {
            ["string"] => {
                field.shape = Shape::Text;
                field.pattern = schema
                    .get("pattern")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            ["integer"] => field.shape = Shape::Integer,
            ["number"] => field.shape = Shape::Number,
            ["boolean"] => field.shape = Shape::Switch,
            ["array"] => {
                field.shape = Shape::List;
                let item = schema.get("items").unwrap_or(&Value::Null);
                field.item = Some(Box::new(self.field(item, String::new(), None, depth + 1)));
            }
            ["object"] => {
                let entries = schema
                    .get("additionalProperties")
                    .filter(|a| a.is_object())
                    .or_else(|| {
                        schema
                            .get("patternProperties")
                            .and_then(Value::as_object)
                            .and_then(|p| p.values().next())
                    });
                if schema.get("properties").is_some() {
                    field.shape = Shape::Group;
                    let defaults = field.default.clone();
                    field.fields = self.properties(schema, &field.key, defaults.as_ref(), depth);
                    // A nested type's own defaults fill what the parent's leaves out.
                    for (child, own) in field
                        .fields
                        .iter_mut()
                        .zip(self.properties(schema, &field.key, None, depth))
                    {
                        if child.default.is_none() {
                            child.default = own.default;
                        }
                    }
                } else if let Some(entries) = entries {
                    field.shape = Shape::Map;
                    field.item = Some(Box::new(self.field(
                        entries,
                        String::new(),
                        None,
                        depth + 1,
                    )));
                }
            }
            _ => {}
        }
        field
    }
}

impl Field {
    /// A list's or map's first entry is its item's example; a group's names its keys'.
    fn set_example(&mut self, example: &Value) {
        let mut entries = (example.as_array().into_iter().flatten())
            .chain(example.as_object().into_iter().flat_map(|map| map.values()));
        if let (Some(item), Some(first)) = (&mut self.item, entries.next()) {
            item.set_example(first);
        }
        match example {
            Value::String(text) if self.typed() => self.example = Some(text.clone()),
            _ => {}
        }
        if let Some(values) = example.as_object() {
            for child in &mut self.fields {
                let name = child.key.rsplit('.').next().unwrap_or_default();
                if let Some(value) = values.get(name) {
                    child.set_example(value);
                }
            }
        }
    }
}

/// The values of a string enum: `enum`, or `oneOf` of `const`s and `enum`s.
fn choices(schema: &Value) -> Option<Vec<String>> {
    let strings = |values: &Value| -> Option<Vec<String>> {
        values
            .as_array()?
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    if let Some(values) = schema.get("enum") {
        return strings(values);
    }
    let branches = schema.get("oneOf")?.as_array()?;
    let mut out = Vec::new();
    for branch in branches {
        if let Some(value) = branch.get("const").and_then(Value::as_str) {
            out.push(value.to_owned());
        } else {
            out.extend(strings(branch.get("enum")?)?);
        }
    }
    Some(out)
}

/// Each `oneOf` branch's `title`, when every branch is one `const` with a title.
fn choice_names(schema: &Value) -> Vec<String> {
    let branches = schema.get("oneOf").and_then(Value::as_array);
    let titles = branches.and_then(|branches| {
        (branches.iter())
            .map(|branch| branch.get("const").and(branch.get("title"))?.as_str())
            .map(|title| title.map(str::to_owned))
            .collect::<Option<Vec<String>>>()
    });
    titles.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_each_shape() {
        let schema = json!({
            "properties": {
                "name": {"type": "string", "default": "bird", "description": "What it is\ncalled.\n\nFor\nagents."},
                "port": {"type": "integer", "minimum": 0, "maximum": 255},
                "ratio": {"type": ["number", "null"]},
                "on": {"type": "boolean"},
                "mode": {"oneOf": [{"const": "a"}, {"enum": ["b", "c"]}]},
                "key": {"anyOf": [{"$ref": "#/$defs/SecretName"}, {"type": "null"}]},
                "profile": {"anyOf": [{"$ref": "#/$defs/ProfileId"}, {"type": "null"}]},
                "media_path": {"$ref": "#/$defs/MediaPathId"},
                "every": {"$ref": "#/$defs/Span"},
                "hosts": {"type": "array", "items": {"type": "string"}},
                "access": {"type": "object", "additionalProperties": {"$ref": "#/$defs/SecretName"}},
                "limit": {"$ref": "#/$defs/Limit", "default": {"burst": 5}},
                "when": {"oneOf": [{"type": "object", "properties": {"every": {}}}]}
            },
            "required": ["name"]
        });
        let definitions = json!({
            "SecretName": {"type": "string"},
            "ProfileId": {"type": "string"},
            "MediaPathId": {"type": "string"},
            "Span": {"type": "string"},
            "Limit": {"type": "object", "properties": {"burst": {"type": "integer"}}}
        });
        let definitions = definitions.as_object().unwrap();
        let fields = fields_of(&schema, definitions, "s", None);
        let by_key = |key: &str| fields.iter().find(|f| f.key == key).unwrap();
        assert_eq!(by_key("s.name").shape, Shape::Text);
        assert!(by_key("s.name").required, "listed in required");
        assert_eq!(
            by_key("s.name").description.as_deref(),
            Some("What it is called.\n\nFor agents.")
        );
        assert_eq!(by_key("s.port").description, None);
        assert_eq!(by_key("s.name").default, Some(json!("bird")));
        assert_eq!(by_key("s.port").maximum, Some(255.0));
        assert!(by_key("s.ratio").nullable, "type with null");
        assert_eq!(by_key("s.on").shape, Shape::Switch);
        assert_eq!(by_key("s.mode").choices, ["a", "b", "c"]);
        assert_eq!(by_key("s.key").shape, Shape::Secret);
        assert!(by_key("s.key").nullable, "Option<Secret>");
        assert_eq!(by_key("s.profile").shape, Shape::Profile);
        assert!(by_key("s.profile").nullable, "Option<ProfileId>");
        assert_eq!(by_key("s.media_path").shape, Shape::MediaPath);
        assert_eq!(by_key("s.every").shape, Shape::Span);
        assert_eq!(by_key("s.hosts").item.as_ref().unwrap().shape, Shape::Text);
        assert_eq!(by_key("s.access").shape, Shape::Map);
        let limit = by_key("s.limit");
        assert_eq!(limit.shape, Shape::Group);
        assert_eq!(limit.fields[0].key, "s.limit.burst");
        assert_eq!(limit.fields[0].default, Some(json!(5)));
        assert_eq!(by_key("s.when").shape, Shape::Any);
        assert!(by_key("s.mode").choice_names.is_empty(), "no titles");
    }

    /// A choice's name comes from its schema, so every reader of `settings_get` sees it.
    #[test]
    fn a_choice_titled_in_the_schema_is_served_by_name() {
        let schema = json!({ "properties": { "language": { "oneOf": [
            { "const": "portuguese_br", "title": "Portuguese (Brazil)" },
            { "const": "english", "title": "English" },
        ]}}});
        let fields = fields_of(&schema, &Map::new(), "s", None);
        assert_eq!(fields[0].choices, ["portuguese_br", "english"]);
        assert_eq!(fields[0].choice_names, ["Portuguese (Brazil)", "English"]);
    }

    #[test]
    fn a_levels_columns_read_as_its_summary_does() {
        let schema = schemars::schema_for!(bowerbird_core::Level).to_value();
        let keys: Vec<String> = fields_of(&schema, &Map::new(), "", None)
            .into_iter()
            .map(|field| field.key)
            .collect();
        assert_eq!(
            keys,
            [
                "resolution",
                "remux_only",
                "min",
                "max",
                "target",
                "prefer_hdr"
            ]
        );
    }

    #[test]
    fn errors_name_the_nested_key_in_the_fields_words() {
        let schema = json!({
            "required": ["name"],
            "properties": {
                "name": {"type": "string"},
                "port": {"type": ["integer", "null"], "minimum": 1},
                "hosts": {
                    "type": "object",
                    "additionalProperties": {
                        "type": "object",
                        "properties": {"weight": {"type": "integer", "maximum": 9}},
                    },
                },
            },
        });
        let fields = fields_of(&schema, &Map::new(), "", None);
        let errors = |item: Value| -> Vec<(String, String)> {
            item_errors(&fields, &item)
                .into_iter()
                .map(|e| (e.field, e.message))
                .collect()
        };
        let pair = |field: &str, message: &str| (field.to_owned(), message.to_owned());
        assert_eq!(errors(json!({"name": "a", "port": null})), []);
        assert_eq!(errors(json!({})), [pair("name", "required")]);
        assert_eq!(errors(json!({"name": null})), [pair("name", "required")]);
        assert_eq!(errors(json!({"name": ""})), [pair("name", "required")]);
        assert_eq!(
            errors(json!({"name": "a", "port": 1.5})),
            [pair("port", "a whole number, at least 1")]
        );
        assert_eq!(
            errors(json!({"name": "a", "hosts": {"h": {"weight": 10}}})),
            [pair("hosts.h.weight", "a whole number, at most 9")]
        );
    }

    #[test]
    fn a_whole_number_past_its_type_is_told_the_bound_it_passed() {
        #[derive(schemars::JsonSchema)]
        #[allow(dead_code, reason = "only its schema is read")]
        struct Item {
            points: i32,
            at_once: Option<u32>,
        }
        let schema = schemars::schema_for!(Item).to_value();
        let fields = fields_of(&schema, &Map::new(), "", None);
        let refused = |item: Value| -> Vec<String> {
            (item_errors(&fields, &item).into_iter())
                .map(|error| error.message)
                .collect()
        };
        let largest = json!({"points": i32::MAX, "at_once": u32::MAX});
        assert_eq!(refused(largest), [""; 0]);
        for (points, bound) in [
            (i64::from(i32::MAX) + 1, i32::MAX),
            (i64::from(i32::MIN) - 1, i32::MIN),
        ] {
            let said = refused(json!({"points": points}));
            assert!(said[0].contains(&bound.to_string()), "{said:?}");
        }
        let said = refused(json!({"points": 1, "at_once": u64::from(u32::MAX) + 1}));
        assert!(said[0].contains(&u32::MAX.to_string()), "{said:?}");
        let said = refused(json!({"points": "abc"}));
        assert!(!said[0].contains(&i32::MAX.to_string()), "{said:?}");
    }

    #[test]
    fn a_length_of_time_past_a_bound_is_told_that_bound() {
        #[derive(schemars::JsonSchema)]
        #[allow(dead_code, reason = "only its schema is read")]
        struct Item {
            #[schemars(extend("minimum" = 10, "maximum" = 300))]
            wait: Span,
        }
        let schema = schemars::schema_for!(Item).to_value();
        let definitions = schema["$defs"].as_object().cloned().unwrap_or_default();
        let fields = fields_of(&schema, &definitions, "", None);
        for (wait, bound) in [
            ("9s", Some("10 secs")),
            ("10s", None),
            ("5m", None),
            ("5m1s", Some("5 mins")),
        ] {
            let said = item_errors(&fields, &json!({"wait": wait}));
            assert_eq!(said.len(), usize::from(bound.is_some()), "{wait}: {said:?}");
            assert!(
                said.iter()
                    .all(|error| error.message.contains(bound.unwrap()))
            );
        }
    }

    #[test]
    fn a_written_field_refuses_a_number_in_its_words() {
        let schema = schemars::schema_for!(bowerbird_core::Profile).to_value();
        let definitions = schema["$defs"].as_object().cloned().unwrap_or_default();
        let fields = fields_of(&schema, &definitions, "", None);
        let errors = |item: Value| -> Vec<(String, String)> {
            item_errors(&fields, &item)
                .into_iter()
                .map(|e| (e.field, e.message))
                .collect()
        };
        assert_eq!(
            errors(json!({"tolerance": 10, "levels": [{"resolution": "any", "min": "2GB"}]})),
            [
                ("levels.0.min".to_owned(), Rate::EXPECTS.to_owned()),
                ("tolerance".to_owned(), Percent::EXPECTS.to_owned()),
            ]
        );
        assert_eq!(
            errors(json!({"tolerance": "10%", "levels": [{"resolution": "any", "min": "2GB/h"}]})),
            []
        );
    }

    #[test]
    fn a_key_the_schema_leaves_open_reads_as_its_other_field() {
        let schema = json!({
            "properties": {"adapter": {"type": "string"}, "on": {"type": "boolean"}},
            "additionalProperties": {"$ref": "#/$defs/SecretName", "description": "A sign-in\nvalue."}
        });
        let definitions = json!({"SecretName": {"type": "string"}});
        let fields = fields_of(&schema, definitions.as_object().unwrap(), "", None);
        let other = fields.last().unwrap();
        assert_eq!((other.key.as_str(), other.shape), ("*", Shape::Secret));
        assert_eq!(other.description.as_deref(), Some("A sign-in value."));

        let refused: Vec<String> = (item_errors(&fields, &json!({"adapter": "a", "api_key": 7})))
            .into_iter()
            .map(|e| e.field)
            .collect();
        assert_eq!(refused, ["api_key"], "under the key it was given");

        let mut item = json!({
            "adapter": "a", "api_key": "tracker.a.api_key", "password": "typed here",
            "username": "", "url": {"old": 1}, "feed": true
        });
        let mut dropped = drop_unknown(&fields, "", &mut item);
        dropped.sort();
        let dropped: Vec<&str> = dropped.iter().map(|unknown| unknown.key.as_str()).collect();
        assert_eq!(
            dropped,
            ["feed", "url"],
            "a group and a switch are no secret's name"
        );

        let named = |name: &str| name.starts_with("tracker.a.");
        assert_eq!(
            drop_secret_values(&fields, "", &mut item, &named),
            ["password", "username"]
        );

        item["username"] = json!("");
        take_own_secrets(&fields, "", &mut item, "tracker.a.", &|_| true);
        assert_eq!(
            item,
            json!({
                "adapter": "a", "api_key": "tracker.a.api_key", "username": "tracker.a.username"
            }),
            "a key left empty takes its own secret; none is made up"
        );
    }
}
