//! Link Access: secret values a site puts in its own links (`authkey=…`), taken from each
//! Site response rather than Config, kept per Indexer in memory alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::Access;
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_http::REDACTED;

/// Shorter values would mark unrelated text in every answer.
const MIN_VALUE: usize = 8;

/// A site has one or two under a name. Each one kept slows the marking of every later answer;
/// a link holding one past these is dropped for its unmarked key.
const MAX_VALUES: usize = 32;

/// Each Indexer's Link Access.
#[derive(Clone, Default)]
pub(crate) struct LinkAccess(Arc<Mutex<HashMap<IndexerId, Learned>>>);

struct Learned {
    /// The Config's Access when learned: another key may be another account.
    config: Access,
    /// Another Adapter may read the site another way.
    adapter: AdapterId,
    values: Vec<(String, String)>,
}

impl LinkAccess {
    /// Takes each `name=value` of `names` found in `texts`, the raw parts of one Site
    /// response, and answers `config` with every value known for this Indexer under
    /// `adapter`.
    pub(crate) fn learn<'a>(
        &self,
        indexer_id: &IndexerId,
        adapter: &AdapterId,
        config: &Access,
        names: &[String],
        texts: impl IntoIterator<Item = &'a str> + Clone,
    ) -> Access {
        // Before the lock, which async threads take too: a page can be many MB.
        let found = names.iter().map(|name| {
            let found: Vec<String> = texts
                .clone()
                .into_iter()
                .flat_map(|text| values_in(text, name))
                .take(MAX_VALUES)
                .collect();
            (name, found)
        });
        let found: Vec<_> = found.collect();
        let mut map = self.lock();
        let learned = map.entry(indexer_id.clone()).or_insert_with(|| Learned {
            config: config.clone(),
            adapter: adapter.clone(),
            values: Vec::new(),
        });
        if learned.config != *config || learned.adapter != *adapter {
            learned.config = config.clone();
            learned.adapter = adapter.clone();
            learned.values.clear();
        }
        for (name, found) in found {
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

    /// `config` with the values learned for this Indexer under it and `adapter`; none
    /// after a restart, once the Config's Access changed or once the Tracker switched
    /// Adapter.
    pub(crate) fn access(
        &self,
        indexer_id: &IndexerId,
        adapter: &AdapterId,
        config: &Access,
    ) -> Access {
        match self.lock().get(indexer_id) {
            Some(learned) if learned.config == *config && learned.adapter == *adapter => {
                with_values(config, &learned.values)
            }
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

/// The first [`MAX_VALUES`] values of `name=value` in `text`, `name` not the tail of a longer name.
pub(crate) fn values_in(text: &str, name: &str) -> Vec<String> {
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
        // A kept answer reads so where a parameter's name gave its value away.
        if value.len() >= MIN_VALUE
            && value != REDACTED
            && !found.iter().any(|known| known == value)
        {
            found.push(value.to_owned());
            if found.len() == MAX_VALUES {
                break;
            }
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
    fn an_answer_full_of_values_gives_the_first_few() {
        let text: String = (0..1_000).map(|n| format!("authkey={n:08}&")).collect();
        let found = values_in(&text, "authkey");
        assert_eq!(found.len(), MAX_VALUES);
        assert_eq!(found[0], "00000000");
    }

    #[test]
    fn values_are_forgotten_once_the_config_changes() {
        let links = LinkAccess::default();
        let id = IndexerId::new("alpha");
        let adapter = AdapterId::new("alpha");
        let config = Access::default().with("api_key", "first-key-value");
        let names = ["authkey".to_owned()];
        let learned = links.learn(&id, &adapter, &config, &names, ["x?authkey=0f3a9c27b1d8"]);
        assert_eq!(learned.mark("0f3a9c27b1d8"), "⟦access:authkey⟧");
        assert_eq!(
            links.access(&id, &adapter, &config).mark("0f3a9c27b1d8"),
            "⟦access:authkey⟧"
        );
        let other = Access::default().with("api_key", "second-key-value");
        assert_eq!(
            links.access(&id, &adapter, &other).mark("0f3a9c27b1d8"),
            "0f3a9c27b1d8"
        );
    }

    #[test]
    fn values_are_forgotten_once_the_tracker_switches_adapter() {
        let links = LinkAccess::default();
        let id = IndexerId::new("alpha");
        let config = Access::default().with("api_key", "first-key-value");
        let names = ["authkey".to_owned()];
        links.learn(
            &id,
            &AdapterId::new("alpha"),
            &config,
            &names,
            ["x?authkey=0f3a9c27b1d8"],
        );
        let switched = links.access(&id, &AdapterId::new("alpha-copy"), &config);
        assert_eq!(switched.mark("0f3a9c27b1d8"), "0f3a9c27b1d8");
    }
}
