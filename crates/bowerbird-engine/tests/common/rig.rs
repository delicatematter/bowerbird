//! What most files set up: a World, one Engine over it, and the calls a test makes on both.

use std::collections::VecDeque;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{CallContext, Caller, Kind, OperationError, Registry, Release, Title};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_profiles::Profiles;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

use super::World;

pub const GB: u64 = 1_000_000_000;

/// A World and one Engine over it. Derefs to the World.
pub struct Rig {
    pub world: World,
    /// Replaced only before the first call, whose Registry [`Self::call`] keeps; later by
    /// [`Self::restart`].
    pub engine: Engine,
    pub profiles: Profiles,
    pub settings: EngineSettings,
    pub plugins: Plugins,
    calls: std::sync::OnceLock<Registry>,
}

impl Rig {
    /// One Tracker, `tracker`, under `profiles`.
    pub fn new(profiles: Value, tracker: &Arc<FakeFeed>) -> Self {
        Self::with(World::new(), profiles, |plugins| {
            plugins.indexers = super::indexers(vec![("tracker", tracker.clone())]);
        })
    }

    /// An Engine over `world` with the plugins `change` leaves.
    pub fn with(world: World, profiles: Value, change: impl FnOnce(&mut Plugins)) -> Self {
        let settings = world.settings();
        Self::with_settings(world, settings, profiles, change)
    }

    pub fn with_settings(
        world: World,
        settings: EngineSettings,
        profiles: Value,
        change: impl FnOnce(&mut Plugins),
    ) -> Self {
        let profiles = super::profiles(profiles);
        let mut plugins = Plugins {
            profiles: profiles.clone(),
            ..world.plugins()
        };
        change(&mut plugins);
        let engine = world.engine(settings.clone(), plugins.clone());
        Self {
            world,
            engine,
            profiles,
            settings,
            plugins,
            calls: std::sync::OnceLock::new(),
        }
    }

    /// A fresh Engine over the same store, settings and plugins, in the World's mode now.
    pub fn restart(&mut self) {
        self.engine = (self.world).engine(self.settings.clone(), self.plugins.clone());
        self.calls = std::sync::OnceLock::new();
    }

    pub fn registry(&self) -> Registry {
        self.world.registry_with(&self.profiles, &self.engine)
    }

    /// `operation` as a signed-in User calls it.
    pub async fn call(&self, operation: &str, input: Value) -> Value {
        call(self.calls.get_or_init(|| self.registry()), operation, input).await
    }

    pub async fn try_call(&self, operation: &str, input: Value) -> Result<Value, OperationError> {
        try_call(self.calls.get_or_init(|| self.registry()), operation, input).await
    }

    /// Follows the Feeds, starts what is due and works every Job at `at`, Unix seconds.
    pub async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.pace(at).await;
    }

    /// [`Self::run`] with no look at the Feeds.
    pub async fn pace(&self, at: i64) {
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// The Job and Task workers' rounds, once a second, for `seconds`.
    pub async fn work(&self, seconds: u64) {
        let engine = &self.engine;
        let working = async {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::join!(
                    async {
                        while tokio::time::timeout(Duration::from_secs(5), engine.run_tasks())
                            .await
                            .is_err()
                        {}
                    },
                    async {
                        for _ in 0..5 {
                            engine.tick().await.unwrap();
                            every.tick().await;
                        }
                    }
                );
            }
        };
        let _: Result<(), _> = tokio::time::timeout(Duration::from_secs(seconds), working).await;
    }

    /// A run of `search_again` and what its Tasks do. How many it queued.
    pub async fn search_again(&self) -> usize {
        let queued = self.engine.search_again().await.unwrap();
        self.work(5).await;
        queued
    }

    pub async fn tick(&self) {
        tick(&self.engine).await;
    }
}

