//! The one scrubber and key scan for Fixtures recorded from a real service. Both go by a
//! key's look: 16 or more letters and digits in a row, with at least one of each. Only
//! fields and query parameters a folder's [`ScrubRules`] name in `as_is` are let through.

#[cfg(test)]
use std::fmt;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

/// What a scrubbed value becomes.
const SCRUBBED: &str = "SCRUBBED";

/// How the Fixtures in one folder are scrubbed and scanned.
pub struct ScrubRules {
    /// The folder, from the repo root.
    pub folder: &'static str,
    /// The only fields kept, at any depth; `name*` keeps every field starting `name`.
    pub keep: &'static [&'static str],
    /// Fields and query parameters left as they are: ids, and words the site chose.
    /// `file?name` is the parameter only on links to `file`, so an account id under the
    /// same name elsewhere is still scrubbed.
    pub as_is: &'static [&'static str],
}

/// Every folder of recorded Fixtures, with what was kept when they were recorded.
pub const SCRUB_RULES: &[ScrubRules] = &[
    ScrubRules {
        folder: "crates/bowerbird-skyhook/tests/fixtures/recorded",
        keep: &[
            "absoluteEpisodeNumber",
            "airDate",
            "alternativeTitles",
            "aniListIds",
            "anidbIds",
            "coverType",
            "description",
            "episodeNumber",
            "episodes",
            "firstAired",
            "genres",
            "images",
            "imdbId",
            "language",
            "lastAired",
            "malIds",
            "message",
            "name",
            "network",
            "originalCountry",
            "originalLanguage",
            "originalNetwork",
            "overview",
            "runtime",
            "seasonNumber",
            "seasons",
            "slug",
            "status",
            "title",
            "tmdbId",
            "tvMazeId",
            "tvRageId",
            "tvdbId",
            "url",
        ],
        as_is: &["slug"],
    },
    ScrubRules {
        folder: "crates/bowerbird-radarr-metadata/tests/fixtures/recorded",
        keep: &[
            "AlternativeTitles",
            "Collection",
            "CoverType",
            "DigitalRelease",
            "Genres",
            "Images",
            "ImdbId",
            "InCinema",
            "Keywords",
            "Language",
            "Name",
            "OriginalLanguage",
            "OriginalTitle",
            "Overview",
            "PhysicalRelease",
            "Premier",
            "Runtime",
            "Status",
            "Studio",
            "Title",
            "TitleSlug",
            "TmdbId",
            "Type",
            "Url",
            "Year",
        ],
        as_is: &["Url"],
    },
    ScrubRules {
        folder: "crates/bowerbird-tmdb/tests/fixtures/recorded",
        keep: &[
            "adult",
            "air_date",
            "alternative_titles",
            "budget",
            "certification",
            "descriptors",
            "episode_count",
            "episode_number",
            "episode_run_time",
            "episode_type",
            "episodes",
            "external_ids",
            "facebook_id",
            "first_air_date",
            "freebase_id",
            "freebase_mid",
            "genres",
            "id",
            "imdb_id",
            "in_production",
            "instagram_id",
            "iso_3166_1",
            "iso_639_1",
            "keywords",
            "languages",
            "last_air_date",
            "media_type",
            "movie_results",
            "name",
            "networks",
            "note",
            "number_of_episodes",
            "number_of_seasons",
            "origin_country",
            "original_language",
            "original_name",
            "original_title",
            "overview",
            "page",
            "person_results",
            "poster_path",
            "production_companies",
            "production_countries",
            "release_date",
            "release_dates",
            "results",
            "revenue",
            "season/*",
            "season_number",
            "seasons",
            "softcore",
            "status",
            "title",
            "titles",
            "total_pages",
            "total_results",
            "tv_episode_results",
            "tv_results",
            "tv_season_results",
            "tvdb_id",
            "tvrage_id",
            "twitter_id",
            "type",
            "video",
            "wikidata_id",
        ],
        as_is: &["poster_path"],
    },
    ScrubRules {
        folder: "crates/bowerbird-import/tests/fixtures/recorded",
        keep: &[
            "episodeFileCount",
            "episodeFileId",
            "episodeNumber",
            "hasFile",
            "id",
            "imdbId",
            "monitorNewItems",
            "monitored",
            "movieFile",
            "path",
            "seasonNumber",
            "seasons",
            "seriesType",
            "statistics",
            "tags",
            "title",
            "tmdbId",
            "tvdbId",
            "year",
        ],
        as_is: &[],
    },
    ScrubRules {
        folder: "crates/bowerbird-qbittorrent/tests/fixtures/recorded-5.3.1",
        keep: &[
            "added_on",
            "amount_left",
            "auto_tmm",
            "availability",
            "category",
            "comment",
            "completed",
            "completion_on",
            "connections_count",
            "connections_limit",
            "content_path",
            "created_by",
            "creation_date",
            "dl_limit",
            "dlspeed",
            "download_path",
            "downloaded",
            "downloaded_session",
            "eta",
            "f_l_piece_prio",
            "force_start",
            "has_metadata",
            "hash",
            "inactive_seeding_time_limit",
            "index",
            "infohash_v1",
            "infohash_v2",
            "is_seed",
            "last_activity",
            "magnet_uri",
            "max_inactive_seeding_time",
            "max_ratio",
            "max_seeding_time",
            "name",
            "num_complete",
            "num_incomplete",
            "num_leechs",
            "num_seeds",
            "piece_range",
            "piece_size",
            "pieces_have",
            "pieces_num",
            "popularity",
            "priority",
            "private",
            "progress",
            "ratio",
            "ratio_limit",
            "reannounce",
            "root_path",
            "save_path",
            "seeding_time",
            "seeding_time_limit",
            "seen_complete",
            "seq_dl",
            "share_limit_action",
            "share_limits_mode",
            "size",
            "state",
            "super_seeding",
            "tags",
            "time_active",
            "total_size",
            "total_wasted",
            "tracker",
            "trackers_count",
            "up_limit",
            "uploaded",
            "uploaded_session",
            "upspeed",
        ],
        as_is: &["infohash_v2", "xt", "dn", "xl"],
    },
    ScrubRules {
        folder: "crates/bowerbird-indexers/scripts/tracker_one/fixtures",
        keep: &[
            "body",
            "bytes",
            "cache-control",
            "content-length",
            "content-type",
            "date",
            "dropped",
            "episodes",
            "failure",
            "function",
            "headers",
            "ids",
            "imdb_id",
            "info_hash",
            "info_url",
            "leechers",
            "link",
            "listings",
            "name",
            "next",
            "packs",
            "published_at",
            "response",
            "seed_rule",
            "seeders",
            "server",
            "site_id",
            "state",
            "status",
            "tmdb_id",
            "tvdb_id",
            "url",
            "vary",
            "yields",
        ],
        as_is: &[
            "torrents.php?action",
            "torrents.php?id",
            "list.php?torrentid",
        ],
    },
    ScrubRules {
        folder: "crates/bowerbird-indexers/scripts/tracker_three/fixtures",
        keep: &[
            "body",
            "bytes",
            "cache-control",
            "content-type",
            "date",
            "dropped",
            "expires",
            "failure",
            "function",
            "headers",
            "ids",
            "imdb_id",
            "info_hash",
            "info_url",
            "leechers",
            "link",
            "listings",
            "location",
            "name",
            "next",
            "pragma",
            "published_at",
            "request",
            "response",
            "seed_rule",
            "seeders",
            "server",
            "set-cookie",
            "site_id",
            "state",
            "status",
            "strict-transport-security",
            "tmdb_id",
            "tvdb_id",
            "url",
            "vary",
            "x-content-type-options",
            "x-lang",
            "x-vhost",
            "x-xss-protection",
            "yields",
        ],
        as_is: &[
            "torrents.php?action",
            "torrents.php?id",
            "list.php?peers",
            "list.php?scope",
            "list.php?category",
            "list.php?category[]",
            "list.php?field",
            "list.php?words",
            "list.php?order",
            "list.php?direction",
            "list.php?page_no",
            "list.php?go_x",
            "list.php?go_y",
            "q",
        ],
    },
    ScrubRules {
        folder: "crates/bowerbird-indexers/scripts/tracker_two/fixtures",
        keep: &[
            "accept-ranges",
            "body",
            "bytes",
            "cache-control",
            "content-length",
            "content-security-policy",
            "content-type",
            "cross-origin-opener-policy",
            "date",
            "dropped",
            "failure",
            "fk",
            "form",
            "function",
            "headers",
            "ids",
            "imdb_id",
            "info_hash",
            "info_url",
            "keep",
            "kf",
            "leechers",
            "link",
            "listings",
            "location",
            "method",
            "name",
            "next",
            "password",
            "pragma",
            "published_at",
            "referrer-policy",
            "request",
            "response",
            "seed_rule",
            "seeders",
            "set-cookie",
            "site_id",
            "state",
            "status",
            "tmdb_id",
            "tvdb_id",
            "url",
            "username",
            "x-content-type-options",
            "x-frame-options",
            "x-xss-protection",
            "yields",
        ],
        as_is: &["details.php?id", "q"],
    },
];

