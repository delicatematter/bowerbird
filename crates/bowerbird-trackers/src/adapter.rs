use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use crate::adapter_config::{Adapter, SignIn};
use crate::script::{ScriptFunction, ScriptHost};
use bowerbird_core::id::AdapterId;
use bowerbird_core::{KindReceiver, ValidationError};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;

use crate::listing::ListingPage;
use crate::protocol_input::{FeedInput, LoginInput, ParseInput, SearchInput};
use crate::site_request::SiteRequest;

/// A function the protocol calls, with the JSON Schemas of its one input and what it
/// returns; `adapter_contract` serves them.
pub(crate) struct ProtocolFunction {
    pub name: &'static str,
    pub required: Required,
    pub called: &'static str,
    pub input: fn() -> serde_json::Value,
    pub output: fn() -> serde_json::Value,
}

pub(crate) const FUNCTIONS: [ProtocolFunction; 5] = [
    ProtocolFunction {
        name: "feed_request",
        required: Required::Always,
        called: "For each feed page, newest releases first; the first page has `next` null.",
        input: sent_schema::<FeedInput>,
        output: read_schema::<SiteRequest>,
    },
    ProtocolFunction {
        name: "search_request",
        required: Required::WithSearch,
        called: "For each page of a search for a kind the header's `search` names.",
        input: sent_schema::<SearchInput>,
        output: read_schema::<SiteRequest>,
    },
    ProtocolFunction {
        name: "parse",
        required: Required::Always,
        called: "With each site response to a `feed_request`, `search_request` or `capabilities_request`; for a page that is not a listing page, it throws a failure instead.",
        input: sent_schema::<ParseInput>,
        output: read_schema::<ListingPage>,
    },
    ProtocolFunction {
        name: "capabilities_request",
        required: Required::WithFound,
        called: "Before a search, once a day: asks the site what it can be searched by. `parse` answers with `found`.",
        input: sent_schema::<FeedInput>,
        output: read_schema::<SiteRequest>,
    },
    ProtocolFunction {
        name: "login",
        required: Required::WithForm,
        called: "When a form sign-in has no site session: returns one site request at a time, `()` once signed in. Bowerbird keeps the cookies set; the adapter never sees them. With the header's `session_cookie`, `()` signs in only if the site set that cookie.",
        input: sent_schema::<LoginInput>,
        output: read_schema::<Option<SiteRequest>>,
    },
];

#[derive(Clone, Copy)]
pub(crate) enum Required {
    Always,
    WithSearch,
    WithForm,
    WithFound,
}

impl Required {
    pub fn when(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::WithSearch => "when the header's `search` names a kind",
            Self::WithForm => "when the header's `sign_in` has `form`",
            Self::WithFound => "when one of the header's `variables` is `found`",
        }
    }
}

/// The schema of what Bowerbird hands an Adapter, as it is written.
pub(crate) fn sent_schema<T: JsonSchema>() -> serde_json::Value {
    schema::<T>(SchemaSettings::draft2020_12().for_serialize())
}

/// The schema of what Bowerbird reads back from an Adapter, or from a Config item.
pub(crate) fn read_schema<T: JsonSchema>() -> serde_json::Value {
    schema::<T>(SchemaSettings::draft2020_12())
}

fn schema<T: JsonSchema>(settings: SchemaSettings) -> serde_json::Value {
    let mut schema = settings.into_generator().into_root_schema_for::<T>();
    if let Some(object) = schema.as_object_mut() {
        bowerbird_core::operation::compact_schema(object);
    }
    schema.to_value()
}

/// The source compiles and defines each function the header calls for, with one parameter.
pub fn check_source(scripts: &ScriptHost, adapter: &Adapter) -> Vec<ValidationError> {
    let messages = match scripts.compile(&adapter.source) {
        Ok(compiled) => missing_functions(&compiled.functions(), adapter),
        Err(error) => vec![error.to_string()],
    };
    (messages.into_iter())
        .map(|message| ValidationError::new("source", message))
        .collect()
}

