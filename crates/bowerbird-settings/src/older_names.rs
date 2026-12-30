use serde_json::{Map, Value};

use crate::saved::{remove_path, set_path};

/// Settings a later build renamed or removed. `settings.yaml` is rewritten to today's names
/// before it loads; [`crate::Settings::with_older_names`] reads the environment by them.
#[derive(Debug, Clone, Copy)]
pub struct OlderNames {
    /// The old dotted key, then the new one. A value under the new one wins.
    pub renamed: &'static [(&'static str, &'static str)],
    /// Section and key.
    pub gone: &'static [(&'static str, &'static str)],
}

impl OlderNames {
    /// Gives `file` today's names; whether that changed it. Safe to run again.
    pub fn rewrite(&self, file: &mut Map<String, Value>) -> bool {
        let mut rewrote = false;
        for (old, new) in self.renamed {
            let Some(value) = get(file, old) else {
                continue;
            };
            // `server.metrics` became `server.metrics.enabled`: a group there is today's.
            if is_under(new, old) && value.is_object() {
                continue;
            }
            let value = value.clone();
            remove_path(file, old);
            if get(file, new).is_none() {
                set_path(file, new, value);
            }
            rewrote = true;
        }
        for gone in self.gone {
            let gone = dotted(gone);
            if get(file, &gone).is_some() {
                remove_path(file, &gone);
                rewrote = true;
            }
        }
        rewrote
    }

    /// Today's name of `key`, itself when nothing renamed it, and none when it is gone.
    pub(crate) fn today(&self, key: &str) -> Option<String> {
        let mut key = key.to_owned();
        for (old, new) in self.renamed {
            if is_under(&key, old) && !is_under(&key, new) {
                key = format!("{new}{}", &key[old.len()..]);
            }
        }
        let gone = self.gone.iter().any(|gone| is_under(&key, &dotted(gone)));
        (!gone).then_some(key)
    }
}

fn dotted((section, key): &(&str, &str)) -> String {
    format!("{section}.{key}")
}

/// Whether `key` is `group` or inside it.
fn is_under(key: &str, group: &str) -> bool {
    key.strip_prefix(group)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn get<'a>(file: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    let (section, rest) = key.split_once('.')?;
    rest.split('.')
        .try_fold(file.get(section)?, |value, part| value.get(part))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const NAMES: OlderNames = OlderNames {
        renamed: &[
            ("serve.listen", "server.listen"),
            ("server.metrics", "server.metrics.enabled"),
            ("auth.oidc.emails", "auth.emails"),
            ("a.first", "a.second"),
            ("a.second", "b.third.inner"),
        ],
        gone: &[("server", "email"), ("auth", "oidc.group")],
    };

    #[test]
    fn a_file_with_older_names_gets_todays_once() {
        for (case, file, want) in [
            (
                "to another section",
                json!({"serve": {"listen": "x"}}),
                json!({"server": {"listen": "x"}}),
            ),
            (
                "the new name wins",
                json!({"serve": {"listen": "x"}, "server": {"listen": "y"}}),
                json!({"server": {"listen": "y"}}),
            ),
            (
                "into a group of its own name",
                json!({"server": {"metrics": false}}),
                json!({"server": {"metrics": {"enabled": false}}}),
            ),
            (
                "out of a group",
                json!({"auth": {"oidc": {"emails": ["e"], "issuer": "i"}}}),
                json!({"auth": {"emails": ["e"], "oidc": {"issuer": "i"}}}),
            ),
            (
                "renamed twice, into a group of another section",
                json!({"a": {"first": 1}}),
                json!({"b": {"third": {"inner": 1}}}),
            ),
            (
                "gone, with the group it leaves empty",
                json!({"server": {"email": "e", "listen": "x"}, "auth": {"oidc": {"group": {"b": 1}}}}),
                json!({"server": {"listen": "x"}}),
            ),
        ] {
            let mut file = file.as_object().unwrap().clone();
            assert!(NAMES.rewrite(&mut file), "{case}");
            assert_eq!(json!(file), want, "{case}");
            assert!(!NAMES.rewrite(&mut file), "{case}: again");
            assert_eq!(json!(file), want, "{case}: again");
        }
    }

    #[test]
    fn a_variable_is_read_by_todays_name() {
        for (key, want) in [
            ("serve.listen", Some("server.listen")),
            ("server.metrics", Some("server.metrics.enabled")),
            ("server.metrics.enabled", Some("server.metrics.enabled")),
            ("a.first", Some("b.third.inner")),
            ("server.email", None),
            ("auth.oidc.group.b", None),
            ("server.emails", Some("server.emails")),
        ] {
            assert_eq!(NAMES.today(key).as_deref(), want, "{key}");
        }
    }
}
