use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

/// One field that differs. Objects are compared key by key; arrays and scalars whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct FieldDiff {
    /// Dotted path inside the item; empty for a created or deleted item.
    pub field: String,
    /// Null when the field is new.
    pub before: Option<Value>,
    /// Null when the field is removed.
    pub after: Option<Value>,
}

pub fn diff(before: Option<&Value>, after: Option<&Value>) -> Vec<FieldDiff> {
    let mut out = Vec::new();
    walk(String::new(), before, after, &mut out);
    out
}

fn walk(field: String, before: Option<&Value>, after: Option<&Value>, out: &mut Vec<FieldDiff>) {
    if let (Some(Value::Object(before)), Some(Value::Object(after))) = (before, after) {
        let mut keys: Vec<&String> = before.keys().chain(after.keys()).collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let child = if field.is_empty() {
                key.clone()
            } else {
                format!("{field}.{key}")
            };
            walk(child, before.get(key), after.get(key), out);
        }
    } else if before != after {
        out.push(FieldDiff {
            field,
            before: before.cloned(),
            after: after.cloned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fields(
        before: Option<Value>,
        after: Option<Value>,
    ) -> Vec<(String, Option<Value>, Option<Value>)> {
        diff(before.as_ref(), after.as_ref())
            .into_iter()
            .map(|d| (d.field, d.before, d.after))
            .collect()
    }

    #[test]
    fn nested_objects_diff_by_leaf() {
        let before = json!({"path": "/a", "limits": {"per_hour": 30, "feed": "15m"}, "tags": [1]});
        let after = json!({"path": "/a", "limits": {"per_hour": 10}, "tags": [1, 2], "new": true});
        assert_eq!(
            fields(Some(before), Some(after)),
            vec![
                ("limits.feed".into(), Some(json!("15m")), None),
                ("limits.per_hour".into(), Some(json!(30)), Some(json!(10))),
                ("new".into(), None, Some(json!(true))),
                ("tags".into(), Some(json!([1])), Some(json!([1, 2]))),
            ]
        );
    }

    #[test]
    fn equal_items_have_no_diff() {
        let item = json!({"path": "/a", "nested": {"x": [1, {"y": 2}]}});
        assert!(
            diff(Some(&item), Some(&item)).is_empty(),
            "identical items differ"
        );
    }

    #[test]
    fn create_and_delete_diff_the_whole_item() {
        let item = json!({"path": "/a"});
        assert_eq!(
            fields(None, Some(item.clone())),
            vec![(String::new(), None, Some(item.clone()))]
        );
        assert_eq!(
            fields(Some(item.clone()), None),
            vec![(String::new(), Some(item), None)]
        );
    }
}