/// What `defined` lacks of the functions the header calls for, or defines with other than
/// one parameter.
pub(crate) fn missing_functions(defined: &[ScriptFunction], adapter: &Adapter) -> Vec<String> {
    let mut missing = Vec::new();
    for &ProtocolFunction {
        name,
        required: need,
        ..
    } in &FUNCTIONS
    {
        let required = match need {
            Required::Always => true,
            Required::WithSearch => !adapter.search.is_empty(),
            Required::WithForm => adapter.sign_in.contains(&SignIn::Form),
            Required::WithFound => adapter.finds_variables(),
        };
        let found: Vec<usize> = defined
            .iter()
            .filter(|function| function.name == name)
            .map(|function| function.params.len())
            .collect();
        if found.iter().any(|&params| params != 1) {
            missing.push(format!("{name} takes exactly one parameter"));
        } else if required && found.is_empty() {
            let reason = match need {
                Required::Always => "",
                Required::WithSearch | Required::WithForm | Required::WithFound => {
                    ": the header calls for it"
                }
            };
            missing.push(format!("define fn {name}(input){reason}"));
        }
    }
    missing
}

/// What a new install has in `adapters.yaml`, each `adapters/<id>/adapter.yaml`.
pub const SHIPPED: &[(&str, &str)] = &[
    (
        "animebytes",
        include_str!("../adapters/animebytes/adapter.yaml"),
    ),
    ("arcadia", include_str!("../adapters/arcadia/adapter.yaml")),
    ("bhd", include_str!("../adapters/bhd/adapter.yaml")),
    ("btn", include_str!("../adapters/btn/adapter.yaml")),
    // Made-up sites, in no shipped build: they hold what every shipped one is held to.
    #[cfg(any(test, feature = "testing"))]
    (
        "example-form",
        include_str!("../adapters/example-form/adapter.yaml"),
    ),
    #[cfg(any(test, feature = "testing"))]
    (
        "example-key",
        include_str!("../adapters/example-key/adapter.yaml"),
    ),
    #[cfg(any(test, feature = "testing"))]
    (
        "example-token",
        include_str!("../adapters/example-token/adapter.yaml"),
    ),
    ("hdbits", include_str!("../adapters/hdbits/adapter.yaml")),
    (
        "nebulance",
        include_str!("../adapters/nebulance/adapter.yaml"),
    ),
    (
        "nexusphp",
        include_str!("../adapters/nexusphp/adapter.yaml"),
    ),
    ("ptp", include_str!("../adapters/ptp/adapter.yaml")),
    ("rss", include_str!("../adapters/rss/adapter.yaml")),
    (
        "rss-search",
        include_str!("../adapters/rss-search/adapter.yaml"),
    ),
    ("torznab", include_str!("../adapters/torznab/adapter.yaml")),
    ("unit3d", include_str!("../adapters/unit3d/adapter.yaml")),
];

/// The Adapters shipped in the binary, as they read. One that fails to is left out and
/// logged; a test holds them all.
pub fn shipped() -> &'static BTreeMap<AdapterId, Adapter> {
    static READ: LazyLock<BTreeMap<AdapterId, Adapter>> = LazyLock::new(|| {
        let mut adapters = BTreeMap::new();
        for &(id, yaml) in SHIPPED {
            match serde_saphyr::from_str::<Adapter>(yaml) {
                Ok(adapter) => {
                    adapters.insert(AdapterId::new(id), adapter);
                }
                Err(error) => tracing::error!(adapter = id, %error, "a shipped adapter"),
            }
        }
        adapters
    });
    &READ
}

/// The Adapters in Config.
#[derive(Clone)]
pub struct Adapters {
    config: KindReceiver<Adapter>,
}

impl Adapters {
    pub fn new(config: KindReceiver<Adapter>) -> Self {
        Self { config }
    }

    pub fn get(&self, id: &AdapterId) -> Option<Adapter> {
        self.config.borrow().get(id).cloned()
    }

    /// Changes whenever a save replaces the Config items.
    pub fn config(&self) -> &KindReceiver<Adapter> {
        &self.config
    }

    /// Every Adapter by id.
    pub fn all(&self) -> Arc<BTreeMap<AdapterId, Adapter>> {
        Arc::clone(&self.config.borrow())
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::ConfigKind as _;

    use crate::script::ScriptLimits;

    use super::*;

    #[test]
    fn every_shipped_adapter_reads_and_compiles() {
        let mut host = ScriptHost::new(ScriptLimits::default());
        crate::register_host_functions(host.engine_mut());
        let adapters = shipped();
        assert_eq!(adapters.len(), SHIPPED.len(), "each one reads");
        for (id, adapter) in adapters {
            let mut errors = adapter.validate();
            errors.extend(check_source(&host, adapter));
            assert!(errors.is_empty(), "{id}: {errors:?}");
        }
    }
}
