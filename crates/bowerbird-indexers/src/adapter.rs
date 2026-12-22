use std::collections::BTreeMap;
use std::sync::Arc;

use crate::script::{ScriptFunction, ScriptHost};
use crate::tracker::Tracker;
use crate::variable::{self, Variable};
use bowerbird_core::id::{AdapterId, ConfigItemId};
use bowerbird_core::{
    ConfigKind, Kind, KindReceiver, Language, SaveItems, ValidationError, url_field,
};
use bowerbird_http::RateLimit;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};

use crate::listing::ListingPage;
use crate::protocol_input::{FeedInput, LoginInput, ParseInput, SearchInput};
use crate::site_request::SiteRequest;

bowerbird_core::text_enum! {
    /// Where an Adapter comes from. An added one runs with the operator's tracker
    /// credentials, so Settings says which ones are not shipped.
    pub enum AdapterOrigin ("adapter origin") {
        /// Shipped in the binary.
        Builtin = "builtin",
        /// A Config item. Its id is never a built-in's (#1815).
        Added = "added",
    }
}

bowerbird_core::text_enum! {
    /// How an Adapter's site knows who is asking, besides a key its requests carry as a
    /// marker.
    pub enum SignIn ("sign-in") {
        /// The site's form, which the Adapter's `login` fills in from its variables;
        /// Bowerbird sends it and keeps the Site session.
        Form = "form",
    }
}

/// An Adapter for a site's software or protocol, or for one site: a header of data and the
/// Rhai functions of the Adapter protocol, in `config/adapters/<id>.yaml` or built in. The
/// header is data so it can be checked before anything runs.
// #1919: its keys are bare under the item until the project rules on a prefix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "url", "rate_limit", "hosts", "variables", "link_access", "plain_params", "search", "sign_in", "session_cookie", "categories", "added_dub", "based_on", "source"]))]
pub struct Adapter {
    /// The site's name as pages show it, like `Example Tracker`.
    ///
    /// An Adapter with a name is offered under Trackers. One without is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The site's address, filled in for each new Tracker.
    ///
    /// It becomes the `url` of each new Tracker that uses this Adapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The default limit for Trackers that use this Adapter.
    ///
    /// If empty, 10 requests a minute with at most 5 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// The only other hosts the Adapter may reach.
    ///
    /// It may contact or link to these and the host of the Tracker's `url`. Write each name in
    /// full, like `api.tracker.example`.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// The values each Tracker that uses this Adapter fills in.
    ///
    /// Its keys and passwords, and anything else that differs by site, such as a header's name.
    #[serde(default)]
    pub variables: Vec<Variable>,
    /// Secrets the site puts in its download links, like a passkey.
    ///
    /// Each is written `name=value`. They are read from the site's answers and hidden like any
    /// other Secret.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link_access: Vec<String>,
    /// Non-secret query values in links and pages, like `id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plain_params: Vec<String>,
    /// What the site can be searched for: films, shows or both.
    ///
    /// If empty, it is never searched. A Tracker is used for these Kinds alone; `search_for` narrows them.
    #[serde(default)]
    pub search: Vec<Kind>,
    /// `[form]` when the site wants a user name and password.
    ///
    /// Bowerbird then calls `login`. Name what it sends under `variables`.
    #[serde(default)]
    pub sign_in: Vec<SignIn>,
    /// The cookie a working sign-in sets, like `session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_cookie: Option<String>,
    /// The site's own categories, each for films or shows.
    #[serde(default)]
    pub categories: BTreeMap<String, Kind>,
    /// A language the site dubs beside the original audio.
    ///
    /// A Release whose name and category state only this language holds the original too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_dub: Option<Language>,
    /// The built-in this is a copy of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<BasedOn>,
    /// The Script itself, in Rhai.
    ///
    /// `feed_request`, `search_request` and `login` build the requests to the site, and `parse`
    /// reads its answers.
    pub source: String,
}

