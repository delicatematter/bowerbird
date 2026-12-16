use std::collections::BTreeMap;

use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::{ConfigKind, Kind, Title, ValidationError, url_field};
use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use bowerbird_core::{PlacementRule, SeedingRule};

/// A Tracker, defined in `config/trackers/<id>.yaml`. Each key sits under the section its
/// page shows it in (#1805).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["site", "script", "rate_limit", "seeding", "searching"]))]
pub struct Tracker {
    /// The site and how to reach it.
    pub site: Site,
    /// The script that talks to this site.
    ///
    /// A built-in one or one of your own.
    // #1810: named under a section with the Adapter rename.
    #[schemars(example = "tracker_three".to_owned())]
    pub script: AdapterId,
    /// How often to call this site.
    ///
    /// If empty, the limit its script sets, or else 10 requests a minute with at most 5 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// When Bowerbird removes this Tracker's downloads.
    ///
    /// If empty, Unmanaged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seeding: Option<SeedingRule>,
    /// What it is searched for, and how.
    #[serde(default)]
    pub searching: Searching,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["on", "url", "proxy", "access"]))]
pub struct Site {
    /// Use this site.
    ///
    /// When off, Bowerbird never calls it: no search, no Feed, no sign-in. Its settings and
    /// Secrets stay.
    #[serde(default = "default_true")]
    pub on: bool,
    /// The site's address.
    ///
    /// Bowerbird may always reach this host, as well as the hosts its script lists.
    #[schemars(example = "https://tracker.example/")]
    pub url: String,
    /// An HTTP proxy every call to this site goes through.
    ///
    /// As `http://host:port`. If none, Bowerbird reaches the site directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "http://127.0.0.1:3128")]
    pub proxy: Option<String>,
    /// The keys or passwords this site needs.
    ///
    /// Each under the name its script gives it, like `api_key`. Each is kept as a Secret, and the
    /// script never sees its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, SecretName>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["feed", "max_pages", "priority", "used_for", "preferred_for"]))]
pub struct Searching {
    /// Check this site's newest Releases regularly.
    ///
    /// It takes any that are wanted. When off, Missing search searches it for what is missing
    /// instead.
    // Page copy (served as the field's tooltip), so the Schedule's words, not `missing_search`.
    #[serde(default = "default_true")]
    pub feed: bool,
    /// The most pages of results to read per search.
    #[serde(default = "default_max_pages")]
    #[schemars(example = 3)]
    pub max_pages: u32,
    /// Breaks ties: the lower number wins.
    ///
    /// When two releases are equally good, seeders included, the one from the Tracker with the
    /// lower number is taken. A Tracker without a number comes after every one that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = 1)]
    pub priority: Option<u32>,
    /// The films and shows it is searched for.
    ///
    /// Its Feed's Releases count only for these too. Narrows the Kinds its script searches; if
    /// empty, every one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_for: Vec<PlacementRule>,
    /// The films and shows its Releases win for, inside a Level.
    ///
    /// Its Release beats other Trackers' before size and seeders count. A higher Level from
    /// any Tracker still wins. If empty, preferred for nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preferred_for: Vec<PlacementRule>,
}

impl Default for Searching {
    fn default() -> Self {
        Self {
            feed: true,
            max_pages: default_max_pages(),
            priority: None,
            used_for: Vec::new(),
            preferred_for: Vec::new(),
        }
    }
}

impl Tracker {
    /// The seeding rule Bowerbird follows for this Tracker's downloads: conditions saved
    /// under Unmanaged are dropped.
    pub fn seeding_rule(&self) -> SeedingRule {
        (self.seeding.clone())
            .filter(|rule| rule.managed)
            .unwrap_or(SeedingRule::UNMANAGED)
    }

    /// Whether it is searched for `title`, and its Feed counts for it. The script's `search`
    /// Kinds bound it (Tracker One's lists only `show`, see [`kinds_used_for`]) and
    /// `searching.used_for` narrows them.
    pub fn used_for(&self, title: &Title, searches: &[Kind]) -> bool {
        let rules = &self.searching.used_for;
        kinds_used_for(searches).contains(&title.kind)
            && (rules.is_empty() || rules.iter().any(|r| r.matches(title)))
    }

