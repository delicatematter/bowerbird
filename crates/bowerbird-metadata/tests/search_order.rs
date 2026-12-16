//! `title_search` puts the better-known of one name and year first, the same every time
//! (#1897).
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_cache::Caches;
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleFacts, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, EventBus, ExternalIds, Kind, Mode, OperationError, Registry,
};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::{Value, json};

fn film(tmdb_id: u64, name: &str, year: u16, minutes: u32, votes: u64) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: Some(minutes),
            ..PartMetadata::default()
        }],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        status: None,
        facts: TitleFacts {
            votes: Some(votes),
            ..TitleFacts::default()
        },
        orders: Vec::new(),
    }
}

const SHORT: u64 = 900001;
const FEATURE: u64 = 900002;
const REMAKE: u64 = 900003;
const UNRELATED: u64 = 900004;

/// Answers every search as a source might: an obscure short before the famous feature
/// of the same name and year, a well-known namesake of another year, and a near miss.
struct Namesakes;

impl MetadataSource for Namesakes {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        future::ready(Ok(vec![
            film(UNRELATED, "Lights Out at the Harbor", 2016, 95, 90000),
            film(SHORT, "Harbor Lights", 2016, 22, 3),
            film(REMAKE, "Harbor Lights", 2009, 101, 30000),
            film(FEATURE, "Harbor Lights", 2016, 128, 12000),
        ]))
        .boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        future::ready(Err(OperationError::new(ErrorKind::NotFound, "unused"))).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

async fn call(registry: &Registry, name: &str, args: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, name, args).await.unwrap()
}

fn ids(found: &Value) -> Vec<u64> {
    let titles = found["titles"].as_array().unwrap();
    (titles.iter())
        .map(|found| found["title"]["ids"]["tmdb_id"].as_u64().unwrap())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_name_and_year_reads_the_better_known_first_every_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = bowerbird_wants::testing::store(&dir);
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let mut registry = Registry::default();
    let source: Arc<dyn MetadataSource> = Arc::new(Namesakes);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &EventBus::default(),
        &bowerbird_library::LibraryConfig::new(libraries),
        &Caches::new(dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        Mode::Active,
    )
    .unwrap();

    let asked = json!({"kind": "film", "name": "harbor lights", "year": 2016});
    let found = call(&registry, "title_search", asked).await;
    assert_eq!(
        ids(&found),
        [FEATURE, SHORT, REMAKE, UNRELATED],
        "name and year, then votes; no shared word last"
    );

    // What the search bar shows first, and Enter takes.
    let typed = json!({"local": true, "name": "harbor lights", "year": 2016});
    for _ in 0..3 {
        let found = call(&registry, "title_search", typed.clone()).await;
        assert_eq!(ids(&found), [FEATURE, SHORT]);
    }
}
