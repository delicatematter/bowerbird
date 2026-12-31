//! In-memory plugins, so the engine and each plugin can be tested alone. Behind the `fake`
//! feature: add `bowerbird-core = { workspace = true, features = ["fake"] }` to
//! `[dev-dependencies]`. They touch no disk and no network.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

use crate::id::ReleaseId;
use crate::library::PlacementRule;
use crate::operation::{ErrorKind, OperationError};
use crate::plugin::{
    CHECKING, ClientDownload, ClientDownloadId, ClientState, Container, ContainerReader,
    DestinationPath, DownloadClient, DownloadClientKind, DownloadFigures, DownloadFile,
    DownloadFiles, DownloadState, FeedPage, FetchedLink, IndexerProtocol, MetadataSource,
    PageToken, Placed, PlacedAs, PlacementMethod, Placer, Processed, Processor, ReadFailure,
    RemoveFiles, SearchQuery, SourcePath, TitleMetadata, TitleQuery, TorrentFile, UnpackLimits,
};
use crate::release::{InfoHash, Release};
use crate::title::{ExternalIds, Kind, Title};
use crate::torrent_hashes::TorrentHashes;
use crate::want::{NotSearched, SearchWait};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        // Only an earlier panic poisons it, and that panic already failed the test.
        Err(_) => panic!("a fake's lock was poisoned by an earlier panic"),
    }
}

/// Answers from a fixed list of Titles.
#[derive(Debug, Clone, Default)]
pub struct FakeMetadataSource {
    pub titles: Vec<TitleMetadata>,
}

impl MetadataSource for FakeMetadataSource {
    /// Same Kind, name equal ignoring ASCII case, and the year when the query has one: a
    /// film's own or its premiere's, as TMDB searches.
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let found: Vec<TitleMetadata> = self
            .titles
            .iter()
            .filter(|t| {
                t.kind == query.kind
                    && t.name.eq_ignore_ascii_case(&query.name)
                    && query.year.is_none_or(|year| {
                        t.year == Some(year) || t.facts.premiere_year == Some(year)
                    })
            })
            .cloned()
            .collect();
        future::ready(Ok(found)).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        // Any one id in common is a match.
        let found = self.titles.iter().find(|t| {
            t.kind == kind
                && ((ids.tmdb_id.is_some() && t.ids.tmdb_id == ids.tmdb_id)
                    || (ids.imdb_id.is_some() && t.ids.imdb_id == ids.imdb_id)
                    || (ids.tvdb_id.is_some() && t.ids.tvdb_id == ids.tvdb_id))
        });
        let result = found
            .cloned()
            .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no title with these ids"));
        future::ready(result).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// A source that misses a long name whole: a search of more than three words
/// finds nothing; a shorter one finds each Title of its Kind whose name starts with it,
/// ignoring ASCII case. Looks up as `titles` does. Counts every call.
#[derive(Debug, Default)]
pub struct LongNameMissingSource {
    pub titles: FakeMetadataSource,
    pub sent: AtomicU64,
}

impl MetadataSource for LongNameMissingSource {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        let term = query.name.to_ascii_lowercase();
        let found = if term.split_whitespace().count() > 3 {
            Vec::new()
        } else {
            (self.titles.titles.iter())
                .filter(|t| t.kind == query.kind && t.name.to_ascii_lowercase().starts_with(&term))
                .cloned()
                .collect()
        };
        future::ready(Ok(found)).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.titles.lookup(kind, ids)
    }

    fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

/// Releases a page holds in [`FakeFeed`].
pub const PAGE: usize = 10;

/// An Indexer as the engine sees it: a Feed newest first in pages of [`PAGE`], and
/// searches that find `found` whatever the query. Both fail while `down`, and are recorded.
/// A Release named in `torrents` is fetched as that file, any other as its magnet; each
/// fetch is recorded by Release name.
#[derive(Debug, Default)]
pub struct FakeFeed {
    pub has_feed: bool,
    pub feed: Mutex<Vec<Release>>,
    /// Those of `feed` the site dates ahead of now.
    pub ahead: Mutex<HashSet<ReleaseId>>,
    pub pages: Mutex<Vec<u32>>,
    pub searches: Mutex<Vec<SearchQuery>>,
    pub found: Mutex<Vec<Release>>,
    pub down: Mutex<bool>,
    /// Empty: used for every Title, as no Adapter bounds it by Kind.
    pub used_for: Vec<PlacementRule>,
    /// Set, its site has no search: only its Feed is read.
    pub feed_only: bool,
    pub film_points: i64,
    pub show_points: i64,
    pub torrents: Mutex<HashMap<String, TorrentFile>>,
    pub fetched: Mutex<Vec<String>>,
    /// Every link asked for fails so.
    pub link_error: Mutex<Option<OperationError>>,
    /// What `search_terms` answers for any query.
    pub terms: Option<String>,
    /// Set, the Tracker searches as an Adapter whose film search asks by IMDb id: a query
    /// with one finds these, one without finds `found`. Its `search_terms` with no `terms`
    /// set is the id, else the name and year.
    pub by_id: Option<Vec<Release>>,
    /// Set, its daily quota is spent until then, Unix seconds: every search and Feed
    /// page is refused at once, as the Rate limit refuses it, and not recorded.
    pub quota_spent_until: Mutex<Option<i64>>,
    /// Set, the site asked for a pause until then: as `quota_spent_until`.
    pub paused_until: Mutex<Option<i64>>,
}

impl FakeFeed {
    pub fn new(has_feed: bool) -> Arc<Self> {
        Arc::new(Self {
            has_feed,
            ..Self::default()
        })
    }

