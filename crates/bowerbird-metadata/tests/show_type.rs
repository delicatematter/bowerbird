//! #331: TMDB's show type, through the operations, over answers recorded from the real
//! TMDB.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use crate::replay;

use std::sync::Arc;

use bowerbird_core::plugin::{MetadataSource, Parser as _};
use bowerbird_core::{CallContext, Caller, EventBus, Part, Registry, Title};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_library::naming::placed_path;
use bowerbird_metadata::tmdb::{Tmdb, TmdbSettings};
use bowerbird_settings::Live;
use serde_json::{Value, json};

struct Surface {
    registry: Registry,
    _dir: tempfile::TempDir,
    _secrets: tempfile::TempDir,
}

async fn surface() -> Surface {
    let url = replay::serve().await;
    let dir = tempfile::tempdir().unwrap();
    let (secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("tmdb.api_key", "k3y")]);
    let settings = TmdbSettings {
        api_key: Some(bowerbird_secrets::SecretName::try_new("tmdb.api_key").unwrap()),
        ..TmdbSettings::default()
    };
    let caches = Caches::new(dir.path().join("cache"));
    let http = HttpClient::new().unwrap();
    let store = bowerbird_wants::testing::store(&dir);
    let bus = EventBus::default();
    let mut registry = Registry::default();
    let libraries = tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1;
    bowerbird_wants::register(
        &mut registry,
        &store,
        &bus,
        &bowerbird_profiles::Profiles::shipped(),
        &libraries,
        &bowerbird_wants::want::Served {
            // These tests place nothing, and want_add needs a Media path (#2496).
            unplaceable_of: bowerbird_wants::want::all_placeable(),
            has_indexer: Arc::new(|_| true),
            judged_of: bowerbird_wants::testing::nothing_judged(),
        },
        &(Arc::new(|_: &bowerbird_core::Title| bowerbird_profiles::TrackerOrder::default())
            as bowerbird_wants::want::TrackerOrderOf),
        &bowerbird_wants::testing::default_languages(),
        &bowerbird_wants::testing::no_ask_again(),
        &bowerbird_wants::testing::no_match_at(),
        &bowerbird_wants::testing::no_search_at(),
        &bowerbird_wants::want::adopts_nothing(),
        &bowerbird_wants::testing::no_picks(),
        &bowerbird_wants::testing::no_remove_refused(),
    )
    .unwrap();
    let source: Arc<dyn MetadataSource> =
        Arc::new(Tmdb::new(Live::fixed(settings), &url, http, &caches, secrets.clone()).unwrap());
    let library_config = bowerbird_library::LibraryConfig::new(libraries);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &bus,
        &library_config,
        &caches,
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    Surface {
        registry,
        _dir: dir,
        _secrets: secrets_dir,
    }
}

impl Surface {
    async fn call(&self, name: &str, args: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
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
                         "profile_id": "1080p-compressed"});
        let want = self.call("want_add", add).await;
        self.call("want_match", json!({"want_id": want["id"]}))
            .await
    }
}

fn has_tag(tags: &Value, tag: &str) -> bool {
    tags.as_array().unwrap().iter().any(|t| t == tag)
}

