use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::AdapterId;
use bowerbird_core::{
    ConfigKind, ErrorKind, Kind, Language, OperationError, Percent, SaveItems, ValidationError,
    url_field,
};
use bowerbird_http::RateLimit;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::adapter::{check_source, shipped};
use crate::script::ScriptHost;
use crate::tracker_config::{Tracker, check_threshold};
use crate::variable::{self, Variable};

bowerbird_core::text_enum! {
    /// How an adapter's site knows who is asking, besides a key its requests carry as a
    /// marker.
    pub enum SignIn ("sign-in") {
        /// The site's form, which the Adapter's `login` fills in from its variables;
        /// Bowerbird sends it and keeps the Site session.
        Form = "form",
    }
}

/// An adapter for a site's software or protocol, or for one site: a header of data and the
/// Rhai functions of the adapter protocol, in `config/adapters.yaml`. The header is
/// data so it can be checked before anything runs.
// Its keys are bare under the item until a prefix is decided.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "url", "rate_limit", "hit_and_run_threshold", "hosts", "variables", "link_access", "plain_params", "search", "sign_in", "session_cookie", "categories", "added_dub", "source"]))]
pub struct Adapter {
    /// The site's name as pages show it, like `Example Tracker`.
    ///
    /// An adapter with a name is offered under trackers. One without is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The site's address, filled in for each new tracker.
    ///
    /// It becomes the `url` of each new tracker that uses this adapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The default limit for trackers that use this adapter.
    ///
    /// If empty, 10 requests a minute with at most 5 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// At `10%` done, stopping a download counts as a hit and run.
    ///
    /// The default for trackers that use this adapter: a share of the whole torrent, from which
    /// Bowerbird never cancels a download for a better release. If empty, it always may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = Percent::whole(10))]
    pub hit_and_run_threshold: Option<Percent>,
    /// The only other hosts the adapter may reach.
    ///
    /// It may contact these and the host of the tracker's `url`, and a link with a key goes
    /// only there. Write each name in full, like `api.tracker.example`.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// The values each tracker that uses this adapter fills in.
    ///
    /// Its keys and passwords, and anything else that differs by site, such as a header's name.
    #[serde(default)]
    pub variables: Vec<Variable>,
    /// Secrets the site puts in its download links, like a passkey.
    ///
    /// Each is written `name=value`. They are read from the site's answers and hidden like any
    /// other secret.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link_access: Vec<String>,
    /// Non-secret query values in links and pages, like `id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plain_params: Vec<String>,
    /// What the site can be searched for: films, shows or both.
    ///
    /// If empty, it is never searched. A tracker is used for these kinds alone; `search_for` narrows them.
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
    /// A release whose name and category state only this language holds the original too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_dub: Option<Language>,
    /// The script itself, in Rhai.
    ///
    /// `feed_request`, `search_request` and `login` build the requests to the site, and `parse`
    /// reads its answers.
    #[schemars(extend("x-code" = true))]
    pub source: String,
}

impl Adapter {
    /// For a look at a site no Adapter reads yet: no values, no sign-in, no other hosts. A look
    /// calls neither function; the check of an unsaved Adapter wants both.
    pub(crate) fn for_a_look() -> Self {
        Self {
            source: "fn feed_request(feed) { #{ url: feed.url } } fn parse(response) { #{ listings: [] } }"
                .to_owned(),
            ..Self::default()
        }
    }

    /// Whether it is what Bowerbird ships under `id`.
    pub(crate) fn is_shipped(&self, id: &AdapterId) -> bool {
        shipped().get(id) == Some(self)
    }

    /// Whether a Tracker using it signs in with the site's form.
    pub fn signs_in(&self) -> bool {
        self.sign_in.contains(&SignIn::Form)
    }

    /// Whether the site tells some of its variables.
    pub(crate) fn finds_variables(&self) -> bool {
        self.variables.iter().any(|variable| variable.found)
    }

    /// Refuses a search for a Kind the header does not list: none would be sent.
    pub(crate) fn searches(&self, kind: Kind) -> Result<(), OperationError> {
        if self.search.contains(&kind) {
            return Ok(());
        }
        Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!(
                "the adapter's `search` does not list {kind}, so its site is never searched for one"
            ),
        )
        .with_hint(format!("add {kind} to `search` if the site has them")))
    }

    /// Every category in the header: what the Feed names.
    pub(crate) fn site_categories(&self) -> Vec<String> {
        self.categories.keys().cloned().collect()
    }

    /// The categories the header maps to `kind`.
    pub(crate) fn kind_categories(&self, kind: Kind) -> Vec<String> {
        (self.categories.iter())
            .filter(|(_, mapped)| **mapped == kind)
            .map(|(category, _)| category.clone())
            .collect()
    }

    /// What `tracker` lacks of its variables, or sets that is none of them.
    pub fn tracker_errors(&self, tracker: &Tracker) -> Vec<ValidationError> {
        variable::tracker_errors(&self.variables, tracker)
    }
}

impl ConfigKind for Adapter {
    const KEY: &'static str = "adapter";
    const FILE: &'static str = "adapters";
    type Id = AdapterId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if let Some(url) = &self.url {
            errors.extend(url_field::check("url", url, Some("variables")));
        }
        errors.extend(check_threshold(self.hit_and_run_threshold));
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
        errors
    }
}

/// For `Config::kind_checked`.
pub fn check_saved_adapter(adapter: &Adapter, was: Option<&Adapter>) -> Vec<ValidationError> {
    RateLimit::check_saved(
        "rate_limit",
        adapter.rate_limit,
        was.and_then(|was| was.rate_limit),
    )
}

/// For `Config::kind_checked`.
pub fn validate_adapter(
    scripts: &Arc<ScriptHost>,
) -> impl Fn(&Adapter, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    let scripts = Arc::clone(scripts);
    move |adapter, _: &SaveItems| check_source(&scripts, adapter)
}

#[cfg(test)]
mod tests {
    use crate::script::ScriptLimits;

    use super::*;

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
            hit_and_run_threshold: None,
            hosts: vec!["https://x".to_owned()],
            variables: vec![Variable {
                name: "Api-Key".to_owned(),
                label: "Key".to_owned(),
                help: None,
                secret: true,
                optional: false,
                found: false,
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