/// The rules for `folder`, from the repo root.
pub fn rules_for(folder: &str) -> Option<&'static ScrubRules> {
    let folder = folder.trim_end_matches('/');
    SCRUB_RULES.iter().find(|rules| rules.folder == folder)
}

/// A run that looks like a key. Says where, never the value: a scan's output lands in
/// logs and transcripts.
#[cfg(test)]
#[derive(Debug)]
struct Found {
    /// The JSON path of the string holding it, `$.a[0].b`.
    at: String,
    length: usize,
}

#[cfg(test)]
impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: a {}-character key", self.at, self.length)
    }
}

/// `value` with only the fields `rules` keep, and every query value and every run that
/// looks like a key not named an id replaced by `SCRUBBED`.
pub fn scrub(value: Value, rules: &ScrubRules) -> Value {
    match value {
        Value::Object(map) => {
            let kept = map.into_iter().filter(|(name, _)| keeps(rules, name));
            let scrubbed = kept.map(|(name, value)| {
                let value = if rules.as_is.contains(&name.as_str()) {
                    value
                } else {
                    scrub(value, rules)
                };
                (name, value)
            });
            Value::Object(scrubbed.collect::<Map<_, _>>())
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|item| scrub(item, rules)).collect())
        }
        Value::String(text) => Value::String(scrub_text(&text, rules.as_is)),
        other => other,
    }
}

