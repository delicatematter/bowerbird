use std::collections::BTreeMap;

use bowerbird_core::id::{AdapterId, TrackerId};
use bowerbird_core::{
    ConfigKind, InSave, Kind, Percent, SaveItems, Title, ValidationError, text_enum, url_field,
};
use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use bowerbird_core::{SeedingRule, UsedForRule};

use crate::adapter::Adapters;
use crate::adapter_config::Adapter;

/// A tracker, defined in `config/trackers.yaml`. Its own keys are flat; the page groups them.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(extend("x-order" = OWN_KEYS))]
#[schemars(extend("additionalProperties" = json!({
    "$ref": "#/$defs/SecretName",
    "description": "The keys or passwords this site needs.\n\nEach under the name its adapter \
        gives it, like `api_key`. Each is kept as a secret, and the adapter never sees its value.",
})))]
pub struct Tracker {
    /// Use this site.
    ///
    /// When off, Bowerbird never calls it: no search, no feed, no sign-in. Its settings and
    /// secrets stay.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The site's address.
    ///
    /// Bowerbird may always reach this host, as well as the hosts its adapter lists.
    #[schemars(example = "https://tracker.example/")]
    pub url: String,
    /// An HTTP proxy every call to this site goes through.
    ///
    /// As `http://host:port`. If none, Bowerbird reaches the site directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "http://127.0.0.1:3128")]
    pub proxy: Option<String>,
    /// The adapter that talks to this site.
    ///
    /// One of those under adapters.
    #[schemars(example = "example-tracker".to_owned())]
    pub adapter: AdapterId,
    /// The site's name.
    ///
    /// Every page calls the tracker by it. A new one needs it; one saved without goes by its
    /// adapter's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "Example Tracker")]
    pub name: Option<String>,
    /// The values its adapter asks for that are no secret.
    ///
    /// By name, as the adapter's `variables` lists them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(example = BTreeMap::from([("key_header", "X-Api-Key")]))]
    pub variables: BTreeMap<String, String>,
    /// How often to call this site.
    ///
    /// If empty, the limit its adapter sets, or else 10 requests a minute with at most 5 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// When Bowerbird removes finished downloads from the client.
    ///
    /// The library file stays. If empty, unmanaged: Bowerbird removes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_seeded: Option<SeedingRule>,
    /// Cross-seed downloads from your other trackers to this one.
    #[serde(default, skip_serializing_if = "CrossSeeding::is_default")]
    pub cross_seeding: CrossSeeding,
    /// At `10%` done, stopping a download counts as a hit and run.
    ///
    /// A share of the whole torrent. From there on Bowerbird never cancels it for a better
    /// release: it marks the title `search_again` and searches once it is done. If empty, what
    /// its adapter sets, or else a download may always be canceled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = Percent::whole(10))]
    pub hit_and_run_threshold: Option<Percent>,
    /// Check this site's newest releases regularly.
    ///
    /// It takes any that are wanted. When off, nothing asks this site by itself: only a search
    /// you or an agent start, and the first search for something new.
    #[serde(default = "default_true")]
    pub check_new_releases: bool,
    /// The most pages of results to read per search.
    #[serde(default = "default_pages_per_search")]
    pub pages_per_search: u32,
    /// The films and shows it is searched for.
    ///
    /// Its feed's releases count only for these too. Narrows the kinds its adapter searches; if
    /// empty, every one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub search_for: Vec<UsedForRule>,
    /// Points added to the score of its releases of films.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub film_points: i64,
    /// Points added to the score of its releases of shows.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub show_points: i64,
    /// The site's number in Prowlarr, if it is reached through one.
    ///
    /// Bowerbird sets it, and keeps this tracker's `name`, `url`, `adapter`, `variables` and
    /// `api_key` as Prowlarr has them. Once Prowlarr has no such site, the tracker goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prowlarr: Option<u32>,
    /// The name in Prowlarr of the RSS feed this tracker reads.
    ///
    /// Bowerbird sets it, so Prowlarr does not bring the same feed in again once this tracker has
    /// another name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "Example Films")]
    pub prowlarr_feed: Option<String>,
    /// Every other key: the secret of each secret variable of its adapter.
    #[serde(flatten)]
    pub access: BTreeMap<String, SecretName>,
}

