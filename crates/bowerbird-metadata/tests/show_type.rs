//! TMDB's show type, through the operations, over made-up TMDB answers.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use crate::replay;

use std::sync::Arc;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, Parser as _};
use bowerbird_core::{CallContext, Caller, EventBus, Kind, Part, Registry, Title};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_library::naming::placed_path;
use bowerbird_metadata::tmdb::{Tmdb, TmdbSettings};
use bowerbird_settings::Live;
use bowerbird_wants::want;
use serde_json::{Value, json};

struct Surface {
    registry: Registry,
    store: bowerbird_core::store::Store,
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
            // These tests place nothing, and title_create needs a Media path.
            unplaceable_of: bowerbird_wants::want::all_placeable(),
            has_indexer: Arc::new(|_| true),
            is_searched: Arc::new(|_| true),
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
        store,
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
        self.call(
            "metadata_lookup",
            json!({"kind": "show", "tmdb_id": tmdb_id}),
        )
        .await
    }

    /// Added with its TMDB id and Kind `show`, then matched.
    async fn matched(&self, name: &str, tmdb_id: u64) -> (Title, Vec<Part>) {
        let add = json!({"kind": "show", "name": name, "ids": {"tmdb_id": tmdb_id},
                         "profile_id": "1080p-compressed"});
        let want = self.call("title_create", add).await;
        let title_id: TitleId = serde_json::from_value(want["title"]["id"].clone()).unwrap();
        self.call("title_refresh", json!({"title_id": title_id}))
            .await;
        self.stored(title_id).await
    }

    /// The Title and its Parts, as stored.
    async fn stored(&self, title_id: TitleId) -> (Title, Vec<Part>) {
        self.store
            .call(move |c| Ok((want::title(c, &title_id)?, want::parts(c, &title_id)?)))
            .await
            .unwrap()
    }
}

fn has_tag(tags: &Value, tag: &str) -> bool {
    tags.as_array().unwrap().iter().any(|t| t == tag)
}

#[tokio::test]
async fn a_talk_show_is_tagged_and_suggests_daily_without_taking_it() {
    let bowerbird = surface().await;
    let preview = bowerbird.lookup(9400004).await;
    assert!(
        has_tag(&preview["tags"], "talk-show"),
        "{}",
        preview["tags"]
    );
    assert_eq!(preview["suggested_tags"], json!(["daily"]));
    assert_eq!(preview["title"]["facts"]["show_type"], "talk_show");

    let (title, _) = bowerbird.matched("Nightly with Orla Penn", 9400004).await;
    let title = json!(title);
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
    let title_id = serde_json::from_value(title["id"].clone()).unwrap();
    let (again, _) = bowerbird.stored(title_id).await;
    assert_eq!(again.kind, Kind::Show, "a refresh never changes it");
}

#[tokio::test]
async fn a_miniseries_is_tagged_and_placed_in_a_season_folder() {
    let bowerbird = surface().await;
    let preview = bowerbird.lookup(9400005).await;
    assert!(
        has_tag(&preview["tags"], "miniseries"),
        "{}",
        preview["tags"]
    );
    assert_eq!(preview["suggested_tags"], json!([]));

    let (title, parts) = bowerbird.matched("Cold Reactor", 9400005).await;
    assert!(
        title.tags.iter().any(|tag| tag.as_str() == "miniseries"),
        "{:?}",
        title.tags
    );
    let parsed =
        bowerbird_profiles::parser::ShowParser.parse("Cold.Reactor.S01E01.1080p.WEB-DL-GROUP");
    let path = placed_path(&title, &[&parts[0]], &parsed, "mkv", None).unwrap();
    assert!(
        path.as_str().starts_with("Cold Reactor (2018)/Season 01/"),
        "{path:?}"
    );
}

#[tokio::test]
async fn a_scripted_show_has_no_type_tag() {
    let bowerbird = surface().await;
    let compass = bowerbird.lookup(9400002).await;
    assert_eq!(compass["title"]["facts"]["show_type"], "scripted");
    let tags = &compass["tags"];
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
    assert_eq!(compass["suggested_tags"], json!([]));
}

/// `metadata_lookup` takes metadata_search's ids as title_create does, as well as flat.
#[tokio::test]
async fn metadata_lookup_takes_ids_as_title_create_does() {
    let bowerbird = surface().await;
    let flat = bowerbird.lookup(9400005).await;
    let nested = bowerbird
        .call(
            "metadata_lookup",
            json!({"kind": "show", "ids": {"tmdb_id": 9400005}}),
        )
        .await;
    assert_eq!(nested["title"]["name"], "Cold Reactor", "{nested}");
    assert_eq!(nested, flat);
}

/// A Title Bowerbird has shows its stored Tags, so the add dialog sees `daily` taken.
#[tokio::test]
async fn metadata_lookup_shows_a_known_titles_stored_tags() {
    let bowerbird = surface().await;
    let add = json!({"kind": "show", "name": "Nightly with Orla Penn",
                     "ids": {"tmdb_id": 9400004}, "profile_id": "1080p-compressed", "tags": ["daily"]});
    let want = bowerbird.call("title_create", add).await;
    bowerbird
        .call("title_refresh", json!({"title_id": want["title"]["id"]}))
        .await;
    let preview = bowerbird.lookup(9400004).await;
    assert!(has_tag(&preview["tags"], "daily"), "{}", preview["tags"]);
    assert_eq!(preview["suggested_tags"], json!([]));
}

/// Without a key, the hint names what to save, for an agent that cannot see the page.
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