/// Every run in `value` that looks like a key and is not named an id.
#[cfg(test)]
fn keys_in(value: &Value, rules: &ScrubRules) -> Vec<Found> {
    let mut found = Vec::new();
    walk(value, rules, "$".to_owned(), &mut found);
    found
}

#[cfg(test)]
fn walk(value: &Value, rules: &ScrubRules, at: String, found: &mut Vec<Found>) {
    match value {
        Value::Object(map) => {
            let named = map
                .iter()
                .filter(|(name, _)| !rules.as_is.contains(&name.as_str()));
            for (name, value) in named {
                walk(value, rules, format!("{at}.{name}"), found);
            }
        }
        Value::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                walk(value, rules, format!("{at}[{index}]"), found);
            }
        }
        Value::String(text) => {
            let keys = pieces(text, rules.as_is).keys;
            found.extend(keys.into_iter().map(|run| Found {
                at: at.clone(),
                length: run.len(),
            }));
        }
        _ => {}
    }
}

fn keeps(rules: &ScrubRules, name: &str) -> bool {
    rules.keep.iter().any(|kept| match kept.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => *kept == name,
    })
}

/// Whether `as_is` names the query parameter `name` on a link to `file`.
fn names(as_is: &[&str], file: &str, name: &str) -> bool {
    as_is.iter().any(|id| match id.split_once('?') {
        Some((on, id)) => on == file && id == name,
        None => *id == name,
    })
}

