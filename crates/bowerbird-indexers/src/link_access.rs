//! Link Access: secret values a site puts in its own links (`authkey=…`), taken from each
//! Site response rather than Config, kept per Indexer in memory alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::Access;
use bowerbird_core::id::IndexerId;

/// Shorter values would mark unrelated text in every answer.
const MIN_VALUE: usize = 8;

/// Each Indexer's Link Access.
#[derive(Clone, Default)]
pub(crate) struct LinkAccess(Arc<Mutex<HashMap<IndexerId, Learned>>>);

struct Learned {
    /// The Config's Access when learned: another key may be another account.
    config: Access,
    values: Vec<(String, String)>,
}

impl LinkAccess {
    /// Takes each `name=value` of `names` found in `texts`, the raw parts of one Site
    /// response, and answers `config` with every value known for this Indexer.
    pub(crate) fn learn<'a>(
        &self,
        indexer_id: &IndexerId,
        config: &Access,
        names: &[String],
        texts: impl IntoIterator<Item = &'a str> + Clone,
    ) -> Access {
        let mut map = self.lock();
        let learned = map.entry(indexer_id.clone()).or_insert_with(|| Learned {
            config: config.clone(),
            values: Vec::new(),
        });
        if learned.config != *config {
            learned.config = config.clone();
            learned.values.clear();
        }
        for name in names {
            let found: Vec<String> = texts
                .clone()
                .into_iter()
                .flat_map(|text| values_in(text, name))
                .collect();
            if found.is_empty() {
                continue;
            }
            learned.values.retain(|(known, _)| known != name);
            for value in found {
                if !learned.values.iter().any(|(_, known)| *known == value) {
                    learned.values.push((name.clone(), value));
                }
            }
        }
        with_values(config, &learned.values)
    }

    /// `config` with the values learned for this Indexer under it; none after a restart
    /// or once the Config's Access changed.
    pub(crate) fn access(&self, indexer_id: &IndexerId, config: &Access) -> Access {
        match self.lock().get(indexer_id) {
            Some(learned) if learned.config == *config => with_values(config, &learned.values),
            _ => config.clone(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<IndexerId, Learned>> {
        // A poisoned map is reset: the next Site response gives the values again.
        match self.0.lock() {
            Ok(map) => map,
            Err(poisoned) => {
                let mut map = poisoned.into_inner();
                map.clear();
                self.0.clear_poison();
                map
            }
        }
    }
}

fn with_values(config: &Access, values: &[(String, String)]) -> Access {
    (values.iter()).fold(config.clone(), |access, (name, value)| {
        access.with(name, value)
    })
}

/// Each value of `name=value` in `text`, `name` not the tail of a longer name.
fn values_in(text: &str, name: &str) -> Vec<String> {
    let pattern = format!("{name}=");
    let mut found = Vec::new();
    for (at, _) in text.match_indices(&pattern) {
        let whole = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if !whole {
            continue;
        }
        let rest = &text[at + pattern.len()..];
        let end = rest
            .find(|c: char| {
                !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '%'))
            })
            .unwrap_or(rest.len());
        let value = &rest[..end];
        if value.len() >= MIN_VALUE && !found.iter().any(|known| known == value) {
            found.push(value.to_owned());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_from_links_in_json_and_html() {
        let json = r#"{"DownloadURL":"https:\/\/site\/torrents.php?action=download&id=1&authkey=0f3a9c27b1d8&torrent_pass=9e2b7c41a0d3f5e8"}"#;
        assert_eq!(values_in(json, "authkey"), ["0f3a9c27b1d8"]);
        assert_eq!(values_in(json, "torrent_pass"), ["9e2b7c41a0d3f5e8"]);
        let html = r#"<a href="dl.php?id=1&amp;authkey=0f3a9c27b1d8">"#;
        assert_eq!(values_in(html, "authkey"), ["0f3a9c27b1d8"]);
    }

    #[test]
    fn a_longer_name_a_short_value_or_a_marker_is_not_a_value() {
        assert!(values_in("myauthkey=0f3a9c27b1d8", "authkey").is_empty());
        assert!(values_in("authkey=abc", "authkey").is_empty());
        assert!(values_in("authkey=⟦access:authkey⟧", "authkey").is_empty());
    }

    #[test]
    fn values_are_forgotten_once_the_config_changes() {
        let links = LinkAccess::default();
        let id = IndexerId::new("one");
        let config = Access::default().with("api_key", "first-key-value");
        let names = ["authkey".to_owned()];
        let learned = links.learn(&id, &config, &names, ["x?authkey=0f3a9c27b1d8"]);
        assert_eq!(learned.mark("0f3a9c27b1d8"), "⟦access:authkey⟧");
        assert_eq!(
            links.access(&id, &config).mark("0f3a9c27b1d8"),
            "⟦access:authkey⟧"
        );
        let other = Access::default().with("api_key", "second-key-value");
        assert_eq!(
            links.access(&id, &other).mark("0f3a9c27b1d8"),
            "0f3a9c27b1d8"
        );
    }
}
