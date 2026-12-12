//! #331: TMDB's show type, through the operations, over answers recorded from the real
//! TMDB.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;

use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::{MetadataSource, Parser as _};
use bowerbird_core::{CallContext, Caller, EventBus, Part, Registry, Title};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_library::naming::placed_path;
use bowerbird_store::{Store, StoreSettings};
use bowerbird_tmdb::{Tmdb, TmdbSettings};
use serde_json::{Value, json};

struct Surface {
    registry: Registry,
    _dir: tempfile::TempDir,
}

async fn surface() -> Surface {
    let app = bowerbird_stubs::tmdb_fixtures::router(bowerbird_stubs::tmdb_fixtures::recorded());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/3", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("tmdb_key");
    std::fs::write(&key, "k3y\n").unwrap();
    let settings = TmdbSettings {
        api_key: Some(serde_json::from_value(json!({"file": key})).unwrap()),
        url,
        ..TmdbSettings::default()
    };
    let caches = Caches::new(CacheSettings {
        dir: dir.path().join("cache"),
        ..CacheSettings::default()
    });
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_library::MIGRATIONS],
    );
    let bus = EventBus::default();
    let mut registry = Registry::default();
    let backups = bowerbird_store::Backups::new(
        &bowerbird_store::BackupSettings::default(),
        store.clone(),
        bus.clone(),
        dir.path().join("config"),
    );
    bowerbird_store::register(
        &mut registry,
        &store,
        &bus,
        &bowerbird_rules::fake::want_add_profiles(),
        &backups,
        bowerbird_store::WantView {
            shadow: true,
            ..Default::default()
        },
        &bowerbird_store::WantSettings::default().default_profile,
    )
    .unwrap();
    let source: Arc<dyn MetadataSource> = Arc::new(Tmdb::new(settings, http, &caches).unwrap());
    let scripts = Arc::new(bowerbird_script::ScriptHost::new(Default::default()));
    let libraries = tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1;
    let placement = bowerbird_library::PlacementScript::new(&scripts, libraries);
    bowerbird_metadata::register(&mut registry, &source, &store, &bus, &placement, &caches)
        .unwrap();
    Surface {
        registry,
        _dir: dir,
    }
}

impl Surface {
    async fn call(&self, name: &str, args: Value) -> Value {
        let context = CallContext {
            caller: Caller::Local,
        };
        self.registry
            .call(context, name, args)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn lookup(&self, tmdb_id: u64) -> Value {
        self.call("title_lookup", json!({"kind": "show", "tmdb_id": tmdb_id}))
            .await
    }

    /// Added with its TMDB id and Kind `show`, then matched.
    async fn matched(&self, name: &str, tmdb_id: u64) -> Value {
        let add = json!({"kind": "show", "name": name, "ids": {"tmdb_id": tmdb_id},
                         "profile_id": "1080p"});
        let want = self.call("want_add", add).await;
        self.call("want_match", json!({"want_id": want["id"]}))
            .await
    }
}

fn has_tag(tags: &Value, tag: &str) -> bool {
    tags.as_array().unwrap().iter().any(|t| t == tag)
}

#[tokio::test]
async fn a_talk_show_is_tagged_and_suggests_a_daily_show_without_becoming_one() {
    let bowerbird = surface().await;
    let preview = bowerbird.lookup(973606).await;
    assert!(
        has_tag(&preview["tags"], "talk-show"),
        "{}",
        preview["tags"]
    );
    assert_eq!(preview["suggested_kind"], "daily_show");
    assert_eq!(preview["title"]["facts"]["show_type"], "talk_show");

    let matched = bowerbird
        .matched("The Opposition with Jordan Klepper", 973606)
        .await;
    let title = &matched["want"]["title"];
    assert_eq!(title["kind"], "show", "the Kind asked for wins");
    assert_eq!(title["show_type"], "talk_show");
    assert!(has_tag(&title["tags"], "talk-show"), "{}", title["tags"]);

    let refreshed = bowerbird
        .call("title_refresh", json!({"title_id": title["id"]}))
        .await;
    assert_eq!(refreshed["failed"], json!([]));
    let again = bowerbird
        .call("want_get", json!({"want_id": matched["want"]["id"]}))
        .await;
    assert_eq!(
        again["want"]["title"]["kind"], "show",
        "a refresh never changes it"
    );
}

#[tokio::test]
async fn a_miniseries_is_tagged_and_placed_in_a_season_folder() {
    let bowerbird = surface().await;
    let preview = bowerbird.lookup(987108).await;
    assert!(
        has_tag(&preview["tags"], "miniseries"),
        "{}",
        preview["tags"]
    );
    assert_eq!(preview["suggested_kind"], Value::Null);

    let matched = bowerbird.matched("Chernobyl", 987108).await;
    let title: Title = serde_json::from_value(matched["want"]["title"].clone()).unwrap();
    assert!(
        title.tags.iter().any(|tag| tag.as_str() == "miniseries"),
        "{:?}",
        title.tags
    );
    let first: Part = serde_json::from_value(matched["parts"][0].clone()).unwrap();
    let parsed = bowerbird_parser::ShowParser.parse("Chernobyl.S01E01.1080p.WEB-DL-GROUP");
    let path = placed_path(&Default::default(), &title, &first, &parsed, "mkv", None).unwrap();
    assert!(
        path.as_str().starts_with("Chernobyl (2019)/Season 01/"),
        "{path:?}"
    );
}

#[tokio::test]
async fn a_scripted_show_has_no_type_tag() {
    let bowerbird = surface().await;
    let severance = bowerbird.lookup(95396).await;
    assert_eq!(severance["title"]["facts"]["show_type"], "scripted");
    let tags = &severance["tags"];
    for tag in [
        "scripted",
        "miniseries",
        "talk-show",
        "news",
        "reality",
        "documentary",
    ] {
        assert!(!has_tag(tags, tag), "{tag} in {tags}");
    }
    assert_eq!(severance["suggested_kind"], Value::Null);
}
