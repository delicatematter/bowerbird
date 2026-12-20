//! #2210: an IMDb id does not say its Kind, so `title_search` looks it up as a film, then
//! as a show; a Kind asked for, or named by the id, is the one lookup. Never a name search.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bowerbird_cache::Caches;
use bowerbird_core::plugin::{MetadataSource, TitleFacts, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, EventBus, ExternalIds, Kind, Mode, OperationError, Registry,
};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::{Value, json};

const SHOW_IMDB: &str = "tt0900001";

/// Knows one show by its IMDb id; records every call.
#[derive(Default)]
struct OneShow {
    calls: Mutex<Vec<String>>,
}

impl MetadataSource for OneShow {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("search {}", query.name));
        future::ready(Ok(Vec::new())).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.calls.lock().unwrap().push(format!("lookup {kind}"));
        let answer = if kind == Kind::Show && ids.imdb_id.as_deref() == Some(SHOW_IMDB) {
            Ok(TitleMetadata {
                kind,
                name: "Copper Street".into(),
                year: Some(2001),
                ids: ids.clone(),
                parts: Vec::new(),
                poster: None,
                aliases: Vec::new(),
                original_name: None,
                overview: None,
                status: None,
                facts: TitleFacts::default(),
                orders: Vec::new(),
                language_names: Vec::new(),
            })
        } else {
            Err(OperationError::new(ErrorKind::NotFound, "no such Title"))
        };
        future::ready(answer).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

async fn search(source: &Arc<OneShow>, input: Value) -> (Value, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let store = bowerbird_wants::testing::store(&dir);
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let mut registry = Registry::default();
    let source_dyn: Arc<dyn MetadataSource> = source.clone();
    bowerbird_metadata::register(
        &mut registry,
        &source_dyn,
        &store,
        &EventBus::default(),
        &bowerbird_library::LibraryConfig::new(libraries),
        &Caches::new(dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let found = registry.call(context, "title_search", input).await.unwrap();
    let calls = std::mem::take(&mut *source.calls.lock().unwrap());
    (found, calls)
}

#[tokio::test]
async fn an_imdb_id_is_looked_up_as_a_film_then_a_show() {
    let source = Arc::new(OneShow::default());
    let (found, calls) = search(&source, json!({"name": SHOW_IMDB})).await;
    assert_eq!(found["titles"][0]["title"]["kind"], "show", "{found}");
    assert_eq!(found["titles"].as_array().map(Vec::len), Some(1));
    assert_eq!(calls, ["lookup film", "lookup show"]);

    let (found, calls) = search(&source, json!({"name": SHOW_IMDB, "kind": "show"})).await;
    assert_eq!(found["titles"].as_array().map(Vec::len), Some(1));
    assert_eq!(calls, ["lookup show"], "the asked Kind alone");

    let (found, calls) = search(&source, json!({"name": "tt0900002"})).await;
    assert_eq!(found["titles"], json!([]), "nothing found");
    assert_eq!(calls, ["lookup film", "lookup show"]);

    let link = "https://www.themoviedb.org/tv/900003-a-name";
    let (_, calls) = search(&source, json!({"name": link})).await;
    assert_eq!(calls, ["lookup show"], "the link names its Kind");

    let (_, calls) = search(&source, json!({"name": SHOW_IMDB, "local": true})).await;
    assert_eq!(calls, Vec::<String>::new(), "local asks no one");
}
