//! The RSS Feed Adapter against a site of the test's own: what leaves for the site, what a bad
//! item costs, and that no key is kept. Its fixtures hold the forms a feed comes in.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::Uri;
use bowerbird_core::ErrorKind;
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::plugin::{DropReason, FetchedLink, IndexerProtocol};
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{RecordedResponse, run_recorded, shipped};
use serde_json::json;

use crate::common;

const KEY: &str = "made-up-rss-key-0001";
/// A key the site puts under a name the Adapter does not list.
const TOKEN: &str = "made-up-token-feedface";
const DATE: &str = "Mon, 21 Dec 2026 17:00:00 +0000";

fn item(name: &str, link: &str, date: &str) -> String {
    let link = link.replace('&', "&amp;");
    format!("<item><title>{name}</title><link>{link}</link><pubDate>{date}</pubDate></item>")
}

#[tokio::test]
async fn an_rss_feed_keeps_its_key_and_drops_only_its_bad_items() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let base = Arc::new(Mutex::new(String::new()));
    let (seen, own) = (Arc::clone(&asked), Arc::clone(&base));
    let app = Router::new().fallback(move |uri: Uri| async move {
        seen.lock().unwrap().push(uri.to_string());
        let own = own.lock().unwrap().clone();
        match uri.path() {
            "/feed.php" if uri.query().is_some_and(|query| query.contains(KEY)) => {
                let items = [
                    item(
                        "Good.Film.2026.1080p.WEB-DL-A",
                        &format!("{own}get/{KEY}/1.torrent"),
                        DATE,
                    ),
                    item(
                        "Good.Film.2026.1080p.WEB-DL-B",
                        &format!("{own}get.php?id=2&passkey={KEY}"),
                        DATE,
                    ),
                    item(
                        "Good.Film.2026.1080p.WEB-DL-C",
                        &format!("{own}get.php?id=3&passkey={KEY}"),
                        DATE,
                    ),
                    item(
                        "Unlisted.Key.2026.1080p.WEB-DL-D",
                        &format!("{own}get.php?id=4&zq_tok={TOKEN}"),
                        DATE,
                    ),
                    item(
                        "Other.Host.2026.1080p.WEB-DL-E",
                        &format!("https://other.example/get.php?id=5&passkey={KEY}"),
                        DATE,
                    ),
                    item(
                        "Unknown.Zone.2026.1080p.WEB-DL-F",
                        &format!("{own}get.php?id=6&passkey={KEY}"),
                        "Mon, 21 Dec 2026 17:00:00 XYZ",
                    ),
                ];
                format!(
                    "<rss version=\"2.0\"><channel>{}</channel></rss>",
                    items.concat()
                )
            }
            "/feed.php" => "invalid passkey".to_owned(),
            _ => "d8:announce0:e".to_owned(),
        }
    });
    let url = common::serve(app).await;
    base.lock().unwrap().clone_from(&url);

    let address = format!("feed.php?cat=1,2&passkey={KEY}");
    let (dir, _) = bowerbird_secrets::testing::secrets_with(&[
        ("username", common::USERNAME),
        ("password", common::PASSWORD),
        ("feed", &address),
        ("key", KEY),
        ("old_feed", "feed.php?passkey=made-up-old-key"),
        ("old_key", "made-up-old-key"),
    ]);
    let ids = ["site", "refused"].map(IndexerId::new);
    let trackers = [
        (
            ids[0].clone(),
            json!({"url": url, "feed": "feed", "key": "key"}),
        ),
        (
            ids[1].clone(),
            json!({"url": url, "feed": "old_feed", "key": "old_key"}),
        ),
    ];
    let (indexers, _) = common::open_trackers("rss", &trackers, dir.path());
    let [site, refused] = ids.each_ref().map(|id| {
        indexers
            .adapter_indexer(id, &indexers.get(id).unwrap())
            .unwrap()
    });

    let page = site.feed_page(None).await.unwrap();
    let names: Vec<&str> = page.releases.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(
        names.iter().all(|name| name.starts_with("Good.")),
        "{names:?}"
    );
    let dropped = BTreeMap::from([(DropReason::BadLink, 2), (DropReason::BadPublishedAt, 1)]);
    assert_eq!(page.dropped, dropped);
    assert!(page.next.is_none(), "a feed has one page");
    let stored = serde_json::to_string(&page.releases).unwrap();
    assert!(!stored.contains(KEY) && !stored.contains(TOKEN), "{stored}");

    let query = serde_json::from_value(json!({"kind": "film", "name": "Good Film", "ids": {}}));
    let found = site.search_releases(&query.unwrap(), false).await.unwrap();
    assert!(found.releases.is_empty(), "it has no search");

    let first = page
        .releases
        .iter()
        .find(|r| r.name.ends_with("-A"))
        .unwrap();
    let file = site.fetch_link(first).await.unwrap();
    assert!(matches!(file, FetchedLink::Torrent(_)));

    let error = refused.feed_page(None).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Forbidden, "{error:?}");
    let sent = [
        format!("/{address}"),
        format!("/get/{KEY}/1.torrent"),
        "/feed.php?passkey=made-up-old-key".to_owned(),
    ];
    assert_eq!(*asked.lock().unwrap(), sent);
}