    /// Its Feed is empty; every search finds `releases`.
    pub fn finding(releases: Vec<Release>) -> Arc<Self> {
        Arc::new(Self {
            has_feed: true,
            found: Mutex::new(releases),
            ..Self::default()
        })
    }

    /// Newest last in `releases`, as they appear.
    pub fn publish(&self, releases: impl IntoIterator<Item = Release>) {
        let mut feed = lock(&self.feed);
        for release in releases {
            feed.insert(0, release);
        }
    }

    pub fn find(&self, releases: Vec<Release>) {
        *lock(&self.found) = releases;
    }

    pub fn searches(&self) -> usize {
        lock(&self.searches).len()
    }

    pub fn queries(&self) -> Vec<SearchQuery> {
        lock(&self.searches).clone()
    }

    pub fn pages_read(&self) -> Vec<u32> {
        std::mem::take(&mut *lock(&self.pages))
    }
}

/// Passes on a magnet with no Secret marker, as a fake Indexer's link; anything else is
/// `invalid_input`.
pub fn magnet_link(release: &Release) -> BoxFuture<'_, Result<FetchedLink, OperationError>> {
    let fetched = if release.link.is_magnet() {
        crate::Access::default()
            .fill(&release.link)
            .map(FetchedLink::Magnet)
    } else {
        Err(OperationError::new(
            ErrorKind::InvalidInput,
            "this tracker cannot fetch a torrent link",
        ))
    };
    future::ready(fetched).boxed()
}

fn tracker_down() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "tracker is down")
}

impl FakeFeed {
    fn held(&self) -> Option<SearchWait> {
        let (spent, paused) = (*lock(&self.quota_spent_until), *lock(&self.paused_until));
        let held = |why| move |until| SearchWait { why, until };
        (spent.map(held(NotSearched::QuotaSpent)))
            .or_else(|| paused.map(held(NotSearched::RateLimited)))
    }

    fn refused(&self) -> Option<OperationError> {
        let SearchWait { why, until } = self.held()?;
        let left = until.saturating_sub(crate::date::now_seconds()).max(0);
        let mut spent = OperationError::new(ErrorKind::Unavailable, why.words());
        spent.retry_after = Some(std::time::Duration::from_secs(left.unsigned_abs()));
        Some(spent)
    }
}

impl IndexerProtocol for FakeFeed {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        if let Some(spent) = self.refused() {
            return future::ready(Err(spent)).boxed();
        }
        lock(&self.searches).push(query.clone());
        let answer = if *lock(&self.down) {
            Err(tracker_down())
        } else {
            match (&self.by_id, &query.ids.imdb_id) {
                (Some(by_id), Some(_)) => Ok(by_id.clone()),
                _ => Ok(lock(&self.found).clone()),
            }
        };
        future::ready(answer).boxed()
    }

    fn search_terms<'a>(&'a self, query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        let terms = self.terms.clone().or_else(|| {
            self.by_id.as_ref()?;
            Some(
                query
                    .ids
                    .imdb_id
                    .clone()
                    .unwrap_or_else(|| match query.year {
                        Some(year) => format!("{} {year}", query.name),
                        None => query.name.clone(),
                    }),
            )
        });
        future::ready(terms).boxed()
    }

    fn has_feed(&self) -> bool {
        self.has_feed
    }

    fn used_for(&self, title: &Title) -> bool {
        self.used_for.is_empty() || self.used_for.iter().any(|rule| rule.matches(title))
    }

    fn searched_for(&self, title: &Title) -> bool {
        !self.feed_only && self.used_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
        match kind {
            Kind::Film => self.film_points,
            Kind::Show => self.show_points,
        }
    }

    fn quota_resets_at(&self) -> BoxFuture<'_, Option<i64>> {
        future::ready(*lock(&self.quota_spent_until)).boxed()
    }

    fn search_wait(&self) -> BoxFuture<'_, Option<SearchWait>> {
        future::ready(self.held()).boxed()
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        // Pages by number from 0 until a page comes back empty.
        let page = next
            .and_then(|token| token.0.as_u64())
            .and_then(|page| u32::try_from(page).ok())
            .unwrap_or(0);
        if let Some(spent) = self.refused() {
            return future::ready(Err(spent)).boxed();
        }
        lock(&self.pages).push(page);
        if *lock(&self.down) {
            return future::ready(Err(tracker_down())).boxed();
        }
        let feed = lock(&self.feed);
        let start = page as usize * PAGE;
        let releases: Vec<Release> = feed.iter().skip(start).take(PAGE).cloned().collect();
        let next = (!releases.is_empty())
            .then(|| PageToken(serde_json::Value::from(page.saturating_add(1))));
        future::ready(Ok(FeedPage {
            releases,
            next,
            ahead: lock(&self.ahead).clone(),
            ..Default::default()
        }))
        .boxed()
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        lock(&self.fetched).push(release.name.clone());
        if let Some(error) = &*lock(&self.link_error) {
            return future::ready(Err(error.clone())).boxed();
        }
        match lock(&self.torrents).get(&release.name) {
            Some(file) => future::ready(Ok(FetchedLink::Torrent(file.clone()))).boxed(),
            None => magnet_link(release),
        }
    }
}