/// A copy's built-in, and the hash of the built-in's YAML when it was copied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["id", "hash"]))]
pub struct BasedOn {
    /// The built-in it was copied from.
    pub id: AdapterId,
    /// The SHA-256 hash of that built-in's YAML, in hex.
    pub hash: String,
}

impl Adapter {
    /// A copy whose built-in now ships other YAML than it was copied from, or none.
    pub fn built_in_changed(&self) -> bool {
        self.based_on.as_ref().is_some_and(|based_on| {
            built_in_yaml(&based_on.id).map(yaml_hash) != Some(based_on.hash.clone())
        })
    }

    /// Whether a Tracker using it signs in with the site's form.
    pub fn signs_in(&self) -> bool {
        self.sign_in.contains(&SignIn::Form)
    }

    /// What `tracker` lacks of its variables, or sets that is none of them.
    pub fn tracker_errors(&self, tracker: &Tracker) -> Vec<ValidationError> {
        variable::tracker_errors(&self.variables, tracker)
    }
}

impl ConfigKind for Adapter {
    const KEY: &'static str = "adapter";
    const FOLDER: &'static str = "adapters";
    type Id = AdapterId;

    /// #1815
    fn refuse_id(id: &ConfigItemId) -> Option<String> {
        (BUILT_IN.iter())
            .any(|(built_in, _)| *built_in == id.as_str())
            .then(|| format!("{id} is built in: save the copy under another id"))
    }

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if let Some(url) = &self.url {
            errors.extend(url_field::check("url", url, Some("variables")));
        }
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
        errors.extend(variable::validate(&self.variables));
        for (index, name) in self.link_access.iter().enumerate() {
            if !variable::plain_name(name) {
                errors.push(ValidationError::new(
                    format!("link_access.{index}"),
                    variable::PLAIN_NAME,
                ));
            }
        }
        if let Some(cookie) = &self.session_cookie {
            let plain = !cookie.is_empty()
                && !cookie.contains(|c: char| c.is_whitespace() || "=;,\"".contains(c));
            if !plain {
                errors.push(ValidationError::new(
                    "session_cookie",
                    "a cookie's name, e.g. session",
                ));
            } else if !self.signs_in() {
                errors.push(ValidationError::new(
                    "session_cookie",
                    "only with sign_in: [form]",
                ));
            }
        }
        // Looser than the names above: a site's query names may be mixed case.
        for (index, name) in self.plain_params.iter().enumerate() {
            if name.is_empty() || name.contains(['=', '&', ';', '?', '#']) {
                errors.push(ValidationError::new(
                    format!("plain_params.{index}"),
                    "a query parameter's name, e.g. id",
                ));
            }
        }
        if matches!(
            self.added_dub,
            Some(Language::Original | Language::NotEnglish)
        ) {
            errors.push(ValidationError::new(
                "added_dub",
                "a dub's language, e.g. hungarian",
            ));
        }
        if let Some(based_on) = &self.based_on
            && built_in_yaml(&based_on.id).is_none()
        {
            errors.push(ValidationError::new(
                "based_on.id",
                "no such built-in Adapter",
            ));
        }
        errors
    }
}

/// A function the protocol calls, with the JSON Schemas of its one input and what it
/// returns; `adapter_contract` serves them.
pub(crate) struct ProtocolFunction {
    pub name: &'static str,
    pub required: Required,
    pub called: &'static str,
    pub input: fn() -> serde_json::Value,
    pub output: fn() -> serde_json::Value,
}