/// A link's query pair: `?name=value`, `&name=value`, `&amp;name=value` or `;name=value`.
static QUERY: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?:&amp;|[?&;])([A-Za-z0-9_.\[\]%-]+)=([^&;#"'\s<>\\]*)"#));

/// `-` and `_` break a run on purpose: an episode named `N2-O2-Ar-CO2-Ne-He-CH4` is no key.
static RUN: LazyLock<Regex> = LazyLock::new(|| regex(r"[A-Za-z0-9]{16,}"));

#[allow(
    clippy::expect_used,
    reason = "every pattern is a literal, and the tests run each one"
)]
fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("literal pattern compiles")
}

struct Pieces {
    /// What the scrubber replaces: query values not named an id, and runs outside them
    /// that look like keys.
    scrubbed: Vec<Range<usize>>,
    /// What the scan reports: runs that look like keys, outside values named an id.
    keys: Vec<Range<usize>>,
}

fn pieces(text: &str, as_is: &[&str]) -> Pieces {
    let mut pieces = Pieces {
        scrubbed: Vec::new(),
        keys: Vec::new(),
    };
    let mut gap = 0;
    // The file of the link the pairs belong to: `details.php` in `/details.php?id=1`.
    let mut file = "";
    for pair in QUERY.captures_iter(text) {
        let (Some(whole), Some(name), Some(value)) = (pair.get(0), pair.get(1), pair.get(2)) else {
            continue;
        };
        let outside = runs(text, gap..whole.start());
        pieces.keys.extend(outside.iter().cloned());
        pieces.scrubbed.extend(outside);
        gap = whole.end();
        if whole.as_str().starts_with('?') {
            let link = &text[..whole.start()];
            file = link
                .rfind(['/', '"', '\'', ' ', '='])
                .map_or(link, |at| &link[at + 1..]);
        }
        if names(as_is, file, name.as_str()) {
            continue;
        }
        pieces.keys.extend(runs(text, value.range()));
        let left = value.as_str();
        // `⟦access:…⟧`: Bowerbird's marker, standing for a value it never shows.
        let done = left.is_empty() || left.eq_ignore_ascii_case(SCRUBBED) || left.starts_with('⟦');
        if !done {
            pieces.scrubbed.push(value.range());
        }
    }
    let outside = runs(text, gap..text.len());
    pieces.keys.extend(outside.iter().cloned());
    pieces.scrubbed.extend(outside);
    pieces
}

/// Runs in `text[within]` that look like keys. 40 hex digits are an info hash.
fn runs(text: &str, within: Range<usize>) -> Vec<Range<usize>> {
    let start = within.start;
    let found = RUN.find_iter(&text[within]);
    let keys = found.filter(|run| {
        let run = run.as_str();
        let info_hash = run.len() == 40 && run.bytes().all(|b| b.is_ascii_hexdigit());
        run.bytes().any(|b| b.is_ascii_alphabetic())
            && run.bytes().any(|b| b.is_ascii_digit())
            && !info_hash
    });
    keys.map(|run| start + run.start()..start + run.end())
        .collect()
}

