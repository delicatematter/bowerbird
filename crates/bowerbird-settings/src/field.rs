use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

bowerbird_core::text_enum! {
    /// What a Field holds, and so which input edits it.
    pub enum Shape ("field shape") {
        Text = "text",
        Integer = "integer",
        Number = "number",
        Switch = "switch",
        /// One of `choices`.
        Choice = "choice",
        /// A Secret's name; never its value.
        Secret = "secret",
        /// A Profile's id, one of profile_list's.
        Profile = "profile",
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

/// One key of a settings section or a Config kind, read from its JSON Schema, so a page
/// draws an input for it without naming the key.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Field {
    /// The YAML key, dotted from the section (`http.indexer_rate_limit.burst`) or the
    /// item (`naming.file`). Empty for a List's or Map's `item`.
    pub key: String,
    /// What Bowerbird does with the value, from the field's doc comment; the form's tooltip.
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
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    /// A regular expression a `text` value matches.
    pub pattern: Option<String>,
    /// For `group`.
    pub fields: Vec<Field>,
    /// For `list` and `map`.
    pub item: Option<Box<Field>>,
    /// Why no operation changes it; absent when one can.
    pub locked: Option<String>,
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
        properties
            .iter()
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
                // comment's line breaks are only wrapping.
                field.description = property
                    .get("description")
                    .and_then(Value::as_str)
                    .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
                field.required = required.contains(&name.as_str());
                field
            })
            .collect()
    }

    fn field(&self, schema: &Value, key: String, default: Option<Value>, depth: usize) -> Field {
        let mut field = Field {
            key,
            description: None,
            shape: Shape::Any,
            nullable: false,
            required: false,
            default,
            choices: Vec::new(),
            minimum: None,
            maximum: None,
            pattern: None,
            fields: Vec::new(),
            item: None,
            locked: None,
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
        let (schema, name) = self.resolve(schema);
        if name == Some("SecretName") {
            field.shape = Shape::Secret;
            return field;
        }
        if name == Some("ProfileId") {
            field.shape = Shape::Profile;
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_each_shape() {
        let schema = json!({
            "properties": {
                "name": {"type": "string", "default": "bird", "description": "What it is\ncalled."},
                "port": {"type": "integer", "minimum": 0, "maximum": 255},
                "ratio": {"type": ["number", "null"]},
                "on": {"type": "boolean"},
                "mode": {"oneOf": [{"const": "a"}, {"enum": ["b", "c"]}]},
                "key": {"anyOf": [{"$ref": "#/$defs/SecretName"}, {"type": "null"}]},
                "profile": {"anyOf": [{"$ref": "#/$defs/ProfileId"}, {"type": "null"}]},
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
            "Limit": {"type": "object", "properties": {"burst": {"type": "integer"}}}
        });
        let definitions = definitions.as_object().unwrap();
        let fields = fields_of(&schema, definitions, "s", None);
        let by_key = |key: &str| fields.iter().find(|f| f.key == key).unwrap();
        assert_eq!(by_key("s.name").shape, Shape::Text);
        assert!(by_key("s.name").required, "listed in required");
        assert_eq!(
            by_key("s.name").description.as_deref(),
            Some("What it is called.")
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
        assert_eq!(by_key("s.hosts").item.as_ref().unwrap().shape, Shape::Text);
        assert_eq!(by_key("s.access").shape, Shape::Map);
        let limit = by_key("s.limit");
        assert_eq!(limit.shape, Shape::Group);
        assert_eq!(limit.fields[0].key, "s.limit.burst");
        assert_eq!(limit.fields[0].default, Some(json!(5)));
        assert_eq!(by_key("s.when").shape, Shape::Any);
    }
}