#[tokio::test]
async fn a_talk_show_is_tagged_and_suggests_daily_without_taking_it() {
    let bowerbird = surface().await;
    let preview = bowerbird.lookup(973606).await;
    assert!(
        has_tag(&preview["tags"], "talk-show"),
        "{}",
        preview["tags"]
    );
    assert_eq!(preview["suggested_tags"], json!(["daily"]));
    assert_eq!(preview["title"]["facts"]["show_type"], "talk_show");

    let matched = bowerbird
        .matched("The Opposition with Jordan Klepper", 973606)
        .await;
    let title = &matched["want"]["title"];
    assert_eq!(title["kind"], "show", "the Kind asked for wins");
    assert_eq!(title["show_type"], "talk_show");
    assert!(has_tag(&title["tags"], "talk-show"), "{}", title["tags"]);
    assert!(!has_tag(&title["tags"], "daily"), "only suggested");

    let refreshed = bowerbird
        .call("title_refresh", json!({"title_id": title["id"]}))
        .await;
    assert_eq!(
        refreshed["refreshed"][0]["title_id"], title["id"],
        "{refreshed}"
    );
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
    assert_eq!(preview["suggested_tags"], json!([]));

    let matched = bowerbird.matched("Chernobyl", 987108).await;
    let title: Title = serde_json::from_value(matched["want"]["title"].clone()).unwrap();
    assert!(
        title.tags.iter().any(|tag| tag.as_str() == "miniseries"),
        "{:?}",
        title.tags
    );
    let first: Part = serde_json::from_value(matched["parts"][0].clone()).unwrap();
    let parsed =
        bowerbird_profiles::parser::ShowParser.parse("Chernobyl.S01E01.1080p.WEB-DL-GROUP");
    let path = placed_path(&title, &[&first], &parsed, "mkv", None).unwrap();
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
    assert_eq!(severance["suggested_tags"], json!([]));
}

/// #868: `title_lookup` takes title_search's ids as want_add does, as well as flat.
#[tokio::test]
async fn title_lookup_takes_ids_as_want_add_does() {
    let bowerbird = surface().await;
    let flat = bowerbird.lookup(987108).await;
    let nested = bowerbird
        .call(
            "title_lookup",
            json!({"kind": "show", "ids": {"tmdb_id": 987108}}),
        )
        .await;
    assert_eq!(nested["title"]["name"], "Chernobyl", "{nested}");
    assert_eq!(nested, flat);
}

/// #466: a Title Bowerbird has shows its stored Tags, so the add dialog sees `daily` taken.
#[tokio::test]
async fn title_lookup_shows_a_known_titles_stored_tags() {
    let bowerbird = surface().await;
    let add = json!({"kind": "show", "name": "The Opposition with Jordan Klepper",
                     "ids": {"tmdb_id": 973606}, "profile_id": "1080p-compressed", "tags": ["daily"]});
    let want = bowerbird.call("want_add", add).await;
    bowerbird
        .call("want_match", json!({"want_id": want["id"]}))
        .await;
    let preview = bowerbird.lookup(973606).await;
    assert!(has_tag(&preview["tags"], "daily"), "{}", preview["tags"]);
    assert_eq!(preview["suggested_tags"], json!([]));
}

/// #868: `title_refresh` reads nested ids as it reads flat ones; the entry a Title is already
/// matched to is refused the same way for both.
#[tokio::test]
async fn title_refresh_takes_ids_as_want_add_does() {
    let bowerbird = surface().await;
    let matched = bowerbird.matched("Chernobyl", 987108).await;
    let title_id = &matched["want"]["title"]["id"];
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    for args in [
        json!({"title_id": title_id, "tmdb_id": 987108}),
        json!({"title_id": title_id, "ids": {"tmdb_id": 987108}}),
    ] {
        let error = bowerbird
            .registry
            .call(context.clone(), "title_refresh", args)
            .await
            .unwrap_err();
        assert!(error.message.contains("already"), "{error}");
    }
}

/// #863: without a key, the hint names what to save, for an agent that cannot see the page.
#[tokio::test]
async fn no_key_names_the_settings_to_save() {
    let dir = tempfile::tempdir().unwrap();
    let (_secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[]);
    let tmdb = Tmdb::new(
        Live::fixed(TmdbSettings::default()),
        bowerbird_metadata::tmdb::API,
        HttpClient::new().unwrap(),
        &Caches::new(dir.path().join("cache")),
        secrets,
    )
    .unwrap();
    let query = bowerbird_core::plugin::TitleQuery {
        kind: bowerbird_core::Kind::Film,
        name: "Heat".into(),
        year: None,
    };
    let error = tmdb.search(&query).await.unwrap_err();
    let hint = error.hint.unwrap_or_default();
    assert!(
        hint.contains("tmdb.api_key") && hint.contains("relay"),
        "{hint}"
    );
}
