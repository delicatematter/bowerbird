use serde_json::Value;

/// Why `item` failed to deserialize, without the value it refused, which may be a Secret
/// typed into the wrong field (lesson #933). serde's own forms quote it before `, expected`;
/// a type's own message (a `FromStr` error) that quotes the value gives way to a plain one.
pub fn message_without_value(
    error: serde_path_to_error::Error<serde_json::Error>,
    item: &Value,
) -> String {
    let typed = value_at(item, error.path()).and_then(Value::as_str);
    let message = error.into_inner().to_string();
    let serde_form = ["invalid type: ", "invalid value: ", "unknown variant "]
        .iter()
        .any(|form| message.starts_with(form));
    if serde_form {
        return match message.rfind(", expected ") {
            Some(at) => message[at + 2..].to_owned(),
            None => NOT_VALID.to_owned(),
        };
    }
    let quoted = typed.is_some_and(|text| {
        let escaped = format!("{text:?}");
        let escaped = escaped.trim_matches('"');
        !text.is_empty() && (message.contains(text) || message.contains(escaped))
    });
    if quoted {
        NOT_VALID.to_owned()
    } else {
        message
    }
}

const NOT_VALID: &str = "not a valid value";

/// The value at `path` in `item`, as serde_path_to_error names it.
fn value_at<'a>(item: &'a Value, path: &serde_path_to_error::Path) -> Option<&'a Value> {
    path.iter().try_fold(item, |value, segment| match segment {
        serde_path_to_error::Segment::Seq { index } => value.get(index),
        serde_path_to_error::Segment::Map { key } => value.get(key),
        serde_path_to_error::Segment::Enum { variant } => value.get(variant),
        serde_path_to_error::Segment::Unknown => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug)]
    struct Port;

    impl<'de> Deserialize<'de> for Port {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let text = String::deserialize(deserializer)?;
            Err(serde::de::Error::custom(format!("`{text}` is not a port")))
        }
    }

    #[derive(Debug, Deserialize)]
    struct Section {
        #[allow(dead_code, reason = "the test only needs it to fail")]
        port: Port,
    }

    #[test]
    fn a_types_own_message_that_quotes_the_value_gives_way() {
        let item = serde_json::json!({"port": "hunter2"});
        let error = serde_path_to_error::deserialize::<_, Section>(&item).unwrap_err();
        assert_eq!(message_without_value(error, &item), NOT_VALID);
    }
}
