//! Which tracker reads which site. Every list of sites and every reading of Prowlarr asks
//! `read_by`, so none offers what another leaves out (docs/architecture/indexers.md).

use bowerbird_secrets::{Plaintext, SecretName};
use reqwest::Url;
use serde_json::Value;

use crate::direct_site::{RSS, TORZNAB};

/// The key of `Tracker::prowlarr_feed`.
pub(crate) const FEED_NAME: &str = "prowlarr_feed";

/// A site as a Prowlarr, a Radarr or a Sonarr lists it, or as a tracker reads it.
pub struct Site {
    pub(crate) name: String,
    /// Its number in Prowlarr. Of a tracker, that of the site it was at the last reading.
    pub(crate) number: Option<u32>,
    pub(crate) on: bool,
    pub(crate) hosts: Vec<String>,
    /// Of a Torznab site: one server can hold many.
    pub(crate) api: Option<Api>,
    pub(crate) is_feed: bool,
    /// A feed's whole address, which may hold a key.
    pub(crate) address: Option<Plaintext>,
}

/// Where a Torznab site answers: its host, port and whole path.
type Api = (String, Option<u16>, String);

impl Site {
    /// What a tracker's `item` reads. `secret` gives the value of one it names.
    pub fn of_tracker(item: &Value, secret: impl Fn(&SecretName) -> Option<Plaintext>) -> Self {
        let text = |key: &str| item.get(key).and_then(Value::as_str);
        let url = text("url").unwrap_or_default();
        let is_feed = text("adapter") == Some(RSS);
        let address = || {
            let rest = secret(&SecretName::try_new(text("feed")?).ok()?)?;
            let (site, rest) = (url.trim_end_matches('/'), rest.expose());
            let address = format!("{site}/{}", rest.trim_start_matches('/'));
            Some(Plaintext::new(address))
        };
        let path = item.pointer("/variables/path").and_then(Value::as_str);
        let name = text(FEED_NAME).or_else(|| text("name"));
        Self {
            name: name.unwrap_or_default().to_owned(),
            number: None,
            on: true,
            hosts: host(url).into_iter().collect(),
            api: (text("adapter") == Some(TORZNAB))
                .then(|| api(url, path))
                .flatten(),
            is_feed,
            address: is_feed.then(address).flatten(),
        }
    }

    fn closeness(&self, tracker: &Self) -> Option<Closeness> {
        // A feed finds nothing older, and a site's search does not read its feeds.
        if self.is_feed != tracker.is_feed {
            return None;
        }
        if let (Some(own), Some(theirs)) = (&self.api, &tracker.api) {
            return (own == theirs).then_some(Closeness::Same);
        }
        let any = |is: &dyn Fn(&str, &str) -> bool| {
            let mut hosts = self.hosts.iter();
            hosts.any(|own| tracker.hosts.iter().any(|theirs| is(own, theirs)))
        };
        if any(&|own, theirs| own == theirs) {
            Some(Closeness::Same)
        } else {
            // An API often has a host of its own under the site's.
            any(&|own, theirs| is_under(own, theirs) || is_under(theirs, own))
                .then_some(Closeness::Under)
        }
    }

    /// Whether `tracker` reads it from a host above or below its own.
    pub(crate) fn is_beside(&self, tracker: &Self) -> bool {
        self.closeness(tracker) == Some(Closeness::Under)
    }