pub(crate) const FUNCTIONS: [ProtocolFunction; 4] = [
    ProtocolFunction {
        name: "feed_request",
        required: Required::Always,
        called: "For each Feed page, newest Releases first; the first page has `next` null.",
        input: sent_schema::<FeedInput>,
        output: read_schema::<SiteRequest>,
    },
    ProtocolFunction {
        name: "search_request",
        required: Required::WithSearch,
        called: "For each page of a search for a Kind the header's `search` names.",
        input: sent_schema::<SearchInput>,
        output: read_schema::<SiteRequest>,
    },
    ProtocolFunction {
        name: "parse",
        required: Required::Always,
        called: "With each Site response to a `feed_request` or `search_request`; for a page that is not a Listing page, it throws a failure instead.",
        input: sent_schema::<ParseInput>,
        output: read_schema::<ListingPage>,
    },
    ProtocolFunction {
        name: "login",
        required: Required::WithForm,
        called: "When a form Sign-in has no Site session: returns one Site request at a time, `()` once signed in. Bowerbird keeps the cookies set; the Adapter never sees them. With the header's `session_cookie`, `()` signs in only if the site set that cookie.",
        input: sent_schema::<LoginInput>,
        output: read_schema::<Option<SiteRequest>>,
    },
];

#[derive(Clone, Copy)]
pub(crate) enum Required {
    Always,
    WithSearch,
    WithForm,
}

impl Required {
    pub fn when(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::WithSearch => "when the header's `search` names a Kind",
            Self::WithForm => "when the header's `sign_in` has `form`",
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
                Required::WithSearch | Required::WithForm => ": the header calls for it",
            };
            missing.push(format!("define fn {name}(input){reason}"));
        }
    }
    missing
}

/// For `Config::kind_validated`.
pub fn validate_adapter(
    scripts: &Arc<ScriptHost>,
) -> impl Fn(&Adapter, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    let scripts = Arc::clone(scripts);
    move |adapter, _: &SaveItems| check_source(&scripts, adapter)
}

/// The Adapters shipped in the binary, each `adapters/<id>/adapter.yaml`: for software and
/// protocols many sites run, and for single sites, whose headers fill in all but the sign-in.
pub(crate) const BUILT_IN: &[(&str, &str)] = &[
    (
        "tracker_one",
        include_str!("../adapters/tracker_one/adapter.yaml"),
    ),
    // Made-up sites, in no shipped build: they hold what every built-in is held to.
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
    ("tracker_three", include_str!("../adapters/tracker_three/adapter.yaml")),
    (
        "nexusphp",
        include_str!("../adapters/nexusphp/adapter.yaml"),
    ),
    (
        "tracker_two",
        include_str!("../adapters/tracker_two/adapter.yaml"),
    ),
    ("torznab", include_str!("../adapters/torznab/adapter.yaml")),
    ("unit3d", include_str!("../adapters/unit3d/adapter.yaml")),
];

/// A built-in Adapter's YAML as shipped.
pub(crate) fn built_in_yaml(id: &AdapterId) -> Option<&'static str> {
    (BUILT_IN.iter())
        .find(|(built_in, _)| *built_in == id.as_str())
        .map(|(_, yaml)| *yaml)
}