fn scrub_text(text: &str, as_is: &[&str]) -> String {
    let mut scrubbed = pieces(text, as_is).scrubbed;
    scrubbed.sort_by_key(|range| range.start);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for range in scrubbed {
        out.push_str(&text[copied..range.start]);
        out.push_str(SCRUBBED);
        copied = range.end;
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::*;

    const RULES: ScrubRules = ScrubRules {
        folder: "",
        keep: &[
            "link",
            "headers",
            "set-cookie",
            "apiKey",
            "tracker",
            "name",
            "hash",
            "poster_path",
        ],
        as_is: &["poster_path", "torrents.php?id", "action"],
    };

    /// A made-up key of `length` characters, built here so no key is ever in the tree.
    fn made_up(length: usize) -> String {
        "f3a9".chars().cycle().take(length).collect()
    }

    #[test]
    fn a_passkey_an_api_key_a_cookie_and_a_session_id_are_found_and_scrubbed() {
        let fixture = json!({
            "link": format!("https://site.example/dl/1?passkey={}", made_up(32)),
            "apiKey": made_up(32),
            "headers": { "set-cookie": format!("pass={}; path=/", made_up(32)) },
            "tracker": format!("https://tracker.example/{}/announce", made_up(32)),
            "name": format!("QBT_SID_8080={}", made_up(32)),
        });
        let found = keys_in(&fixture, &RULES);
        let at: Vec<&str> = found.iter().map(|found| found.at.as_str()).collect();
        assert_eq!(
            at,
            [
                "$.apiKey",
                "$.headers.set-cookie",
                "$.link",
                "$.name",
                "$.tracker"
            ],
            "each key found where it sits"
        );
        let scrubbed = scrub(fixture, &RULES);
        assert!(keys_in(&scrubbed, &RULES).is_empty(), "{scrubbed}");
        assert!(!scrubbed.to_string().contains(&made_up(32)), "{scrubbed}");
    }

    #[test]
    fn as_is_markers_and_names_are_left() {
        let fixture = json!({
            "hash": "2a58af6c349fb369fa5441618d12125cff47a7e2",
            "poster_path": "/madeUpPosterPath00000000000.jpg",
            "name": "Dune.2021.1080p.BluRay.x264-PLUME; Love Is in the N2-O2-Ar-CO2-Ne-He-CH4",
            "link": "https://site.example/torrents.php?action=download&id=12&authkey=⟦access:authkey⟧",
        });
        assert!(
            keys_in(&fixture, &RULES).is_empty(),
            "nothing looks like a key"
        );
        assert_eq!(scrub(fixture.clone(), &RULES), fixture, "nothing scrubbed");
    }

    #[test]
    fn a_query_value_stays_only_when_named_an_id() {
        let page = json!({
            "link": "<a href=\"/torrents.php?id=12&amp;page=2\">x</a><a href=\"/profile.php?id=4096\">me</a>",
            "extra": "dropped",
        });
        assert_eq!(
            scrub(page, &RULES),
            json!({
                "link": "<a href=\"/torrents.php?id=12&amp;page=SCRUBBED\">x</a><a href=\"/profile.php?id=SCRUBBED\">me</a>",
            }),
            "only the torrent id is kept; unkept fields go"
        );
    }

    fn json_files(folder: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let entries = std::fs::read_dir(&folder)
                .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "json") {
                    files.push(path);
                }
            }
        }
        files
    }

    #[test]
    fn every_recorded_fixture_is_as_the_scrubber_leaves_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut failures = Vec::new();
        // Every built-in Indexer script records from a real tracker.
        let scripts = std::fs::read_dir(root.join("crates/bowerbird-indexers/scripts")).unwrap();
        for script in scripts {
            let name = script.unwrap().file_name();
            let folder = format!(
                "crates/bowerbird-indexers/scripts/{}/fixtures",
                name.to_string_lossy()
            );
            if root.join(&folder).is_dir() && rules_for(&folder).is_none() {
                failures.push(format!("{folder}: not in SCRUB_RULES"));
            }
        }
        for rules in SCRUB_RULES {
            let files = json_files(&root.join(rules.folder));
            assert!(!files.is_empty(), "{}: no fixtures", rules.folder);
            for path in files {
                let text = std::fs::read_to_string(&path).unwrap();
                let fixture: Value = serde_json::from_str(&text).unwrap();
                let case = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                for found in keys_in(&fixture, rules) {
                    failures.push(format!("{case}: {found}"));
                }
                if scrub(fixture.clone(), rules) != fixture {
                    failures.push(format!("{case}: not as the scrubber leaves it"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