/// The torrent file of one file `name` holding `data`, in one piece.
pub fn torrent_of(name: &str, data: &[u8]) -> TorrentFile {
    use sha1::{Digest as _, Sha1};
    let (bytes, long) = (data.len(), name.len());
    let start =
        format!("d4:infod6:lengthi{bytes}e4:name{long}:{name}12:piece lengthi{bytes}e6:pieces20:");
    TorrentFile([start.as_bytes(), &Sha1::digest(data)[..], b"ee"].concat())
}

/// The torrent file of `files` in the folder `name`, in pieces of `piece_bytes`.
pub fn torrent_of_files(name: &str, files: &[(&str, &[u8])], piece_bytes: usize) -> TorrentFile {
    use sha1::{Digest as _, Sha1};
    let text = |text: &str| format!("{}:{text}", text.len());
    let mut listed = String::new();
    let mut data = Vec::new();
    for (path, bytes) in files {
        let path: String = path.split('/').map(text).collect();
        listed += &format!("d6:lengthi{}e4:pathl{path}ee", bytes.len());
        data.extend_from_slice(bytes);
    }
    let pieces: Vec<u8> = (data.chunks(piece_bytes)).flat_map(Sha1::digest).collect();
    let start = format!(
        "d4:infod5:filesl{listed}e4:name{}12:piece lengthi{piece_bytes}e6:pieces{}:",
        text(name),
        pieces.len()
    );
    TorrentFile([start.as_bytes(), &pieces, b"ee"].concat())
}

/// Holds Downloads in memory. A test moves them along with `set_status` or `complete`.
#[derive(Debug, Default)]
pub struct FakeDownloadClient {
    downloads: Mutex<FakeDownloads>,
}

#[derive(Debug, Default)]
struct FakeDownloads {
    kind: DownloadClientKind,
    address: String,
    added: Vec<Release>,
    /// The id of each of `added` that goes by its info hash, not by `fake-1`.
    hashes: HashMap<usize, ClientDownloadId>,
    ids_are_hashes: bool,
    statuses: HashMap<ClientDownloadId, FakeDownload>,
    /// Those under another program's category.
    not_ours: HashSet<ClientDownloadId>,
    removed: Vec<ClientDownloadId>,
    /// Those of `removed` whose files the client was told to keep.
    kept_files: Vec<ClientDownloadId>,
    add_error: Option<OperationError>,
    /// Add errors for the Release of that name only.
    add_errors_of: HashMap<String, OperationError>,
    /// Adds are not listed until `set_status`.
    adds_unlisted: bool,
    list_error: Option<OperationError>,
    files_error: Option<OperationError>,
    downloads_error: Option<OperationError>,
    /// What `shares_files` answers; `None` compares the files of the Downloads it holds.
    shares_files: Option<Result<bool, OperationError>>,
    /// Every call fails with it: the client does not answer. It keeps its Downloads.
    down: Option<OperationError>,
    /// How often `downloads` and `list` were called.
    downloads_calls: usize,
    list_calls: usize,
    files_calls: usize,
    /// What `why_stuck` answers, by Download.
    stuck_reasons: HashMap<ClientDownloadId, String>,
    /// The ids `why_stuck` was asked about, in order.
    why_stuck_asked: Vec<ClientDownloadId>,
    /// The client's own names, where they are not the Release's.
    names: HashMap<ClientDownloadId, String>,
    /// Added by `add_over_files`, in order.
    over_files: Vec<ClientDownloadId>,
    checked_again: Vec<ClientDownloadId>,
    /// Those whose files it checks now.
    checking: HashSet<ClientDownloadId>,
    /// Removals of these fail, as of files it cannot delete.
    stuck_removals: HashMap<ClientDownloadId, OperationError>,
    started: Vec<ClientDownloadId>,
    /// The folder each `add` named, in order.
    added_to: Vec<PathBuf>,
    /// Where it saves a Download, when that is not the deepest folder of its files.
    save_paths: HashMap<ClientDownloadId, PathBuf>,
    /// Adds into it fail, as into one no path mapping gives the client.
    unmapped: Option<PathBuf>,
    /// How often `takes_folder` was called.
    folders_asked: usize,
    refuses_partial: Option<String>,
    refuses_partial_error: Option<OperationError>,
}

#[derive(Debug, Clone)]
struct FakeDownload {
    state: DownloadState,
    progress: f32,
    figures: DownloadFigures,
    files: Vec<DownloadFile>,
}

impl FakeDownloadClient {
    /// The folder each `add` named, in order.
    pub fn added_to(&self) -> Vec<PathBuf> {
        lock(&self.downloads).added_to.clone()
    }