/// What a copy's `based_on.hash` holds.
pub(crate) fn yaml_hash(yaml: &str) -> String {
    use sha2::{Digest, Sha256};
    (Sha256::digest(yaml.as_bytes()).iter())
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The built-in Adapters and those in Config, which never share an id.
#[derive(Clone)]
pub struct Adapters {
    config: KindReceiver<Adapter>,
    built_in: Arc<BTreeMap<AdapterId, Adapter>>,
}

impl Adapters {
    pub fn new(config: KindReceiver<Adapter>) -> Self {
        Self {
            config,
            built_in: Arc::new(built_in()),
        }
    }

    pub fn get(&self, id: &AdapterId) -> Option<Adapter> {
        let configured = self.config.borrow().get(id).cloned();
        configured.or_else(|| self.built_in(id))
    }

    pub(crate) fn built_in(&self, id: &AdapterId) -> Option<Adapter> {
        self.built_in.get(id).cloned()
    }

    /// Changes whenever a save replaces the Config items.
    pub fn config(&self) -> &KindReceiver<Adapter> {
        &self.config
    }

    /// Every Adapter by id.
    pub fn all(&self) -> BTreeMap<AdapterId, (Adapter, AdapterOrigin)> {
        let built_in = (self.built_in.iter())
            .map(|(id, adapter)| (id.clone(), (adapter.clone(), AdapterOrigin::Builtin)));
        let config = self.config.borrow();
        let added = (config.iter())
            .map(|(id, adapter)| (id.clone(), (adapter.clone(), AdapterOrigin::Added)));
        built_in.chain(added).collect()
    }
}

/// A built-in Adapter that fails to read is left out and logged; a test holds them all.
pub fn built_in() -> BTreeMap<AdapterId, Adapter> {
    let mut adapters = BTreeMap::new();
    for &(id, yaml) in BUILT_IN {
        match serde_saphyr::from_str::<Adapter>(yaml) {
            Ok(adapter) => {
                adapters.insert(AdapterId::new(id), adapter);
            }
            Err(error) => tracing::error!(adapter = id, %error, "a built-in Adapter"),
        }
    }
    adapters
}

#[cfg(test)]
mod tests {
    use crate::script::ScriptLimits;

    use super::*;

    #[test]
    fn every_built_in_adapter_reads_and_compiles() {
        let mut host = ScriptHost::new(ScriptLimits::default());
        crate::register_host_functions(host.engine_mut());
        let adapters = built_in();
        assert_eq!(adapters.len(), BUILT_IN.len(), "each one reads");
        for (id, adapter) in adapters {
            let mut errors = adapter.validate();
            errors.extend(check_source(&host, &adapter));
            assert!(errors.is_empty(), "{id}: {errors:?}");
        }
    }

    #[test]
    fn a_header_naming_a_removed_kind_is_refused() {
        assert!(
            serde_saphyr::from_str::<Adapter>("search: [show, daily_show]\nsource: ''").is_err()
        );
    }

    #[test]
    fn the_header_calls_for_its_functions() {
        let host = ScriptHost::new(ScriptLimits::default());
        let adapter = Adapter {
            name: None,
            url: None,
            rate_limit: None,
            hosts: vec!["https://x".to_owned()],
            variables: vec![Variable {
                name: "Api-Key".to_owned(),
                label: "Key".to_owned(),
                help: None,
                secret: true,
                optional: false,
                choices: Vec::new(),
                default: None,
                example: None,
            }],
            link_access: vec!["Key".to_owned()],
            plain_params: Vec::new(),
            search: vec![Kind::Film],
            sign_in: vec![SignIn::Form],
            session_cookie: Some("a=b".to_owned()),
            categories: BTreeMap::new(),
            added_dub: Some(Language::Original),
            based_on: None,
            source: "fn parse(response) { #{ listings: [] } }\nfn feed_request(a, b) { () }"
                .to_owned(),
        };
        let fields: Vec<String> = adapter
            .validate()
            .into_iter()
            .chain(check_source(&host, &adapter))
            .map(|error| format!("{}: {}", error.field, error.message))
            .collect();
        assert_eq!(
            fields,
            [
                "hosts.0: a host name alone, e.g. api.tracker.example: no scheme, port, path or wildcard",
                "variables.0.name: lowercase letters, digits and _, e.g. api_key",
                "link_access.0: lowercase letters, digits and _, e.g. api_key",
                "session_cookie: a cookie's name, e.g. session",
                "added_dub: a dub's language, e.g. hungarian",
                "source: feed_request takes exactly one parameter",
                "source: define fn search_request(input): the header calls for it",
                "source: define fn login(input): the header calls for it",
            ]
        );
        let no_form = Adapter {
            sign_in: Vec::new(),
            session_cookie: Some("session".to_owned()),
            ..adapter
        };
        let errors: Vec<String> = (no_form.validate().into_iter())
            .map(|error| format!("{}: {}", error.field, error.message))
            .filter(|error| error.starts_with("session_cookie"))
            .collect();
        assert_eq!(errors, ["session_cookie: only with sign_in: [form]"]);
    }
}
