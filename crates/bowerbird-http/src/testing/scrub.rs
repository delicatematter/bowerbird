//! The one scrubber for Fixtures recorded from a real service, with the key scan over them
//! ([`crate::key_scan`]). Only fields and query parameters a folder's [`ScrubRules`] name
//! in `as_is` are let through.

#[cfg(test)]
use std::fmt;

use serde_json::{Map, Value};

#[cfg(test)]
use crate::key_scan::key_runs;
use crate::key_scan::{SCRUBBED, pieces};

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

/// The states and Trackers recorded, and the commands the client asks of each.
const RTORRENT: &[&str] = &[
    "checked",
    "d.*",
    "downloading",
    "errors",
    "finished, stopped",
    "magnet",
    "message",
    "no folder",
    "no seeders",
    "paused",
    "refused",
    "seeding",
    "stopped",
    "trackers",
    "unreachable",
];

/// Every folder of recorded Fixtures, with what was kept when they were recorded.
pub const SCRUB_RULES: &[ScrubRules] = &[
    ScrubRules {
        folder: "crates/bowerbird-download-clients/tests/fixtures/qbittorrent/recorded-5.3.1",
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
        folder: "crates/bowerbird-download-clients/tests/fixtures/transmission/recorded-4.1.5",
        keep: &[
            "arguments",
            "downloadDir",
            "downloadedEver",
            "error",
            "errorString",
            "eta",
            "files",
            "hasAnnounced",
            "hashString",
            "isStalled",
            "labels",
            "lastAnnounceResult",
            "lastAnnounceSucceeded",
            "lastAnnounceTimedOut",
            "leftUntilDone",
            "length",
            "metadataPercentComplete",
            "name",
            "peers",
            "percentDone",
            "progress",
            "rateDownload",
            "rateUpload",
            "result",
            "seederCount",
            "sizeWhenDone",
            "status",
            "torrents",
            "totalSize",
            "trackerStats",
            "uploadRatio",
            "uploadedEver",
        ],
        as_is: &["hashString"],
    },
    ScrubRules {
        folder: "crates/bowerbird-download-clients/tests/fixtures/rtorrent/recorded-0.16.29",
        keep: RTORRENT,
        as_is: &["message", "errors", "d.name", "d.message"],
    },
    ScrubRules {
        folder: "crates/bowerbird-download-clients/tests/fixtures/rtorrent/recorded-0.9.8",
        keep: RTORRENT,
        as_is: &["message", "errors", "d.name", "d.message"],
    },
    ScrubRules {
        folder: "crates/bowerbird-download-clients/tests/fixtures/deluge/recorded-2.2.0",
        keep: &[
            // The torrents recorded: each answer names its torrents by id.
            "62ede1d39467*",
            "abababababab*",
            "all_time_download",
            "code",
            "download_location",
            "download_payload_rate",
            "error",
            "eta",
            "files",
            "is_finished",
            "label",
            "message",
            "name",
            "num_peers",
            "num_seeds",
            "path",
            "progress",
            "ratio",
            "result",
            "size",
            "state",
            "total_remaining",
            "total_seeds",
            "total_size",
            "total_uploaded",
            "total_wanted",
            "tracker_status",
            "upload_payload_rate",
        ],
        as_is: &["message"],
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
            found.extend(key_runs(text, rules.as_is).into_iter().map(|run| Found {
                at: at.clone(),
                length: run.length,
            }));
        }
        _ => {}
    }
}

/// Where the account's own values sit in `value` instead of their markers: a cookie, a
/// user name or password, or the name a page links to its profile. The key scan misses a
/// short value and any name.
#[cfg(test)]
fn account_values_in(value: &Value, at: &str, found: &mut Vec<String>) {
    let marked = |value: &Value| value.as_str().is_some_and(|v| v.starts_with("⟦access:"));
    match value {
        Value::Object(map) => {
            for (name, value) in map {
                let at = format!("{at}.{name}");
                let held = match name.to_ascii_lowercase().as_str() {
                    "set-cookie" | "cookie" => value.as_str() != Some("<set-cookie>"),
                    "username" | "password" => !marked(value),
                    _ => false,
                };
                if held {
                    found.push(at.clone());
                }
                account_values_in(value, &at, found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                account_values_in(item, &format!("{at}[{index}]"), found);
            }
        }
        Value::String(text) => {
            let linked = text.match_indices("profile.php").filter_map(|(start, _)| {
                let after = &text[start..];
                let open = after.find('>')? + 1;
                let close = after[open..].find('<')?;
                Some(&after[open..open + close])
            });
            for name in linked {
                if !name.starts_with("⟦access:") {
                    found.push(format!("{at}: a name linked to profile.php"));
                }
            }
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
            "hash": "00112233445566778899aabbccddeeff00112233",
            "poster_path": "/7m4Q9k77Tzw2hx5KB3RV08Ldn6G.jpg",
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
        // An Adapter recorded from a real tracker has rules; these, and the made-up
        // `example-*`, hold only answers written by hand.
        let by_hand = [
            "animebytes",
            "arcadia",
            "bhd",
            "btn",
            "hdbits",
            "nebulance",
            "nexusphp",
            "ptp",
            "rss",
            "rss-search",
            "torznab",
            "unit3d",
        ];
        let adapters = std::fs::read_dir(root.join("crates/bowerbird-trackers/adapters")).unwrap();
        for adapter in adapters {
            let name = adapter.unwrap().file_name();
            let folder = format!(
                "crates/bowerbird-trackers/adapters/{}/fixtures",
                name.to_string_lossy()
            );
            let name = name.to_string_lossy();
            let made_up = name.starts_with("example-") || by_hand.contains(&&*name);
            if !made_up && root.join(&folder).is_dir() && rules_for(&folder).is_none() {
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
                let mut held = Vec::new();
                account_values_in(&fixture, "$", &mut held);
                failures.extend(held.into_iter().map(|at| format!("{case}: {at}")));
                if scrub(fixture.clone(), rules) != fixture {
                    failures.push(format!("{case}: not as the scrubber leaves it"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