    pub fn checked_again(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).checked_again.clone()
    }

    /// Those `add_over_files` added, in order: each stays `queued`, as under its check, until
    /// `set_status`.
    pub fn over_files(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).over_files.clone()
    }

    /// Those `start` started, in order.
    pub fn started(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).started.clone()
    }

    /// How often `takes_folder` was called.
    pub fn folders_asked(&self) -> usize {
        lock(&self.downloads).folders_asked
    }

    /// Every `add` from now on fails with `error`, or works again with `None`.
    pub fn fail_adds(&self, error: Option<OperationError>) {
        lock(&self.downloads).add_error = error;
    }

    /// Every `add` of the Release named `name` works again.
    pub fn take_adds_of(&self, name: &str) {
        lock(&self.downloads).add_errors_of.remove(name);
    }

    /// Every `add` of the Release named `name` fails with `error`; `fail_adds` wins over it.
    pub fn fail_adds_of(&self, name: &str, error: OperationError) {
        lock(&self.downloads)
            .add_errors_of
            .insert(name.to_owned(), error);
    }

    /// Downloads added from now on are not listed until `set_status`, as qBittorrent lists
    /// a torrent only once libtorrent has it.
    pub fn add_unlisted(&self, unlisted: bool) {
        lock(&self.downloads).adds_unlisted = unlisted;
    }

    /// No path mapping gives the client this folder: an `add` into it fails.
    pub fn unmap(&self, folder: Option<PathBuf>) {
        lock(&self.downloads).unmapped = folder;
    }

    /// Downloads added from now on go by their info hash, as in a real client.
    pub fn go_by_hash(&self) {
        lock(&self.downloads).ids_are_hashes = true;
    }

    /// The client no longer has the Download, as when someone removed it there.
    pub fn forget(&self, id: &ClientDownloadId) {
        lock(&self.downloads).statuses.remove(id);
    }

    /// Every `list` from now on fails with `error`, or works again with `None`.
    pub fn fail_lists(&self, error: Option<OperationError>) {
        lock(&self.downloads).list_error = error;
    }

    /// Every `files` from now on fails with `error`, or works again with `None`.
    pub fn fail_files(&self, error: Option<OperationError>) {
        lock(&self.downloads).files_error = error;
    }

    /// `downloads` fails with `error`, or answers again with `None`.
    pub fn fail_downloads(&self, error: Option<OperationError>) {
        lock(&self.downloads).downloads_error = error;
    }

    /// The client stops answering every call with `error`, or answers again with `None`.
    pub fn set_down(&self, error: Option<OperationError>) {
        lock(&self.downloads).down = error;
    }

    /// Keeps its files.
    pub fn set_status(
        &self,
        id: &ClientDownloadId,
        state: DownloadState,
        progress: f32,
        figures: DownloadFigures,
    ) {
        let mut downloads = lock(&self.downloads);
        let files = downloads
            .statuses
            .get(id)
            .map(|known| known.files.clone())
            .unwrap_or_default();
        downloads.statuses.insert(
            id.clone(),
            FakeDownload {
                state,
                progress,
                figures,
                files,
            },
        );
    }

    /// Lists the Download under `name`, as qBittorrent names a torrent by its own name, not
    /// the one its Tracker lists.
    pub fn set_name(&self, id: &ClientDownloadId, name: &str) {
        lock(&self.downloads)
            .names
            .insert(id.clone(), name.to_owned());
    }

    /// Where it says it saves the Download.
    pub fn set_save_path(&self, id: &ClientDownloadId, folder: PathBuf) {
        lock(&self.downloads).save_paths.insert(id.clone(), folder);
    }

    /// The files it answers for a Download it holds.
    pub fn set_files(&self, id: &ClientDownloadId, files: Vec<DownloadFile>) {
        if let Some(known) = lock(&self.downloads).statuses.get_mut(id) {
            known.files = files;
        }
    }

    pub fn complete(&self, id: &ClientDownloadId, files: Vec<DownloadFile>) {
        lock(&self.downloads).statuses.insert(
            id.clone(),
            FakeDownload {
                state: DownloadState::Completed,
                progress: 1.0,
                figures: DownloadFigures::default(),
                files,
            },
        );
    }

    /// Every Release handed to `add`, in order. A re-add of a removed one is a second entry
    /// under the same id.
    pub fn added(&self) -> Vec<Release> {
        lock(&self.downloads).added.clone()
    }

    pub fn set_refuses_partial(&self, reason: Option<&str>) {
        lock(&self.downloads).refuses_partial = reason.map(str::to_owned);
    }

    /// `refuses_partial` fails with `error`, or answers again with `None`.
    pub fn fail_refuses_partial(&self, error: Option<OperationError>) {
        lock(&self.downloads).refuses_partial_error = error;
    }

    /// What `shares_files` answers from now on, of every Download.
    pub fn set_shares_files(&self, answer: Result<bool, OperationError>) {
        lock(&self.downloads).shares_files = Some(answer);
    }

    pub fn removed(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).removed.clone()
    }

    /// Those removed with `RemoveFiles::Keep`.
    pub fn kept_files(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).kept_files.clone()
    }

    /// The Download is under another program's category from now on: `list` leaves it out.
    pub fn take_label(&self, id: &ClientDownloadId) {
        lock(&self.downloads).not_ours.insert(id.clone());
    }

    /// Which program it is from now on.
    pub fn become_kind(&self, kind: DownloadClientKind) {
        lock(&self.downloads).kind = kind;
    }

    /// The client checks the Download's files from now on: `queued`, at this progress.
    pub fn check(&self, id: &ClientDownloadId, progress: f32) {
        self.set_status(
            id,
            DownloadState::Queued,
            progress,
            DownloadFigures::default(),
        );
        lock(&self.downloads).checking.insert(id.clone());
    }

    /// Every `remove` of the Download fails with `error`; the client answers all else.
    pub fn fail_removals_of(&self, id: &ClientDownloadId, error: OperationError) {
        lock(&self.downloads)
            .stuck_removals
            .insert(id.clone(), error);
    }

    /// Where it is from now on.
    pub fn move_to(&self, address: &str) {
        address.clone_into(&mut lock(&self.downloads).address);
    }

    /// How many `downloads` calls were made.
    pub fn downloads_calls(&self) -> usize {
        lock(&self.downloads).downloads_calls
    }

    /// How many `list` calls were made.
    pub fn list_calls(&self) -> usize {
        lock(&self.downloads).list_calls
    }

    /// How many `files` calls were made.
    pub fn files_calls(&self) -> usize {
        lock(&self.downloads).files_calls
    }

    /// What `why_stuck` answers for the Download from now on.
    pub fn set_stuck_reason(&self, id: &ClientDownloadId, reason: &str) {
        lock(&self.downloads)
            .stuck_reasons
            .insert(id.clone(), reason.to_owned());
    }

    /// Every Download `why_stuck` was asked about, in order.
    pub fn why_stuck_asked(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).why_stuck_asked.clone()
    }
}

