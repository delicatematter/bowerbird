//! `title_search` ranks one answer, films and shows together, by one rule (BEHAVIORS 1.9):
//! the better-known of one name first, the same every time (#1897, #2026).
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_cache::Caches;
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleFacts, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, EventBus, ExternalIds, Kind, Mode, OperationError, Registry,
};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::{Value, json};

fn title(kind: Kind, tmdb_id: u64, name: &str, year: u16, votes: Option<u64>) -> TitleMetadata {
    TitleMetadata {
        kind,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: Vec::new(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        status: None,
        facts: TitleFacts {
            votes,
            ..TitleFacts::default()
        },
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

fn film(tmdb_id: u64, name: &str, year: u16, minutes: u32, votes: u64) -> TitleMetadata {
    let mut film = title(Kind::Film, tmdb_id, name, year, Some(votes));
    film.parts = vec![PartMetadata {
        running_minutes: Some(minutes),
        ..PartMetadata::default()
    }];
    film
}

const SHORT: u64 = 900001;
const FEATURE: u64 = 900002;
const REMAKE: u64 = 900003;
const UNRELATED: u64 = 900004;

/// Answers each Kind's search from its list, in the list's order, whatever the name; counts
/// the searches.
#[derive(Default)]
struct Answers {
    films: Vec<TitleMetadata>,
    shows: Vec<TitleMetadata>,
    searches: AtomicUsize,
}

impl MetadataSource for Answers {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.searches.fetch_add(1, Ordering::Relaxed);
        let answer = match query.kind {
            Kind::Film => &self.films,
            Kind::Show => &self.shows,
        };
        future::ready(Ok(answer.clone())).boxed()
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

fn registry(dir: &tempfile::TempDir, source: Arc<dyn MetadataSource>) -> Registry {
    let store = bowerbird_wants::testing::store(dir);
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let mut registry = Registry::default();
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &EventBus::default(),
        &bowerbird_library::LibraryConfig::new(libraries),
        &Caches::new(dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    registry
}

#[tokio::test(start_paused = true)]
async fn a_name_and_year_reads_the_better_known_first_every_time() {
    let dir = tempfile::tempdir().unwrap();
    // An obscure short before the famous feature of its name and year, a well-known
    // namesake of another year, and a better-known film holding both words apart.
    let source = Answers {
        films: vec![
            film(UNRELATED, "Lights Out at the Harbor", 2016, 95, 90000),
            film(SHORT, "Harbor Lights", 2016, 22, 3),
            film(REMAKE, "Harbor Lights", 2009, 101, 30000),
            film(FEATURE, "Harbor Lights", 2016, 128, 12000),
        ],
        ..Answers::default()
    };
    let registry = registry(&dir, Arc::new(source));

    let asked = json!({"kind": "film", "name": "harbor lights", "year": 2016});
    let found = call(&registry, "title_search", asked).await;
    assert_eq!(
        ids(&found),
        [FEATURE, SHORT, REMAKE],
        "name and year, then votes; one not holding the name is left out"
    );

    // What the search bar shows first, and Enter takes.
    let typed = json!({"local": true, "name": "harbor lights", "year": 2016});
    for _ in 0..3 {
        let found = call(&registry, "title_search", typed.clone()).await;
        assert_eq!(ids(&found), [FEATURE, SHORT]);
    }
}

const CARTOON: u64 = 910001;
const ART_FILM: u64 = 910002;
const DRAMA: u64 = 910003;
const OLD_DRAMA: u64 = 910004;
const UNVOTED: u64 = 910005;

/// #2026: a well-known show and an obscure film of one name. Without a Kind both are
/// searched, once each, and the better known leads whichever Kind it is.
#[tokio::test(start_paused = true)]
async fn films_and_shows_of_one_name_rank_by_votes_not_by_turns() {
    let dir = tempfile::tempdir().unwrap();
    let source = Arc::new(Answers {
        films: vec![
            title(Kind::Film, ART_FILM, "Paper Moons", 2016, Some(14)),
            title(Kind::Film, UNVOTED, "Paper Moons", 2003, None),
        ],
        shows: vec![
            title(Kind::Show, CARTOON, "Paper Moons", 1999, Some(4800)),
            title(Kind::Show, OLD_DRAMA, "Paper Moons", 1971, Some(2)),
        ],
        ..Answers::default()
    });
    let registry = registry(&dir, Arc::clone(&source) as Arc<dyn MetadataSource>);

    let found = call(&registry, "title_search", json!({"name": "paper moons"})).await;
    assert_eq!(
        ids(&found),
        [CARTOON, ART_FILM, OLD_DRAMA, UNVOTED],
        "votes across Kinds; no votes counts as none"
    );
    assert_eq!(source.searches.load(Ordering::Relaxed), 2, "one per Kind");

    let film_only = json!({"kind": "film", "name": "paper moons"});
    let found = call(&registry, "title_search", film_only).await;
    assert_eq!(
        ids(&found),
        [ART_FILM, UNVOTED],
        "a Kind asked is that Kind alone"
    );
    assert_eq!(source.searches.load(Ordering::Relaxed), 3);
}

/// #2026: two shows of one name and different years, the better known listed second.
#[tokio::test(start_paused = true)]
async fn two_shows_of_one_name_rank_the_better_known_first() {
    let dir = tempfile::tempdir().unwrap();
    let source = Answers {
        films: vec![title(
            Kind::Film,
            OLD_DRAMA,
            "Glass Harbor",
            1988,
            Some(900),
        )],
        shows: vec![
            title(Kind::Show, ART_FILM, "Glass Harbor", 2009, Some(40)),
            title(Kind::Show, DRAMA, "Glass Harbor", 2022, Some(2600)),
        ],
        ..Answers::default()
    };
    let registry = registry(&dir, Arc::new(source));
    let found = call(&registry, "title_search", json!({"name": "glass harbor"})).await;
    assert_eq!(ids(&found), [DRAMA, OLD_DRAMA, ART_FILM]);
}

/// #2026: a two-word query with an exact answer; the rest share one word with it, or none.
/// Those not holding the name are left out; when no answer holds it, all stay.
#[tokio::test(start_paused = true)]
async fn a_two_word_query_lists_only_results_holding_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = Answers {
        films: vec![
            title(Kind::Film, ART_FILM, "Copper Kettle", 2011, Some(50)),
            title(
                Kind::Film,
                OLD_DRAMA,
                "The Copper Kettle Returns",
                2014,
                Some(10),
            ),
        ],
        shows: vec![
            title(Kind::Show, DRAMA, "Kettle Street", 2020, Some(9000)),
            title(Kind::Show, CARTOON, "Night Ward", 2018, Some(7000)),
        ],
        ..Answers::default()
    };
    let registry = registry(&dir, Arc::new(source));
    let found = call(&registry, "title_search", json!({"name": "copper kettle"})).await;
    assert_eq!(ids(&found), [ART_FILM, OLD_DRAMA]);

    let found = call(&registry, "title_search", json!({"name": "brass pan"})).await;
    assert_eq!(
        ids(&found),
        [DRAMA, CARTOON, ART_FILM, OLD_DRAMA],
        "nothing holds the name: the source matched on what we cannot see"
    );
}

/// A show as TheTVDB answers it: no Votes, named in `languages` languages.
fn unvoted_show(tmdb_id: u64, name: &str, year: u16, languages: u32) -> TitleMetadata {
    let mut show = title(Kind::Show, tmdb_id, name, year, None);
    show.facts.name_languages = Some(languages);
    show
}

/// #2031: shows from a source that counts no Votes, beside rated films of their name. Each
/// language a show is named in stands in for Votes: a show named widely passes all but
/// a famous film, and a show named once passes only a film almost nobody rated.
#[tokio::test(start_paused = true)]
async fn a_show_without_votes_ranks_by_the_languages_it_is_named_in() {
    let dir = tempfile::tempdir().unwrap();
    let source = Arc::new(Answers {
        films: vec![
            title(Kind::Film, ART_FILM, "Night Ferry", 2014, Some(40)),
            title(Kind::Film, REMAKE, "Night Ferry", 1998, Some(25000)),
            title(Kind::Film, SHORT, "Night Ferry", 2020, Some(900)),
        ],
        shows: vec![
            unvoted_show(OLD_DRAMA, "Night Ferry", 1979, 1),
            unvoted_show(DRAMA, "Night Ferry", 2011, 30),
        ],
        ..Answers::default()
    });
    let registry = registry(&dir, Arc::clone(&source) as Arc<dyn MetadataSource>);
    let ranked = [REMAKE, DRAMA, SHORT, OLD_DRAMA, ART_FILM];

    let found = call(&registry, "title_search", json!({"name": "night ferry"})).await;
    assert_eq!(ids(&found), ranked);
    assert_eq!(source.searches.load(Ordering::Relaxed), 2, "one per Kind");

    // Local search ranks the answers it kept by the same rule, with no call.
    let typed = json!({"local": true, "name": "night ferry"});
    let found = call(&registry, "title_search", typed).await;
    assert_eq!(ids(&found), ranked);
    assert_eq!(source.searches.load(Ordering::Relaxed), 2);
}