/// The words go after the Secret address, and the key stays out of what is kept.
#[tokio::test]
async fn an_rss_feed_with_search_asks_by_name_with_the_year_or_tag() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let app = Router::new().fallback(move |uri: Uri| async move {
        seen.lock().unwrap().push(uri.to_string());
        "<rss version=\"2.0\"><channel></channel></rss>"
    });
    let url = common::serve(app).await;
    let address = format!("torrentrss.php?linktype=dl&passkey={KEY}");
    let (dir, _) = bowerbird_secrets::testing::secrets_with(&[
        ("username", common::USERNAME),
        ("password", common::PASSWORD),
        ("feed", &address),
        ("key", KEY),
    ]);
    let id = IndexerId::new("site");
    let tracker = json!({"url": url, "feed": "feed", "key": "key"});
    let trackers = [(id.clone(), tracker)];
    let (indexers, _) = common::open_trackers("rss-search", &trackers, dir.path());
    let site = (indexers.adapter_indexer(&id, &indexers.get(&id).unwrap())).unwrap();
    for query in [
        json!({"kind": "film", "name": "Good Film", "year": 2026, "ids": {}}),
        json!({"kind": "show", "name": "Good Show", "year": 2026, "season": 1, "number": 7, "ids": {}}),
    ] {
        let query = serde_json::from_value(query).unwrap();
        site.search_releases(&query, false).await.unwrap();
    }
    let sent = ["Good%20Film%202026", "Good%20Show%20S01E07"]
        .map(|words| format!("/{address}&rows=200&search={words}"));
    assert_eq!(*asked.lock().unwrap(), sent);
}

/// Sites that keep their torrent files on another host, by how each writes the link.
#[test]
fn a_file_on_another_host_is_kept_unless_its_link_holds_a_key() {
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let adapter = &shipped()[&AdapterId::new("rss")];
    let compiled = host.compile(&adapter.source).unwrap();
    let hash = "0123456789ABCDEF0123456789ABCDEF01234567";
    for (case, feed, link, kept) in [
        (
            "a shared file host, http, the name as a query",
            "https://www.lime.example/rss/",
            format!(
                "http://files.example/torrent/{hash}.torrent?title=Lantern-Harbor-(1080p)[GRP]"
            ),
            true,
        ),
        (
            "a storage host",
            "https://feed.anime.example/rss2",
            format!(
                "http://storage.anime.example/torrents/{hash}/%5BGRP%5D%20Lantern%20-%2001.torrent"
            ),
            true,
        ),
        (
            "a short link",
            "https://feed.example/",
            "http://re.short.example/20a4ed4eFC".to_owned(),
            true,
        ),
        (
            "www",
            "https://site.example/rss",
            "https://www.site.example/download/1.torrent".to_owned(),
            true,
        ),
        (
            "http",
            "https://site.example/rss",
            "http://site.example/download/1.torrent".to_owned(),
            true,
        ),
        (
            "a key in the path",
            "https://rss.site.example/feed",
            "https://www.site.example/rss/download/1/0123456789abcdef0123/a.torrent".to_owned(),
            false,
        ),
        (
            "a key in the query",
            "https://rss.site.example/feed",
            "https://www.site.example/download?id=1&zq=abc".to_owned(),
            false,
        ),
        (
            "this machine",
            "https://site.example/rss",
            "http://127.0.0.1/1.torrent".to_owned(),
            false,
        ),
        (
            "a home router",
            "https://site.example/rss",
            "http://[fe80::1]/1.torrent".to_owned(),
            false,
        ),
    ] {
        let recorded = json!({"function": "feed_request", "response": {
            "status": 200, "url": feed, "headers": {},
            "body": format!("<rss><channel>{}</channel></rss>", item("Lantern.Harbor.2022.1080p.WEB-DL-GRP", &link, DATE)),
        }});
        let recorded: RecordedResponse = serde_json::from_value(recorded).unwrap();
        let tested = run_recorded(&host, &compiled, adapter, None, &recorded);
        assert_eq!(tested.listings.len(), 1, "{case}: {:?}", tested.yields);
        let dropped = tested.listings[0].dropped.as_ref();
        assert_eq!(dropped.is_none(), kept, "{case}: {dropped:?}");
    }
}