    pub fn preferred_for(&self, title: &Title) -> bool {
        (self.searching.preferred_for.iter()).any(|rule| rule.matches(title))
    }
}

/// The Kinds a Tracker on a script searching `searches` is used for while its
/// `searching.used_for` is empty: a script that lists none has a Feed alone, which counts
/// for every Kind.
pub fn kinds_used_for(searches: &[Kind]) -> &[Kind] {
    if searches.is_empty() {
        Kind::ALL
    } else {
        searches
    }
}

fn default_true() -> bool {
    true
}

/// Also keeps `page * page_size` far from overflowing.
pub(crate) const MAX_PAGES: u32 = 100;

pub(crate) fn default_max_pages() -> u32 {
    3
}

impl ConfigKind for Tracker {
    const KEY: &'static str = "tracker";
    const FOLDER: &'static str = "trackers";
    type Id = IndexerId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let site = &self.site;
        errors.extend(url_field::check("site.url", &site.url, Some("site.access")));
        if let Some(proxy) = &site.proxy {
            errors.extend(url_field::check_proxy("site.proxy", proxy));
        }
        if !(1..=MAX_PAGES).contains(&self.searching.max_pages) {
            errors.push(ValidationError::new(
                "searching.max_pages",
                format!("a whole number from 1 to {MAX_PAGES}"),
            ));
        }
        if let Some(seeding) = &self.seeding {
            errors.extend(seeding.validate());
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{ExternalIds, Tag};
    use serde_json::json;

    use super::*;

    fn tracker(rules: serde_json::Value) -> Tracker {
        let mut body = json!({"site": {"url": "https://tracker.example/"}, "script": "tracker_two"});
        if let (Some(body), Some(rules)) = (body.as_object_mut(), rules.as_object()) {
            body.extend(rules.clone());
        }
        serde_json::from_value(body).unwrap()
    }

    fn title(kind: Kind, tags: &[&str]) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: "A Made Up Title".into(),
            year: None,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            removed: false,
            needs_pick: false,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
        }
    }

    #[test]
    fn a_tracker_saved_before_used_for_and_preferred_for_reads_with_neither() {
        let saved = tracker(json!({"searching": {"priority": 1, "feed": false}}));
        assert!(saved.searching.used_for.is_empty());
        assert!(saved.searching.preferred_for.is_empty());
    }

    /// #1763: a Tracker saved before `proxy` reaches its site directly.
    #[test]
    fn a_tracker_saved_before_proxy_reads_with_none() {
        assert_eq!(tracker(json!({})).site.proxy, None);
    }

    /// The refusal names the field, never the address.
    #[test]
    fn a_bad_proxy_is_refused_at_save_by_its_field() {
        let fields = |proxy: &str| -> Vec<String> {
            let site = json!({"url": "https://tracker.example/", "proxy": proxy});
            let errors = tracker(json!({"site": site})).validate();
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
            assert_eq!(fields(proxy), ["site.proxy"], "{proxy}");
        }
    }

    #[test]
    fn used_for_and_preferred_for_follow_the_issues_examples() {
        let film = title(Kind::Film, &[]);
        let show = title(Kind::Show, &[]);
        let anime = title(Kind::Show, &["anime"]);
        let both = [Kind::Film, Kind::Show];
        // Shows only: used and preferred for shows alone.
        let shows = tracker(
            json!({"searching": {"used_for": [{"kind": "show"}], "preferred_for": [{"kind": "show"}]}}),
        );
        assert!(!shows.used_for(&film, &both));
        assert!(shows.used_for(&show, &both) && shows.used_for(&anime, &both));
        assert!(!shows.preferred_for(&film) && shows.preferred_for(&show));
        // General, best for anime.
        let general =
            tracker(json!({"searching": {"preferred_for": [{"kind": "show", "tags": ["anime"]}]}}));
        assert!(general.used_for(&film, &both) && general.used_for(&show, &both));
        assert!(general.preferred_for(&anime) && !general.preferred_for(&show));
        // General: used for everything, preferred for nothing.
        let plain = tracker(json!({}));
        assert!(plain.used_for(&film, &both) && plain.used_for(&anime, &both));
        assert!(!plain.preferred_for(&film) && !plain.preferred_for(&anime));
    }

    #[test]
    fn the_scripts_search_kinds_bound_it_and_a_rule_only_narrows() {
        let film = title(Kind::Film, &[]);
        let show = title(Kind::Show, &[]);
        let plain = tracker(json!({}));
        assert!(!plain.used_for(&film, &[Kind::Show]));
        assert!(plain.used_for(&show, &[Kind::Show]));
        assert!(plain.used_for(&film, &[]), "a Feed-only script");
        let films = tracker(json!({"searching": {"used_for": [{"kind": "film"}]}}));
        assert!(!films.used_for(&film, &[Kind::Show]));
        assert!(!films.used_for(&show, &[Kind::Show]));
        assert!(films.used_for(&film, &[]), "a Feed-only script");
    }

    /// BEHAVIORS.md 5.8: Unmanaged is the default, and a ratio or seed time saved under it is
    /// not followed.
    #[test]
    fn unmanaged_is_the_default_and_ignores_what_was_saved_under_it() {
        assert_eq!(tracker(json!({})).seeding_rule(), SeedingRule::UNMANAGED);
        let unmanaged =
            tracker(json!({"seeding": {"managed": false, "ratio": 2, "seed_time": "3d"}}));
        assert_eq!(unmanaged.seeding_rule(), SeedingRule::UNMANAGED);
        let managed = tracker(json!({"seeding": {
            "managed": true, "ratio": 2, "seed_time": "3d", "remove_when": "all",
        }}));
        let rule = SeedingRule {
            managed: true,
            ratio: Some(2.0),
            seed_time: Some(bowerbird_core::Span::days(3)),
            remove_when: bowerbird_core::RemoveWhen::All,
        };
        assert_eq!(managed.seeding_rule(), rule);
    }
}