impl FakeDownloads {
    /// Of the `nth` Release added, from 1.
    fn id_of(&self, nth: usize) -> ClientDownloadId {
        let hash = self.hashes.get(&nth).cloned();
        hash.unwrap_or_else(|| ClientDownloadId::new(format!("fake-{nth}")))
    }

    fn release_of(&self, id: &ClientDownloadId) -> Option<&Release> {
        let nth = (1..=self.added.len()).find(|nth| self.id_of(*nth) == *id)?;
        self.added.get(nth - 1)
    }

    /// Named after the Release added, unless `name` gave it another.
    fn listed(&self, id: &ClientDownloadId) -> Option<ClientDownload> {
        let download = self.statuses.get(id)?;
        let own = || self.release_of(id).map(|release| release.name.clone());
        Some(ClientDownload {
            client_download_id: id.clone(),
            name: self.names.get(id).cloned().or_else(own)?,
            state: download.state,
            progress: download.progress,
            message: (self.checking.contains(id)).then(|| CHECKING.to_owned()),
            figures: download.figures.clone(),
        })
    }
}

/// The deepest folder holding every file.
fn common_folder(files: &[DownloadFile]) -> PathBuf {
    let mut folder = (files.first().and_then(|file| file.path.parent()))
        .map(Path::to_owned)
        .unwrap_or_default();
    while !files.iter().all(|file| file.path.starts_with(&folder)) && folder.pop() {}
    folder
}

impl FakeDownloads {
    fn takes(&self, folder: &Path) -> Result<(), OperationError> {
        if let Some(down) = &self.down {
            return Err(down.clone());
        }
        if self.unmapped.as_deref() != Some(folder) {
            return Ok(());
        }
        let error = OperationError::new(ErrorKind::Unavailable, "no path mapping");
        Err(error.client_state(ClientState::Error))
    }
}

fn hash_of(release: &Release, fetched: &FetchedLink) -> ClientDownloadId {
    use sha1::{Digest as _, Sha1};
    let of_file = match fetched {
        FetchedLink::Torrent(torrent) => TorrentHashes::of(&torrent.0),
        FetchedLink::Magnet(_) => None,
    };
    let hash = match of_file {
        Some(TorrentHashes::V1(v1) | TorrentHashes::Hybrid { v1, .. }) => Some(v1),
        Some(TorrentHashes::V2(v2)) => Some(v2),
        None => release.info_hash.clone(),
    };
    let made = || InfoHash::from(<[u8; 20]>::from(Sha1::digest(release.id.as_str())));
    hash.unwrap_or_else(made).into()
}

impl DownloadClient for FakeDownloadClient {
    fn kind(&self) -> DownloadClientKind {
        lock(&self.downloads).kind
    }

    fn address(&self) -> String {
        lock(&self.downloads).address.clone()
    }

