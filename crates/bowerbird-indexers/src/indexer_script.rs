use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::IndexerScriptId;
use bowerbird_core::{ConfigKind, Kind, KindReceiver, ValidationError};
use bowerbird_script::ScriptHost;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

bowerbird_core::text_enum! {
    /// How a site's Feed is ordered.
    #[derive(Default)]
    pub enum FeedOrder ("feed order") {
        /// Newest first, as the Cursor needs.
        #[default]
        NewestFirst = "newest_first",
        /// No Feed: Indexers using it are searched daily and by the comb.
        NoFeed = "none",
    }
}

/// A script per site: a header of data and the Rhai functions of the script protocol, in
/// `config/indexer_scripts/<id>.yaml` or built in. The header is data so it can be checked
/// before anything runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerScript {
    /// The only hosts its requests and links may reach, besides the host of the Indexer's
    /// `url`. Exact names: `api.tracker.example`.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// The Access names it passes to `access(name)`; an Indexer using it gives each.
    #[serde(default)]
    pub access: Vec<String>,
    /// The Kinds it can search. Empty: no search.
    #[serde(default)]
    pub search: Vec<Kind>,
    #[serde(default)]
    pub feed: FeedOrder,
    /// The site's categories to Kinds.
    #[serde(default)]
    pub categories: BTreeMap<String, Kind>,
    /// Rhai: `feed_request(feed)` and `search_request(query)` return a Site request,
    /// `parse(response)` a Listing page, optional `link_request(release)` the request
    /// that fetches a link.
    pub source: String,
}

impl ConfigKind for IndexerScript {
    const KEY: &'static str = "indexer_script";
    const FOLDER: &'static str = "indexer_scripts";
    type Id = IndexerScriptId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (index, host) in self.hosts.iter().enumerate() {
            let plain = !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
            if !plain {
                errors.push(ValidationError::new(
                    format!("hosts.{index}"),
                    "a host name alone, e.g. api.tracker.example: no scheme, port, path or wildcard",
                ));
            }
        }
        for (index, name) in self.access.iter().enumerate() {
            let plain = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !plain {
                errors.push(ValidationError::new(
                    format!("access.{index}"),
                    "lowercase letters, digits and _, e.g. api_key",
                ));
            }
        }
        errors
    }
}

/// The functions the protocol calls, and when each is required.
const FUNCTIONS: [(&str, Required); 4] = [
    ("feed_request", Required::WithFeed),
    ("search_request", Required::WithSearch),
    ("parse", Required::Always),
    ("link_request", Required::Never),
];

#[derive(Clone, Copy)]
enum Required {
    Always,
    WithFeed,
    WithSearch,
    Never,
}

/// The source compiles and defines each function the header calls for, with one parameter.
pub fn check_source(scripts: &ScriptHost, script: &IndexerScript) -> Vec<ValidationError> {
    let compiled = match scripts.compile(&script.source) {
        Ok(compiled) => compiled,
        Err(error) => return vec![ValidationError::new("source", error.to_string())],
    };
    let defined = compiled.functions();
    let mut errors = Vec::new();
    for (name, required) in FUNCTIONS {
        let required = match required {
            Required::Always => true,
            Required::WithFeed => script.feed == FeedOrder::NewestFirst,
            Required::WithSearch => !script.search.is_empty(),
            Required::Never => false,
        };
        let found: Vec<usize> = defined
            .iter()
            .filter(|function| function.name == name)
            .map(|function| function.params.len())
            .collect();
        if found.iter().any(|&params| params != 1) {
            errors.push(ValidationError::new(
                "source",
                format!("{name} takes exactly one parameter"),
            ));
        } else if required && found.is_empty() {
            errors.push(ValidationError::new(
                "source",
                format!("define fn {name}(input): the header calls for it"),
            ));
        }
    }
    errors
}