text_enum! {
    /// What of a release must be the very same to cross-seed it.
    pub enum CrossSeedMatch ("match") {
        /// Every file.
        Strict = "strict",
        /// The video. Its other files are downloaded.
        Partial = "partial",
    }
}

/// A tracker's `cross_seeding`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "match"]))]
pub struct CrossSeeding {
    /// Cross-seeds downloads from your other trackers to this one.
    ///
    /// This tracker may count each one as a full download. Once a download is placed, a release
    /// of this tracker with the very same files is added to the download client over them.
    pub enabled: bool,
    /// `strict` takes only the very same files.
    ///
    /// `partial` also takes a release with the same video and downloads its other files, into a
    /// folder of its own that holds hard links to the videos. `security.max_partial_download`
    /// limits what it downloads.
    #[serde(rename = "match", default = "strict")]
    pub takes: CrossSeedMatch,
}

impl Default for CrossSeeding {
    fn default() -> Self {
        Self {
            enabled: false,
            takes: strict(),
        }
    }
}

impl CrossSeeding {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn strict() -> CrossSeedMatch {
    CrossSeedMatch::Strict
}

/// The keys no Adapter may name a variable.
pub(crate) const OWN_KEYS: [&str; 17] = [
    "enabled",
    "url",
    "proxy",
    "adapter",
    "name",
    "variables",
    "rate_limit",
    "remove_seeded",
    "cross_seeding",
    "hit_and_run_threshold",
    "check_new_releases",
    "pages_per_search",
    "search_for",
    "film_points",
    "show_points",
    "prowlarr",
    "prowlarr_feed",
];

impl Tracker {
    /// The part of an item, as its file has it, that says where its Secrets go: its `url`,
    /// `proxy`, `adapter` and the Secrets it names. No other field can fail it, so a Tracker that
    /// is off has one too. `None` without an address or an Adapter.
    pub fn reach(item: &Value) -> Option<Self> {
        let reach = item.as_object()?.iter().filter(|(key, value)| {
            matches!(key.as_str(), "url" | "proxy" | "adapter")
                || !OWN_KEYS.contains(&key.as_str())
                    && (value.as_str()).is_some_and(|name| SecretName::try_new(name).is_ok())
        });
        let reach = reach.map(|(key, value)| (key.clone(), value.clone()));
        serde_json::from_value(Value::Object(reach.collect())).ok()
    }

    /// The seeding rule Bowerbird follows for this Tracker's downloads: conditions saved
    /// under Unmanaged are dropped.
    pub fn seeding_rule(&self) -> SeedingRule {
        (self.remove_seeded.clone())
            .filter(|rule| rule.enabled)
            .unwrap_or(SeedingRule::UNMANAGED)
    }

    /// Whether its Feed counts for `title`. The Adapter's `search` Kinds bound it (see
    /// [`kinds_used_for`]) and `search_for` narrows them.
    pub fn used_for(&self, title: &Title, searches: &[Kind]) -> bool {
        let rules = &self.search_for;
        kinds_used_for(searches).contains(&title.kind)
            && (rules.is_empty() || rules.iter().any(|r| r.matches(title)))
    }

    /// Whether it is searched for `title`: never on an Adapter with no `search`.
    pub fn searched_for(&self, title: &Title, searches: &[Kind]) -> bool {
        searches.contains(&title.kind) && self.used_for(title, searches)
    }

    pub fn points(&self, kind: Kind) -> i64 {
        match kind {
            Kind::Film => self.film_points,
            Kind::Show => self.show_points,
        }
    }
}

/// The Kinds a Tracker on an Adapter searching `searches` is used for while its
/// `search_for` is empty: an Adapter that lists none has a Feed alone, which counts
/// for every Kind.
pub fn kinds_used_for(searches: &[Kind]) -> &[Kind] {
    if searches.is_empty() {
        Kind::ALL
    } else {
        searches
    }
}

fn is_zero(points: &i64) -> bool {
    *points == 0
}

fn default_true() -> bool {
    true
}

/// Also keeps `page * page_size` far from overflowing.
pub(crate) const MAX_PAGES: u32 = 100;

pub(crate) fn default_pages_per_search() -> u32 {
    3
}

impl ConfigKind for Tracker {
    const KEY: &'static str = "tracker";
    const FILE: &'static str = "trackers";
    type Id = TrackerId;
    const SECRETS_FIRST: bool = true;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        errors.extend(url_field::check("url", &self.url, Some("api_key")));
        if let Some(proxy) = &self.proxy {
            errors.extend(url_field::check_proxy("proxy", proxy));
        }
        if let Some(name) = &self.name
            && (name.trim().is_empty() || name.contains(char::is_control))
        {
            errors.push(ValidationError::new("name", "one line of text"));
        }
        if !(1..=MAX_PAGES).contains(&self.pages_per_search) {
            errors.push(ValidationError::new(
                "pages_per_search",
                format!("a whole number from 1 to {MAX_PAGES}"),
            ));
        }
        if let Some(rule) = &self.remove_seeded {
            errors.extend(rule.validate());
        }
        errors.extend(check_threshold(self.hit_and_run_threshold));
        errors
    }
}