    fn takes_folder<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, Result<(), OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.folders_asked += 1;
        future::ready(downloads.takes(folder)).boxed()
    }

    /// The info hash of the torrent file, else the Release's, else one made of its id; then the
    /// Download that holds it.
    fn ids_of(&self, release: &Release, fetched: &FetchedLink) -> Vec<ClientDownloadId> {
        let downloads = lock(&self.downloads);
        let held = (downloads.statuses.keys())
            .filter(|id| (downloads.release_of(id)).is_some_and(|added| same(added, release)))
            .cloned();
        std::iter::once(hash_of(release, fetched))
            .chain(held)
            .collect()
    }

    /// Ids are `fake-1`, `fake-2`, … in order of adding; each starts `queued`. A Release
    /// it still holds, or one with the same info hash, answers that Download's id, as a
    /// torrent client keeps one per info hash. One it removed comes back under its old id,
    /// as qBittorrent's id is the info hash.
    fn add<'a>(
        &'a self,
        release: &'a Release,
        fetched: FetchedLink,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        let mut downloads = lock(&self.downloads);
        if let Some(down) = &downloads.down {
            return future::ready(Err(down.clone())).boxed();
        }
        // A worker round that keeps taking one Release never returns, and neither a round count
        // nor a timeout under the paused clock can stop it; this fails the test instead.
        let again = (downloads.added.iter())
            .filter(|added| added.id == release.id)
            .count();
        assert!(
            again < 100,
            "{} added {again} times: the engine takes it again and again",
            release.name
        );
        downloads.added.push(release.clone());
        downloads.added_to.push(folder.to_owned());
        if let Err(error) = downloads.takes(folder) {
            return future::ready(Err(error)).boxed();
        }
        let error = downloads
            .add_error
            .as_ref()
            .or_else(|| downloads.add_errors_of.get(&release.name));
        if let Some(error) = error {
            return future::ready(Err(error.clone())).boxed();
        }
        let same = |id: &&ClientDownloadId| {
            (downloads.release_of(id)).is_some_and(|added| same(added, release))
        };
        if let Some(id) = downloads.statuses.keys().find(same) {
            return future::ready(Ok(id.clone())).boxed();
        }
        let id = match downloads.removed.iter().find(same) {
            Some(removed) => removed.clone(),
            None => {
                let nth = downloads.added.len();
                if downloads.ids_are_hashes {
                    let hash = hash_of(release, &fetched);
                    downloads.hashes.insert(nth, hash);
                }
                downloads.id_of(nth)
            }
        };
        if downloads.adds_unlisted {
            return future::ready(Ok(id)).boxed();
        }
        downloads.statuses.insert(
            id.clone(),
            FakeDownload {
                state: DownloadState::Queued,
                progress: 0.0,
                figures: DownloadFigures::default(),
                files: Vec::new(),
            },
        );
        future::ready(Ok(id)).boxed()
    }

    /// As [`Self::add`], with the torrent's files under `folder`.
    fn add_over_files<'a>(
        &'a self,
        release: &'a Release,
        torrent: &'a TorrentFile,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        async move {
            let fetched = FetchedLink::Torrent(torrent.clone());
            let id = self.add(release, fetched, folder).await?;
            let mut files = crate::torrent_files(&torrent.0).unwrap_or_default();
            for file in &mut files {
                file.path = folder.join(&file.path);
            }
            self.set_files(&id, files);
            lock(&self.downloads).over_files.push(id.clone());
            Ok(id)
        }
        .boxed()
    }

    fn check_again<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        let mut downloads = lock(&self.downloads);
        if let Some(down) = &downloads.down {
            return future::ready(Err(down.clone())).boxed();
        }
        downloads.checked_again.push(id.clone());
        future::ready(Ok(())).boxed()
    }

    fn refuses_partial(&self) -> BoxFuture<'_, Result<Option<String>, OperationError>> {
        let downloads = lock(&self.downloads);
        let error = (downloads.down.as_ref()).or(downloads.refuses_partial_error.as_ref());
        let answer = match error {
            Some(error) => Err(error.clone()),
            None => Ok(downloads.refuses_partial.clone()),
        };
        future::ready(answer).boxed()
    }

    fn start<'a>(&'a self, id: &'a ClientDownloadId) -> BoxFuture<'a, Result<(), OperationError>> {
        let mut downloads = lock(&self.downloads);
        if let Some(down) = &downloads.down {
            return future::ready(Err(down.clone())).boxed();
        }
        if !downloads.statuses.contains_key(id) {
            return future::ready(Err(not_found(id))).boxed();
        }
        downloads.started.push(id.clone());
        future::ready(Ok(())).boxed()
    }

    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.downloads_calls += 1;
        let error = (downloads.down.as_ref()).or(downloads.downloads_error.as_ref());
        if let Some(error) = error {
            return future::ready(Err(error.clone())).boxed();
        }
        let found = ids.iter().filter_map(|id| downloads.listed(id)).collect();
        future::ready(Ok(found)).boxed()
    }

    fn files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadFiles, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.files_calls += 1;
        if let Some(error) = downloads.down.as_ref().or(downloads.files_error.as_ref()) {
            return future::ready(Err(error.clone())).boxed();
        }
        let files = (downloads.statuses.get(id)).map(|download| download.files.clone());
        let files = files.map(|files| DownloadFiles {
            save_path: (downloads.save_paths.get(id).cloned())
                .unwrap_or_else(|| common_folder(&files)),
            files,
        });
        future::ready(files.ok_or_else(|| not_found(id))).boxed()
    }

    fn shares_files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<bool, OperationError>> {
        let downloads = lock(&self.downloads);
        let own = downloads.statuses.get(id);
        let shared = || {
            let others = downloads.statuses.iter().filter(|(other, _)| *other != id);
            (others.flat_map(|(_, other)| &other.files))
                .any(|file| own.is_some_and(|own| own.files.iter().any(|o| o.path == file.path)))
        };
        let answer = match (&downloads.down, &downloads.shares_files) {
            (Some(down), _) => Err(down.clone()),
            (None, Some(answer)) => answer.clone(),
            (None, None) => Ok(shared()),
        };
        future::ready(answer).boxed()
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        let mut downloads = lock(&self.downloads);
        if let Some(down) = &downloads.down {
            return future::ready(Err(down.clone())).boxed();
        }
        if let Some(error) = downloads.stuck_removals.get(id) {
            return future::ready(Err(error.clone())).boxed();
        }
        let result = match downloads.statuses.remove(id) {
            Some(_) => {
                downloads.removed.push(id.clone());
                if files == RemoveFiles::Keep {
                    downloads.kept_files.push(id.clone());
                }
                Ok(())
            }
            None => Err(not_found(id)),
        };
        future::ready(result).boxed()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.list_calls += 1;
        if let Some(error) = downloads.down.as_ref().or(downloads.list_error.as_ref()) {
            return future::ready(Err(error.clone())).boxed();
        }
        let listed = (1..=downloads.added.len())
            .map(|nth| downloads.id_of(nth))
            .filter(|id| !downloads.not_ours.contains(id))
            .filter_map(|id| downloads.listed(&id))
            .collect();
        future::ready(Ok(listed)).boxed()
    }

    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.why_stuck_asked.push(id.clone());
        if let Some(down) = &downloads.down {
            return future::ready(Err(down.clone())).boxed();
        }
        future::ready(Ok(downloads.stuck_reasons.get(id).cloned())).boxed()
    }
}