/// For `Config::kind_validated`.
pub fn validate_indexer_script(
    scripts: &Arc<ScriptHost>,
) -> impl Fn(&IndexerScript) -> Vec<ValidationError> + Send + Sync + 'static {
    let scripts = Arc::clone(scripts);
    move |script| check_source(&scripts, script)
}

/// The scripts shipped in the binary, each `scripts/<id>/script.yaml`.
const BUILT_IN: [(&str, &str); 4] = [
    (
        "public-json",
        include_str!("../scripts/public-json/script.yaml"),
    ),
    (
        "json-rpc-tracker",
        include_str!("../scripts/json-rpc-tracker/script.yaml"),
    ),
    (
        "rss-passkey",
        include_str!("../scripts/rss-passkey/script.yaml"),
    ),
    (
        "header-key-json",
        include_str!("../scripts/header-key-json/script.yaml"),
    ),
];

/// The built-in scripts and those in Config; a Config item replaces the built-in one of
/// its id.
#[derive(Clone)]
pub struct IndexerScripts {
    config: KindReceiver<IndexerScript>,
    built_in: Arc<BTreeMap<IndexerScriptId, IndexerScript>>,
}

impl IndexerScripts {
    pub fn new(config: KindReceiver<IndexerScript>) -> Self {
        Self {
            config,
            built_in: Arc::new(built_in()),
        }
    }

    pub fn get(&self, id: &IndexerScriptId) -> Option<IndexerScript> {
        let configured = self.config.borrow().get(id).cloned();
        configured.or_else(|| self.built_in.get(id).cloned())
    }

    /// Changes whenever an apply replaces the Config items.
    pub fn config(&self) -> &KindReceiver<IndexerScript> {
        &self.config
    }
}

/// A built-in script that fails to read is left out and logged; a test holds them all.
pub fn built_in() -> BTreeMap<IndexerScriptId, IndexerScript> {
    let mut scripts = BTreeMap::new();
    for (id, yaml) in BUILT_IN {
        match serde_saphyr::from_str::<IndexerScript>(yaml) {
            Ok(script) => {
                scripts.insert(IndexerScriptId::new(id), script);
            }
            Err(error) => tracing::error!(script = id, %error, "a built-in Indexer script"),
        }
    }
    scripts
}

#[cfg(test)]
mod tests {
    use bowerbird_script::ScriptSettings;

    use super::*;

    #[test]
    fn every_built_in_script_reads_and_compiles() {
        let mut host = ScriptHost::new(ScriptSettings::default());
        crate::register_host_functions(host.engine_mut());
        let scripts = built_in();
        assert_eq!(scripts.len(), BUILT_IN.len(), "each one reads");
        for (id, script) in scripts {
            let mut errors = script.validate();
            errors.extend(check_source(&host, &script));
            assert!(errors.is_empty(), "{id}: {errors:?}");
        }
    }

    #[test]
    fn the_header_calls_for_its_functions() {
        let host = ScriptHost::new(ScriptSettings::default());
        let script = IndexerScript {
            hosts: vec!["https://x".to_owned()],
            access: vec!["Api-Key".to_owned()],
            search: vec![Kind::Film],
            feed: FeedOrder::NewestFirst,
            categories: BTreeMap::new(),
            source: "fn parse(response) { #{ listings: [] } }\nfn link_request(a, b) { () }"
                .to_owned(),
        };
        let fields: Vec<String> = script
            .validate()
            .into_iter()
            .chain(check_source(&host, &script))
            .map(|error| format!("{}: {}", error.field, error.message))
            .collect();
        assert_eq!(
            fields,
            [
                "hosts.0: a host name alone, e.g. api.tracker.example: no scheme, port, path or wildcard",
                "access.0: lowercase letters, digits and _, e.g. api_key",
                "source: define fn feed_request(input): the header calls for it",
                "source: define fn search_request(input): the header calls for it",
                "source: link_request takes exactly one parameter",
            ]
        );
    }
}