    fn is_at_the_address_of(&self, tracker: &Self) -> bool {
        let at = |site: &Self| {
            let at = Url::parse(site.address.as_ref()?.expose()).ok()?;
            let rest = (at.path().to_owned(), at.query().map(str::to_owned));
            Some((host(at.as_str())?, at.port(), rest))
        };
        at(self).is_some_and(|own| at(tracker) == Some(own))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Closeness {
    Same,
    Under,
}

/// The place in `trackers` of the one that reads each of `sites`. A tracker reads one: the site at
/// its own host before one above or below it, one that is on before one that is off, and of those
/// left the one with its whole address, its name, or its number. One site can have many feeds, so
/// a feed needs one of the three.
pub fn read_by(sites: &[Site], trackers: &[&Site]) -> Vec<Option<usize>> {
    let known: [fn(&Site, &Site) -> bool; 4] = [
        Site::is_at_the_address_of,
        |site, tracker| site.name == tracker.name,
        |site, tracker| site.number.is_some() && site.number == tracker.number,
        |site, _| !site.is_feed,
    ];
    let mut found = vec![None; sites.len()];
    let mut used = vec![false; trackers.len()];
    for closeness in [Closeness::Same, Closeness::Under] {
        for on in [true, false] {
            for known in known {
                for (site, found) in sites.iter().zip(&mut found) {
                    if site.on != on || found.is_some() {
                        continue;
                    }
                    *found = trackers.iter().enumerate().position(|(at, tracker)| {
                        !used[at]
                            && site.closeness(tracker) == Some(closeness)
                            && known(site, tracker)
                    });
                    if let Some(at) = *found {
                        used[at] = true;
                    }
                }
            }
        }
    }
    found
}

pub(crate) fn api(url: &str, path: Option<&str>) -> Option<Api> {
    let at = Url::parse(url).ok()?;
    let path = path.unwrap_or("api").trim_matches('/');
    let path = format!("{}/{path}", at.path().trim_end_matches('/'));
    Some((host(url)?, at.port(), path))
}

fn is_under(host: &str, site: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|above| above.ends_with('.'))
}

pub(crate) fn host(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// `kind` with its address, and the site's name. A feed's address goes in whole.
    fn site(kind: &str, url: &str, name: &str) -> Site {
        let (site, rest) = url.split_once(".example/").unwrap_or((url, ""));
        let item = match kind {
            "rss" => json!({"adapter": kind, "name": name, "url": format!("{site}.example/"),
                "feed": "made-up"}),
            _ => json!({"adapter": kind, "name": name, "url": url}),
        };
        Site::of_tracker(&item, |_| Some(Plaintext::new(rest.to_owned())))
    }

    /// Two that are one come in twice, and one that is taken for another never does.
    #[test]
    fn a_tracker_reads_one_site() {
        type Listed<'a> = &'a [(&'a str, &'a str, &'a str)];
        let harbor = "https://harbor.example/";
        let api = "https://api.harbor.example/";
        let films = "https://harbor.example/rss?films";
        let shows = "https://harbor.example/rss?shows";
        let skiff = "http://quay.example:9117/skiff/";
        let rows: [(&str, Listed<'_>, Listed<'_>, &[Option<usize>]); 21] = [
            (
                "the site and its feeds are three",
                &[
                    ("rss", films, "Films"),
                    ("rss", shows, "Shows"),
                    ("unit3d", harbor, "Harbor"),
                ],
                &[("unit3d", harbor, "Harbor")],
                &[None, None, Some(0)],
            ),
            (
                "a feed named as its site",
                &[("rss", films, "Harbor")],
                &[("unit3d", harbor, "Harbor")],
                &[None],
            ),
            (
                "the site named as its feed",
                &[("unit3d", harbor, "Films")],
                &[("rss", films, "Films")],
                &[None],
            ),
            (
                "a feed beside the site",
                &[("unit3d", harbor, "Harbor"), ("rss", films, "Films")],
                &[("rss", films, "Films")],
                &[None, Some(0)],
            ),
            (
                "a feed by its address, under the other's name",
                &[("rss", shows, "Shows"), ("rss", films, "Films")],
                &[("rss", films, "Shows")],
                &[None, Some(0)],
            ),
            (
                "a feed by its name",
                &[("rss", shows, "Shows"), ("rss", films, "Films")],
                &[("rss", "https://harbor.example/new", "Films")],
                &[None, Some(0)],
            ),
            (
                "a third feed",
                &[("rss", films, "Films")],
                &[("rss", shows, "Shows")],
                &[None],
            ),
            (
                "another site's feed of that name",
                &[("rss", films, "Films")],
                &[("rss", "https://quay.example/rss?films", "Films")],
                &[None],
            ),
            (
                "www, another port and path",
                &[("unit3d", "https://www.harbor.example/", "Harbor")],
                &[("own", "http://harbor.example:8080/x", "Mine")],
                &[Some(0)],
            ),
            (
                "its API",
                &[("unit3d", harbor, "Harbor")],
                &[("own", api, "Mine")],
                &[Some(0)],
            ),
            (
                "one above it",
                &[("unit3d", api, "Harbor")],
                &[("own", harbor, "Mine")],
                &[Some(0)],
            ),
            (
                "one that ends alike",
                &[("unit3d", harbor, "Harbor")],
                &[("own", "https://notharbor.example/", "Harbor")],
                &[None],
            ),
            (
                "of two hosts, its own",
                &[("unit3d", api, "Cedar"), ("unit3d", harbor, "Harbor")],
                &[("unit3d", harbor, "Cedar")],
                &[None, Some(0)],
            ),
            (
                "two hosts, two trackers",
                &[("unit3d", api, "Cedar"), ("unit3d", harbor, "Harbor")],
                &[("unit3d", harbor, "a"), ("unit3d", api, "b")],
                &[Some(1), Some(0)],
            ),
            (
                "one site listed twice, by name",
                &[("unit3d", harbor, "Harbor"), ("unit3d", harbor, "Again")],
                &[("unit3d", harbor, "Again")],
                &[None, Some(0)],
            ),
            (
                "Torznab",
                &[("torznab", skiff, "Skiff")],
                &[("torznab", "http://quay.example:9117/skiff", "Mine")],
                &[Some(0)],
            ),
            (
                "Torznab at another path",
                &[("torznab", skiff, "Skiff")],
                &[("torznab", "http://quay.example:9117/skiff2/", "Skiff")],
                &[None],
            ),
            (
                "Torznab at another port",
                &[("torznab", skiff, "Skiff")],
                &[("torznab", "http://quay.example:9118/skiff/", "Skiff")],
                &[None],
            ),
            (
                "Torznab on another host",
                &[("torznab", skiff, "Skiff")],
                &[("torznab", "http://api.quay.example:9117/skiff/", "Skiff")],
                &[None],
            ),
            (
                "a site by its own Torznab",
                &[("unit3d", harbor, "Harbor")],
                &[("torznab", "https://harbor.example/api/torznab", "Mine")],
                &[Some(0)],
            ),
            (
                "no address",
                &[("unit3d", harbor, "Harbor")],
                &[("unit3d", "", "Harbor")],
                &[None],
            ),
        ];
        for (case, sites, trackers, expected) in rows {
            let of = |list: Listed<'_>| -> Vec<Site> {
                list.iter().map(|(a, b, c)| site(a, b, c)).collect()
            };
            let (sites, trackers) = (of(sites), of(trackers));
            let trackers: Vec<&Site> = trackers.iter().collect();
            assert_eq!(read_by(&sites, &trackers), expected, "{case}");
        }
    }

    /// One switched off in Prowlarr, and added there anew, would come in beside the tracker.
    #[test]
    fn a_site_that_is_on_goes_before_its_twin_that_is_off() {
        let harbor = |name: &str| site("unit3d", "https://harbor.example/", name);
        let mut off = harbor("Harbor");
        off.on = false;
        let tracker = harbor("Harbor");
        assert_eq!(read_by(&[off, harbor("New")], &[&tracker]), [None, Some(0)]);
    }

    #[test]
    fn a_torznab_path_is_one_however_it_is_split() {
        let at = |url: &str, path: Option<&str>| {
            let mut item = json!({"adapter": "torznab", "url": url});
            if let Some(path) = path {
                item["variables"] = json!({ "path": path });
            }
            Site::of_tracker(&item, |_| None)
        };
        let skiff = [at("http://quay.example/skiff", None)];
        for (url, path, expected) in [
            ("http://quay.example/skiff/", Some("api"), true),
            ("http://quay.example/", Some("/skiff/api/"), true),
            ("http://quay.example/skiff/", Some("api/heron"), false),
        ] {
            let found = read_by(&skiff, &[&at(url, path)]);
            assert_eq!(found[0].is_some(), expected, "{url} {path:?}");
        }
    }
}