/// Whether both are one torrent.
fn same(added: &Release, release: &Release) -> bool {
    added.id == release.id || (added.info_hash.is_some() && added.info_hash == release.info_hash)
}

fn not_found(id: &ClientDownloadId) -> OperationError {
    OperationError::new(ErrorKind::NotFound, format!("no download {id}"))
}

/// Takes every file and gives the same ones back; counts its runs. Built with `failing`,
/// it writes into the Unpack folder, as Unpack does, then fails; with `refusing`, it refuses.
#[derive(Debug, Default)]
pub struct FakeProcessor {
    error: Option<OperationError>,
    refusal: Option<String>,
    runs: Mutex<usize>,
}

impl FakeProcessor {
    pub fn failing(error: OperationError) -> Self {
        Self {
            error: Some(error),
            ..Self::default()
        }
    }

    pub fn refusing(reason: &str) -> Self {
        Self {
            refusal: Some(reason.to_owned()),
            ..Self::default()
        }
    }

    pub fn runs(&self) -> usize {
        *lock(&self.runs)
    }
}

impl Processor for FakeProcessor {
    fn takes(&self, _: &DownloadFile) -> bool {
        true
    }

    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a std::path::Path,
        _: UnpackLimits,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        *lock(&self.runs) += 1;
        let result = match (&self.error, &self.refusal) {
            (Some(error), _) => std::fs::create_dir_all(into)
                .and_then(|()| std::fs::write(into.join("partial.mkv"), b"partial"))
                .map_err(|io| OperationError::new(ErrorKind::Internal, io.to_string()))
                .and_then(|()| Err(error.clone())),
            (None, Some(reason)) => Ok(Processed::Refused {
                reason: reason.clone(),
            }),
            (None, None) => Ok(Processed::Done {
                made: taken.to_vec(),
                unread: Vec::new(),
            }),
        };
        future::ready(result).boxed()
    }
}

/// Reads no container, so every file passes verify unread.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeContainerReader;

impl ContainerReader for FakeContainerReader {
    fn read<'a>(
        &'a self,
        _: &'a std::path::Path,
    ) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        future::ready(Ok(None)).boxed()
    }
}

/// Places an empty file at each destination that holds none, so the Guard sees a Media path
/// that holds what it records, and replaces nothing. Remembers the destinations and reports a
/// `copy` of the bytes [`FakePlacer::report`] set, 0 until then.
#[derive(Debug, Default)]
pub struct FakePlacer {
    destinations: Mutex<Vec<DestinationPath>>,
    probed: Mutex<Vec<std::path::PathBuf>>,
    held: Mutex<Option<(std::path::PathBuf, HeldProbe)>>,
    bytes: Mutex<u64>,
    copies: Mutex<HashMap<std::path::PathBuf, PlacedAs>>,
    checked: Mutex<Vec<(std::path::PathBuf, std::path::PathBuf)>>,
}

/// One folder's probe, held by [`FakePlacer::hold_probe`].
#[derive(Debug, Clone, Default)]
pub struct HeldProbe {
    /// Told once the probe began.
    pub began: std::sync::Arc<tokio::sync::Notify>,
    /// Lets it end.
    pub end: std::sync::Arc<tokio::sync::Notify>,
}

