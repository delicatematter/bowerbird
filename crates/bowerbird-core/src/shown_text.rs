//! What a person or an agent reads of Bowerbird holds no hidden character: text from a tracker,
//! a release or a file inside a download is cleaned here, once, on its way out.

use serde_json::Value;

use crate::title::{clean_text, is_clean_text};

/// Drops every hidden character from `answer`'s text, a path and a Tag aside: one is sent back
/// to act on, so it stays as it is on disk or was written.
pub fn clean(answer: &mut Value) {
    walk(answer, false);
}

fn walk(value: &mut Value, exact: bool) {
    match value {
        Value::String(text) if !exact && !is_clean_text(text) => *text = clean_text(text),
        Value::Array(items) => {
            for item in items {
                walk(item, exact && item.is_string());
            }
        }
        Value::Object(fields) => {
            for (name, field) in fields {
                // `ignored`: paths by Media path.
                let listed = exact && field.is_array();
                walk(field, listed || is_exact(name));
            }
        }
        _ => {}
    }
}

fn is_exact(name: &str) -> bool {
    const WHOLE: [&str; 3] = ["tags", "under", "ignored"];
    const WORDS: [&str; 7] = [
        "path", "paths", "file", "files", "folder", "folders", "root",
    ];
    WHOLE.contains(&name) || name.split('_').any(|word| WORDS.contains(&word))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn hidden_characters_go_and_paths_and_tags_stay() {
        let hidden = "A\u{200b}b\u{202e}\u{e0041}\u{7}c\n\td";
        let read = "Ab c\n\td";
        let mut answer = json!({
            "category": hidden,
            "steps": [{ "reason": hidden, "files": [{ "note": hidden, "path": hidden }] }],
            "found": { "tracker": [hidden] },
            "path": hidden,
            "save_path": hidden,
            "tags": [hidden],
            "ignored": { "movies": [hidden] },
            "seeders": 3,
        });
        clean(&mut answer);
        let expected = json!({
            "category": read,
            "steps": [{ "reason": read, "files": [{ "note": read, "path": hidden }] }],
            "found": { "tracker": [read] },
            "path": hidden,
            "save_path": hidden,
            "tags": [hidden],
            "ignored": { "movies": [hidden] },
            "seeders": 3,
        });
        assert_eq!(answer, expected);
    }
}
