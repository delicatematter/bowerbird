//! Variables: what an Adapter asks of each Tracker that uses it, so one Adapter serves many.

use std::collections::BTreeMap;

use bowerbird_core::{SecretMarker, ValidationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tracker_config::{OWN_KEYS, Tracker};

/// A value each tracker using the adapter fills in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "label", "help", "secret", "optional", "found", "choices", "default", "example"]))]
pub struct Variable {
    /// Its key in the script and on the tracker.
    ///
    /// Lowercase letters, digits and `_`. The script reads `feed.variables.<name>`. A tracker sets a
    /// secret one as `<name>`, any other as `variables.<name>`.
    #[schemars(example = &"key_header")]
    pub name: String,
    /// What a tracker's page calls it.
    #[schemars(example = "Key Header Name")]
    pub label: String,
    /// One line of help.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "The header the site reads its key from.")]
    pub help: Option<String>,
    /// A key or password, kept as a secret.
    ///
    /// The script gets a marker, never the value.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    /// A tracker may leave it out.
    ///
    /// The script then gets `()`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// The site tells it, so no tracker's page asks for it.
    ///
    /// `capabilities_request` asks the site, and `parse` gives the value under `found`. Until the
    /// site answers, the tracker's own value holds, else `default`, which it needs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub found: bool,
    /// The only values it takes.
    ///
    /// A tracker's page offers them in a list. Never for a secret one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["header", "query"])]
    pub choices: Vec<String>,
    /// The value when a tracker sets none.
    ///
    /// Never for a secret one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// A value of the right form.
    ///
    /// A tracker's empty field shows it, and `adapter_check` runs with it. Needed when a plain
    /// variable has no `default` or `choices` and is not optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "X-Api-Key")]
    pub example: Option<String>,
}

/// What a Script's functions get as `variables`: by name, `None` for an optional one unset.
pub(crate) type Variables = BTreeMap<String, Option<String>>;

/// The secret variable a sign-in form's user name goes in. A Script may read its value in an
/// answer: a site shows it to its members, and a short one is part of other words.
pub(crate) const USERNAME: &str = "username";

const ONE_LINE: &str = "one line of text";

fn one_line(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains(char::is_control)
}

/// Lowercase letters, digits and `_`.
pub(crate) fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && (name.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(crate) const PLAIN_NAME: &str = "lowercase letters, digits and _, e.g. api_key";

impl Variable {
    fn required(&self) -> bool {
        !self.optional && self.default.is_none()
    }

    fn takes(&self, value: &str) -> bool {
        self.choices.is_empty() || self.choices.iter().any(|choice| choice == value)
    }

    /// What a Script gets for a secret one that is set.
    fn marker(&self) -> String {
        SecretMarker::new(&self.name).to_string()
    }
}

/// What is wrong with a header's `variables`.
pub(crate) fn validate(variables: &[Variable]) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    for (index, variable) in variables.iter().enumerate() {
        let mut refuse = |field: &str, message: String| {
            errors.push(ValidationError::new(
                format!("variables.{index}.{field}"),
                message,
            ));
        };
        let name = &variable.name;
        if !plain_name(name) {
            refuse("name", PLAIN_NAME.to_owned());
        } else if OWN_KEYS.contains(&name.as_str()) {
            refuse(
                "name",
                format!("a tracker has its own `{name}`: use another name"),
            );
        } else if variables[..index].iter().any(|other| other.name == *name) {
            refuse("name", "another variable has this name".to_owned());
        }
        let texts = [
            ("label", Some(&variable.label)),
            ("help", variable.help.as_ref()),
            ("default", variable.default.as_ref()),
            ("example", variable.example.as_ref()),
        ];
        for (field, text) in texts {
            if text.is_some_and(|text| !one_line(text)) {
                refuse(field, ONE_LINE.to_owned());
            }
        }
        for (at, choice) in variable.choices.iter().enumerate() {
            if !one_line(choice) || variable.choices[..at].contains(choice) {
                refuse("choices", "each one line of text, none twice".to_owned());
                break;
            }
        }
        if variable.secret && !variable.choices.is_empty() {
            refuse("choices", "a secret variable has no choices".to_owned());
        }
        for (field, text) in [
            ("default", &variable.default),
            ("example", &variable.example),
        ] {
            if text.as_ref().is_some_and(|text| !variable.takes(text)) {
                refuse(field, "one of `choices`".to_owned());
            }
        }
        if variable.default.is_some() && variable.secret {
            refuse("default", "a secret variable has no default".to_owned());
        } else if variable.default.is_some() && variable.optional {
            refuse(
                "default",
                "one with a default is never unset: drop `optional`".to_owned(),
            );
        }
        if variable.found && variable.default.is_none() {
            refuse("default", "for when the site does not say".to_owned());
        }
        let shown = variable.example.is_some() || !variable.choices.is_empty();
        if variable.required() && !variable.secret && !shown {
            refuse(
                "example",
                "a value of the right form, e.g. X-Api-Key".to_owned(),
            );
        }
    }
    errors
}

/// What `tracker` lacks of `variables`, or sets that is none of them. No message holds a value:
/// what was typed may be a secret.
pub(crate) fn tracker_errors(variables: &[Variable], tracker: &Tracker) -> Vec<ValidationError> {
    let plain = |name: &str| variables.iter().find(|v| !v.secret && v.name == name);
    let mut errors = Vec::new();
    for variable in variables {
        let name = &variable.name;
        if variable.secret {
            if variable.required() && !tracker.access.contains_key(name) {
                errors.push(ValidationError::new(
                    name.clone(),
                    "The adapter needs a secret here. Name one.",
                ));
            }
            continue;
        }
        let message = match tracker.variables.get(name) {
            Some(value) if one_line(value) && variable.takes(value) => continue,
            Some(_) if !variable.choices.is_empty() => String::new(),
            Some(_) => ONE_LINE.to_owned(),
            None if variable.required() => "the adapter needs it".to_owned(),
            None => continue,
        };
        let form = match (&variable.example, variable.choices.join(", ")) {
            (_, choices) if !choices.is_empty() => format!("one of {choices}"),
            (Some(example), _) => format!("e.g. {example}"),
            (None, _) => String::new(),
        };
        let said: Vec<String> = ([message, form].into_iter())
            .filter(|part| !part.is_empty())
            .collect();
        errors.push(ValidationError::new(
            format!("variables.{name}"),
            said.join(", "),
        ));
    }
    let unknown = (tracker.variables.keys()).filter(|name| plain(name).is_none());
    errors.extend(unknown.map(|name| {
        let secret = variables.iter().any(|v| v.secret && v.name == *name);
        let message = if secret {
            "a secret variable: name its secret beside `url`, not under `variables`"
        } else {
            "the adapter has no such variable"
        };
        ValidationError::new(format!("variables.{name}"), message)
    }));
    errors
}

/// `tracker`'s values for `variables`, each secret one as its marker.
pub(crate) fn of_tracker(variables: &[Variable], tracker: &Tracker) -> Variables {
    (variables.iter())
        .map(|variable| {
            let name = &variable.name;
            let value = if variable.secret {
                (tracker.access.contains_key(name)).then(|| variable.marker())
            } else {
                (tracker.variables.get(name).or(variable.default.as_ref())).cloned()
            };
            (name.clone(), value)
        })
        .collect()
}

/// `values` with what the site told in place of each `found` one. A value the header does not take
/// is left out.
pub(crate) fn with_found(
    variables: &[Variable],
    mut values: Variables,
    found: &BTreeMap<String, String>,
) -> Variables {
    for variable in variables.iter().filter(|variable| variable.found) {
        match found.get(&variable.name) {
            Some(value) if one_line(value) && variable.takes(value) => {
                values.insert(variable.name.clone(), Some(value.clone()));
            }
            Some(_) => tracing::warn!(variable = variable.name, "found a value it does not take"),
            None => {}
        }
    }
    values
}

/// Values for a run on a recorded answer, which has no Tracker: each default, else its example,
/// else its first choice.
/// Every secret one is set.
pub(crate) fn recorded(variables: &[Variable]) -> Variables {
    (variables.iter())
        .map(|variable| {
            let value = if variable.secret {
                Some(variable.marker())
            } else {
                (variable.default.iter())
                    .chain(&variable.example)
                    .chain(&variable.choices)
                    .next()
                    .cloned()
            };
            (variable.name.clone(), value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn variables(json: Value) -> Vec<Variable> {
        serde_json::from_value(json).unwrap()
    }

    fn said(errors: Vec<ValidationError>) -> Vec<String> {
        (errors.into_iter())
            .map(|error| format!("{}: {}", error.field, error.message))
            .collect()
    }

    /// A key, the header it goes in, a path with a default, an optional passkey and a choice.
    fn five() -> Vec<Variable> {
        variables(json!([
            {"name": "api_key", "label": "API Key", "secret": true},
            {"name": "key_header", "label": "Key Header Name", "example": "X-Api-Key"},
            {"name": "path", "label": "Path", "default": "api"},
            {"name": "passkey", "label": "Passkey", "secret": true, "optional": true},
            {"name": "key_in", "label": "Key In", "choices": ["header", "query"]},
        ]))
    }

    fn tracker(more: Value) -> Tracker {
        let mut body = json!({"url": "https://tracker.example/", "adapter": "a"});
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        serde_json::from_value(body).unwrap()
    }

    #[test]
    fn a_header_refuses_a_variable_no_tracker_could_fill() {
        assert_eq!(said(validate(&five())), Vec::<String>::new());
        let wrong = variables(json!([
            {"name": "Api-Key", "label": "Key", "secret": true},
            {"name": "rate_limit", "label": "Limit", "secret": true},
            {"name": "key", "label": " ", "secret": true, "default": "x"},
            {"name": "key", "label": "Key", "optional": true, "default": "a\nb"},
            {"name": "header", "label": "Header"},
            {"name": "a", "label": "A", "secret": true, "choices": ["x"]},
            {"name": "b", "label": "B", "choices": ["x", "x"], "default": "y"},
        ]));
        assert_eq!(
            said(validate(&wrong)),
            [
                "variables.0.name: lowercase letters, digits and _, e.g. api_key",
                "variables.1.name: a tracker has its own `rate_limit`: use another name",
                "variables.2.label: one line of text",
                "variables.2.default: a secret variable has no default",
                "variables.3.name: another variable has this name",
                "variables.3.default: one line of text",
                "variables.3.default: one with a default is never unset: drop `optional`",
                "variables.4.example: a value of the right form, e.g. X-Api-Key",
                "variables.5.choices: a secret variable has no choices",
                "variables.6.choices: each one line of text, none twice",
                "variables.6.default: one of `choices`",
            ]
        );
    }

    #[test]
    fn a_tracker_gives_what_its_adapter_needs_and_nothing_else() {
        let errors = |more: Value| said(tracker_errors(&five(), &tracker(more)));
        assert_eq!(
            errors(json!({})),
            [
                "api_key: The adapter needs a secret here. Name one.",
                "variables.key_header: the adapter needs it, e.g. X-Api-Key",
                "variables.key_in: the adapter needs it, one of header, query",
            ]
        );
        assert_eq!(
            errors(
                json!({"api_key": "k", "variables": {"key_header": "X-Key", "key_in": "query"}})
            ),
            Vec::<String>::new()
        );
        // A Secret the Adapter does not read is let stand; a plain value is not.
        let typed = json!({"api_key": "k", "cookie": "c", "variables": {
            "key_header": " ", "key_in": "s3cr3t", "passkey": "s3cr3t", "zone": "s3cr3t",
        }});
        assert_eq!(
            errors(typed),
            [
                "variables.key_header: one line of text, e.g. X-Api-Key",
                "variables.key_in: one of header, query",
                "variables.passkey: a secret variable: name its secret beside `url`, not under `variables`",
                "variables.zone: the adapter has no such variable",
            ]
        );
    }

    #[test]
    fn a_script_gets_plain_values_defaults_markers_and_nothing_for_an_unset_one() {
        let given = tracker(
            json!({"api_key": "k", "variables": {"key_header": "X-Key", "key_in": "query"}}),
        );
        let expected = |passkey: Value, header: &str, key_in: &str| {
            json!({"api_key": "⟦access:api_key⟧", "key_header": header, "path": "api",
                   "passkey": passkey, "key_in": key_in})
        };
        assert_eq!(
            json!(of_tracker(&five(), &given)),
            expected(Value::Null, "X-Key", "query")
        );
        assert_eq!(
            json!(recorded(&five())),
            expected(json!("⟦access:passkey⟧"), "X-Api-Key", "header")
        );
    }
}