impl FakePlacer {
    /// The probe of `dir` waits until it is let end.
    pub fn hold_probe(&self, dir: std::path::PathBuf) -> HeldProbe {
        let held = HeldProbe::default();
        *lock(&self.held) = Some((dir, held.clone()));
        held
    }

    pub fn destinations(&self) -> Vec<DestinationPath> {
        lock(&self.destinations).clone()
    }

    /// The folders probed so far, in order.
    pub fn probed(&self) -> Vec<std::path::PathBuf> {
        lock(&self.probed).clone()
    }

    /// What each later copy check into `dir` finds; a hard link until set.
    pub fn place_as(&self, dir: std::path::PathBuf, placed: PlacedAs) {
        lock(&self.copies).insert(dir, placed);
    }

    /// The copy checks since the last call, each the two folders, in order.
    pub fn take_checked(&self) -> Vec<(std::path::PathBuf, std::path::PathBuf)> {
        std::mem::take(&mut lock(&self.checked))
    }

    /// The size each later placement reports.
    pub fn report(&self, bytes: u64) {
        *lock(&self.bytes) = bytes;
    }
}

impl Placer for FakePlacer {
    fn place(
        &self,
        _: SourcePath,
        destination: DestinationPath,
        _: &crate::id::JobId,
        _: &[PlacementMethod],
        _: Option<crate::plugin::Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let path = destination.as_path();
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                {
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                    opened => opened.map(drop),
                }
            });
        if let Err(error) = written {
            let error = OperationError::new(crate::ErrorKind::Internal, error.to_string());
            return future::ready(Err(error)).boxed();
        }
        lock(&self.destinations).push(destination);
        future::ready(Ok(Placed {
            method: PlacementMethod::Copy,
            placed_as: PlacedAs::Copy,
            bytes: *lock(&self.bytes),
            fell_back: Vec::new(),
        }))
        .boxed()
    }

    fn check_copy(
        &self,
        from: std::path::PathBuf,
        into: std::path::PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        let placed = (lock(&self.copies).get(&into).copied()).unwrap_or(PlacedAs::HardLink);
        lock(&self.checked).push((from, into));
        future::ready(Ok(placed)).boxed()
    }

    fn probe(
        &self,
        dir: std::path::PathBuf,
    ) -> BoxFuture<'_, Result<crate::plugin::StorageProbe, OperationError>> {
        let held = lock(&self.held).clone();
        let held = held.filter(|(at, _)| *at == dir).map(|(_, held)| held);
        lock(&self.probed).push(dir);
        async move {
            if let Some(held) = held {
                held.began.notify_one();
                held.end.notified().await;
            }
            Ok(crate::plugin::StorageProbe {
                filesystem: "fake".into(),
                methods: vec![PlacementMethod::Copy],
                fell_back: Vec::new(),
                read_only: false,
                denied: None,
                cannot_move: None,
            })
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::id::{IndexerId, JobId, ReleaseId};
    use crate::release::DownloadLink;
    use crate::title::Kind;

    fn release() -> Release {
        Release {
            id: ReleaseId::of(&IndexerId::new("fake"), "Dune.2021.2160p.WEB-DL.x265-GROUP"),
            indexer_id: IndexerId::new("fake"),
            name: "Dune.2021.2160p.WEB-DL.x265-GROUP".into(),
            link: DownloadLink::marked("magnet:?xt=urn:btih:0", &crate::Access::default()),
            bytes: Some(1),
            seeders: Some(1),
            peers: None,
            published_at: None,
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        }
    }

    // Through `Arc<dyn _>`, as the engine holds them, which also proves the traits object-safe.
    #[tokio::test]
    async fn a_release_goes_from_indexer_to_placer() {
        let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(vec![release()]);
        let client = Arc::new(FakeDownloadClient::default());
        let download_client: Arc<dyn DownloadClient> = client.clone();
        let placer: Arc<dyn Placer> = Arc::new(FakePlacer::default());

        let query = SearchQuery {
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            season: None,
            number: None,
            air_date: None,
            absolute: None,
        };
        let found = indexer.search(&query).await.unwrap();
        let fetched = indexer.fetch_link(&found[0]).await.unwrap();
        let id = (download_client
            .add(&found[0], fetched, Path::new("/downloads"))
            .await)
            .unwrap();
        let ids = [id.clone()];
        assert_eq!(
            download_client.downloads(&ids).await.unwrap()[0].state,
            DownloadState::Queued
        );
        let file = |name: &str, bytes| DownloadFile {
            path: PathBuf::from(name),
            bytes,
        };
        client.complete(&id, vec![file("dune.mkv", 9)]);
        let files = download_client.files(&id).await.unwrap().files;
        let films = tempfile::tempdir().unwrap();
        placer
            .place(
                SourcePath::in_folder("", &files[0].path),
                DestinationPath::new(films.path().join("Dune (2021)/Dune (2021).mkv")),
                &JobId::generate(),
                &[PlacementMethod::Copy],
                None,
            )
            .await
            .unwrap();
        download_client
            .remove(&id, RemoveFiles::Keep)
            .await
            .unwrap();
        assert!(download_client.files(&id).await.is_err(), "removed");
    }
}