fn needs_name(tracker: &Tracker) -> Vec<ValidationError> {
    if tracker.name.is_some() {
        return Vec::new();
    }
    vec![ValidationError::new(
        "name",
        "the site's name, as pages show it",
    )]
}

/// For `Config::kind_checked`: [`needs_name`] and [`RateLimit::check_saved`].
pub fn check_saved_tracker(tracker: &Tracker, was: Option<&Tracker>) -> Vec<ValidationError> {
    let mut errors = needs_name(tracker);
    errors.extend(RateLimit::check_saved(
        "rate_limit",
        tracker.rate_limit,
        was.and_then(|was| was.rate_limit),
    ));
    errors
}

/// For `Config::kind_checked`: a Tracker names an Adapter that exists, saved or in the same
/// save, and gives the variables it needs.
pub fn validate_tracker(
    adapters: Adapters,
) -> impl Fn(&Tracker, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    move |tracker, save_items| {
        let adapter_id = &tracker.adapter;
        let adapter = match save_items.get::<Adapter>(adapter_id) {
            Some(InSave::Saved(adapter)) => Some(adapter),
            Some(InSave::Deleted) => {
                let message = format!("uses {adapter_id}, which this save removes");
                return vec![ValidationError::new("adapter", message)];
            }
            Some(InSave::Refused) => return Vec::new(),
            None => adapters.get(adapter_id),
        };
        let Some(adapter) = adapter else {
            // Not the id: what was typed may be a secret (invariant 6).
            return vec![ValidationError::new("adapter", "no such adapter")];
        };
        adapter.tracker_errors(tracker)
    }
}