impl Deref for Rig {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

/// Three rounds of the worker: enough to send a Release, or to place a complete Download.
pub async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

/// A signed-in User's call.
pub fn user() -> CallContext {
    CallContext {
        caller: Caller::User(UserId::generate()),
    }
}

/// A call with an agent's Token.
pub fn agent() -> CallContext {
    CallContext {
        caller: Caller::Token {
            user: UserId::generate(),
            token: TokenId::generate(),
            scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
        },
    }
}

pub async fn try_call(
    registry: &Registry,
    operation: &str,
    input: Value,
) -> Result<Value, OperationError> {
    registry.call(user(), operation, input).await
}

/// [`try_call`], or a panic naming the operation and its error.
pub async fn call(registry: &Registry, operation: &str, input: Value) -> Value {
    (try_call(registry, operation, input).await)
        .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
}

/// A Profile of these resolutions, best first, with no size range.
pub fn levels(resolutions: &[&str]) -> Value {
    let levels: Vec<Value> = (resolutions.iter())
        .map(|resolution| json!({ "resolution": resolution }))
        .collect();
    json!({ "levels": levels })
}

/// The Profile `hd`: 1080p only.
pub fn hd() -> Value {
    json!({ "hd": levels(&["1080p"]) })
}

/// `name` from the Tracker `tracker`, its size not given.
pub fn unsized_release(name: &str) -> Release {
    Release {
        bytes: None,
        ..super::release_from("tracker", name)
    }
}

/// `name` from the Tracker `tracker`, `gb` GB.
pub fn release_gb(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        ..super::release_from("tracker", name)
    }
}

impl World {
    /// The names of the Releases sent to the download client, in order.
    pub fn taken(&self) -> Vec<String> {
        let added = self.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// The one number `sql` reads.
    pub async fn count(&self, sql: &'static str) -> i64 {
        self.store
            .call(move |c| Ok(c.query_row(sql, [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    /// How many Jobs were ever made.
    pub async fn jobs_made(&self) -> i64 {
        self.count("SELECT count(*) FROM job").await
    }
}

type Answer = BoxFuture<'static, Result<Vec<Release>, OperationError>>;

/// A Tracker whose search answer is worked out from the query. Everything else is `feed`'s.
pub struct Answering {
    pub feed: Arc<FakeFeed>,
    answer: Box<dyn Fn(&SearchQuery) -> Answer + Send + Sync>,
    asked: Mutex<Vec<SearchQuery>>,
    /// One is awaited as each next Release's file is fetched.
    pub at_fetch: Mutex<VecDeque<BoxFuture<'static, ()>>>,
    /// One is awaited as each next Feed page is read.
    pub at_page: Mutex<VecDeque<BoxFuture<'static, ()>>>,
}

impl Answering {
    pub fn new(answer: impl Fn(&SearchQuery) -> Vec<Release> + Send + Sync + 'static) -> Arc<Self> {
        Self::over(FakeFeed::new(false), move |query| {
            futures::future::ready(Ok(answer(query))).boxed()
        })
    }

    pub fn over(
        feed: Arc<FakeFeed>,
        answer: impl Fn(&SearchQuery) -> Answer + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            feed,
            answer: Box::new(answer),
            asked: Mutex::default(),
            at_fetch: Mutex::default(),
            at_page: Mutex::default(),
        })
    }

    pub fn asked(&self) -> Vec<SearchQuery> {
        self.asked.lock().unwrap().clone()
    }
}

impl IndexerProtocol for Answering {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        self.asked.lock().unwrap().push(query.clone());
        (self.answer)(query)
    }

    fn search_terms<'a>(&'a self, query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        self.feed.search_terms(query)
    }

    fn has_feed(&self) -> bool {
        self.feed.has_feed()
    }

    fn used_for(&self, title: &Title) -> bool {
        self.feed.used_for(title)
    }

    fn searched_for(&self, title: &Title) -> bool {
        self.feed.searched_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
        self.feed.points(kind)
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        let first = self.at_page.lock().unwrap().pop_front();
        Box::pin(async move {
            if let Some(first) = first {
                first.await;
            }
            self.feed.feed_page(next).await
        })
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        let first = self.at_fetch.lock().unwrap().pop_front();
        Box::pin(async move {
            if let Some(first) = first {
                first.await;
            }
            self.feed.fetch_link(release).await
        })
    }
}