/// Refuses a share no download can be at or past, and 0%, which every one is.
pub(crate) fn check_threshold(at: Option<Percent>) -> Option<ValidationError> {
    at.filter(|at| !(at.value() > 0.0 && at.value() <= 100.0))
        .map(|_| ValidationError::new("hit_and_run_threshold", "more than 0% and at most 100%"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bowerbird_core::Tag;
    use bowerbird_core::id::TitleId;

    fn tracker(rules: serde_json::Value) -> Tracker {
        let mut body = json!({"url": "https://tracker.example/", "adapter": "example-token"});
        if let (Some(body), Some(rules)) = (body.as_object_mut(), rules.as_object()) {
            body.extend(rules.clone());
        }
        serde_json::from_value(body).unwrap()
    }

    fn title(kind: Kind, tags: &[&str]) -> Title {
        Title {
            id: TitleId::generate(),
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            ..Title::new(kind, "A Made Up Title", None)
        }
    }

    #[test]
    fn a_tracker_saved_before_search_for_and_points_reads_with_neither() {
        let saved = tracker(json!({"check_new_releases": false}));
        assert!(saved.search_for.is_empty());
        assert_eq!((saved.points(Kind::Film), saved.points(Kind::Show)), (0, 0));
    }

    #[test]
    fn a_tracker_needs_a_name() {
        assert_eq!(needs_name(&tracker(json!({"name": "Harbor"}))), []);
        assert_eq!(needs_name(&tracker(json!({}))).len(), 1);
    }

    /// A Tracker saved before `match` is Strict.
    #[test]
    fn cross_seeding_is_strict_until_it_says_partial() {
        for (saved, takes) in [
            (json!({"enabled": true}), CrossSeedMatch::Strict),
            (
                json!({"enabled": true, "match": "partial"}),
                CrossSeedMatch::Partial,
            ),
        ] {
            let read = tracker(json!({"cross_seeding": saved})).cross_seeding;
            assert_eq!(read.takes, takes);
        }
    }

    /// A Tracker saved before `proxy` reaches its site directly.
    #[test]
    fn a_tracker_saved_before_proxy_reads_with_none() {
        assert_eq!(tracker(json!({})).proxy, None);
    }

    /// 0% would hold every download, and past 100% none.
    #[test]
    fn a_share_to_finish_from_is_above_0_and_at_most_100_percent() {
        for (at, refused) in [
            ("0%", true),
            ("0.5%", false),
            ("100%", false),
            ("101%", true),
        ] {
            let errors = tracker(json!({"hit_and_run_threshold": at})).validate();
            let named = errors
                .iter()
                .any(|error| error.field == "hit_and_run_threshold");
            assert_eq!(named, refused, "{at}");
        }
    }

    /// The refusal names the field, never the address.
    #[test]
    fn a_bad_proxy_is_refused_at_save_by_its_field() {
        let fields = |proxy: &str| -> Vec<String> {
            let errors = tracker(json!({"proxy": proxy})).validate();
            assert!(!format!("{errors:?}").contains("s3cr3t"), "{errors:?}");
            errors.into_iter().map(|error| error.field).collect()
        };
        assert_eq!(fields("http://127.0.0.1:3128"), Vec::<String>::new());
        for proxy in [
            "socks5://127.0.0.1:1080",
            "https://127.0.0.1:3128",
            "http://127.0.0.1",
            "http://user:s3cr3t@127.0.0.1:3128",
        ] {
            assert_eq!(fields(proxy), ["proxy"], "{proxy}");
        }
    }

    #[test]
    fn used_for_follows_the_issues_examples() {
        let film = title(Kind::Film, &[]);
        let show = title(Kind::Show, &[]);
        let anime = title(Kind::Show, &["anime"]);
        let both = [Kind::Film, Kind::Show];
        // Shows only.
        let shows = tracker(json!({"search_for": [{"kind": "show"}]}));
        assert!(!shows.used_for(&film, &both));
        assert!(shows.used_for(&show, &both) && shows.used_for(&anime, &both));
        // General: used for everything.
        let plain = tracker(json!({}));
        assert!(plain.used_for(&film, &both) && plain.used_for(&anime, &both));
    }

    /// Each Kind reads its own number, and a negative one stays negative.
    #[test]
    fn a_trackers_show_points_are_for_shows_and_its_film_points_for_films() {
        let both = tracker(json!({"film_points": -40, "show_points": 300}));
        assert_eq!(both.points(Kind::Show), 300);
        assert_eq!(both.points(Kind::Film), -40);
    }

    #[test]
    fn the_adapters_search_kinds_bound_it_and_a_rule_only_narrows() {
        let film = title(Kind::Film, &[]);
        let show = title(Kind::Show, &[]);
        let plain = tracker(json!({}));
        assert!(!plain.used_for(&film, &[Kind::Show]));
        assert!(plain.used_for(&show, &[Kind::Show]));
        assert!(plain.used_for(&film, &[]), "a feed-only adapter");
        let films = tracker(json!({"search_for": [{"kind": "film"}]}));
        assert!(!films.used_for(&film, &[Kind::Show]));
        assert!(!films.used_for(&show, &[Kind::Show]));
        assert!(films.used_for(&film, &[]), "a feed-only adapter");
        assert!(films.searched_for(&film, &[Kind::Film]));
        assert!(!films.searched_for(&film, &[]), "a feed-only adapter");
        assert!(!films.searched_for(&show, &[Kind::Film, Kind::Show]));
    }

    /// BEHAVIORS.md 5.8: Unmanaged is the default, and a ratio or seed time saved under it is
    /// not followed.
    #[test]
    fn unmanaged_is_the_default_and_ignores_what_was_saved_under_it() {
        assert_eq!(tracker(json!({})).seeding_rule(), SeedingRule::UNMANAGED);
        let unmanaged =
            tracker(json!({"remove_seeded": {"enabled": false, "ratio": 2, "seed_time": "3d"}}));
        assert_eq!(unmanaged.seeding_rule(), SeedingRule::UNMANAGED);
        let managed = tracker(json!({"remove_seeded": {
            "enabled": true, "ratio": 2, "seed_time": "3d", "remove_when": "all",
        }}));
        let rule = SeedingRule {
            enabled: true,
            ratio: Some(2.0),
            seed_time: Some(bowerbird_core::Span::days(3)),
            remove_when: bowerbird_core::RemoveWhen::All,
        };
        assert_eq!(managed.seeding_rule(), rule);
    }
}
