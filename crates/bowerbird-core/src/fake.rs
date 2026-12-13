//! In-memory plugins, so the engine and each plugin can be tested alone. Behind the `fake`
//! feature: add `bowerbird-core = { workspace = true, features = ["fake"] }` to
//! `[dev-dependencies]`. They touch no disk and no network.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

use crate::operation::{ErrorKind, OperationError};
use crate::part::Part;
use crate::plugin::{
    ClientDownload, ClientDownloadId, Container, ContainerReader, DestinationPath, DownloadClient,
    DownloadFigures, DownloadFile, DownloadState, FeedPage, FetchedLink, FileMatch,
    IndexerProtocol, Matcher, MetadataSource, PageToken, Placed, PlacementMethod, Placer,
    Processed, Processor, ReadFailure, RemoveFiles, SearchQuery, SourcePath, TitleMetadata,
    TitleQuery, Workspace,
};
use crate::release::Release;
use crate::title::{ExternalIds, Kind, Title};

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
    /// Same Kind, name equal ignoring ASCII case, and the year when the query has one.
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
                    && query.year.is_none_or(|year| t.year == Some(year))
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
            .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no Title with these ids"));
        future::ready(result).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// Returns every Release it holds, whatever the query, and remembers the queries.
#[derive(Debug, Default)]
pub struct FakeIndexerProtocol {
    pub releases: Vec<Release>,
    queries: Mutex<Vec<SearchQuery>>,
}

impl FakeIndexerProtocol {
    pub fn new(releases: Vec<Release>) -> Self {
        Self {
            releases,
            queries: Mutex::default(),
        }
    }

    pub fn queries(&self) -> Vec<SearchQuery> {
        lock(&self.queries).clone()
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
            "this Indexer cannot fetch a torrent link",
        ))
    };
    future::ready(fetched).boxed()
}

/// Has no Feed, no interval and no priority.
impl IndexerProtocol for FakeIndexerProtocol {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        lock(&self.queries).push(query.clone());
        future::ready(Ok(self.releases.clone())).boxed()
    }

    fn has_feed(&self) -> bool {
        false
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn feed_page<'a>(
        &'a self,
        _: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        future::ready(Ok(FeedPage::default())).boxed()
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        magnet_link(release)
    }
}

/// Holds Downloads in memory. A test moves them along with `set_status` or `complete`.
#[derive(Debug, Default)]
pub struct FakeDownloadClient {
    downloads: Mutex<FakeDownloads>,
}

#[derive(Debug, Default)]
struct FakeDownloads {
    added: Vec<Release>,
    statuses: HashMap<ClientDownloadId, FakeDownload>,
    removed: Vec<ClientDownloadId>,
    /// Those of `removed` whose files the client was told to keep.
    kept_files: Vec<ClientDownloadId>,
    add_error: Option<OperationError>,
    list_error: Option<OperationError>,
    /// How often `downloads` and `list` were called.
    downloads_calls: usize,
    list_calls: usize,
}

#[derive(Debug, Clone)]
struct FakeDownload {
    state: DownloadState,
    progress: f32,
    figures: DownloadFigures,
    files: Vec<DownloadFile>,
}

impl FakeDownloadClient {
    /// Every `add` from now on fails with `error`, or works again with `None`.
    pub fn fail_adds(&self, error: Option<OperationError>) {
        lock(&self.downloads).add_error = error;
    }

    /// Every `list` from now on fails with `error`, or works again with `None`.
    pub fn fail_lists(&self, error: Option<OperationError>) {
        lock(&self.downloads).list_error = error;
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

    /// Every Release handed to `add`, in order.
    pub fn added(&self) -> Vec<Release> {
        lock(&self.downloads).added.clone()
    }

    pub fn removed(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).removed.clone()
    }

    /// Those removed with `RemoveFiles::Keep`.
    pub fn kept_files(&self) -> Vec<ClientDownloadId> {
        lock(&self.downloads).kept_files.clone()
    }

    /// How many `downloads` calls were made.
    pub fn downloads_calls(&self) -> usize {
        lock(&self.downloads).downloads_calls
    }

    /// How many `list` calls were made.
    pub fn list_calls(&self) -> usize {
        lock(&self.downloads).list_calls
    }
}

impl FakeDownloads {
    /// Named after the Release added, `fake-1` first.
    fn listed(&self, id: &ClientDownloadId) -> Option<ClientDownload> {
        let download = self.statuses.get(id)?;
        let index: usize = id.as_str().strip_prefix("fake-")?.parse().ok()?;
        let release = self.added.get(index.checked_sub(1)?)?;
        Some(ClientDownload {
            client_download_id: id.clone(),
            name: release.name.clone(),
            state: download.state,
            progress: download.progress,
            message: None,
            figures: download.figures.clone(),
        })
    }
}

impl DownloadClient for FakeDownloadClient {
    /// Ids are `fake-1`, `fake-2`, … in order of adding; each starts `queued`.
    fn add<'a>(
        &'a self,
        release: &'a Release,
        _: FetchedLink,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.added.push(release.clone());
        if let Some(error) = &downloads.add_error {
            return future::ready(Err(error.clone())).boxed();
        }
        let id = ClientDownloadId::new(format!("fake-{}", downloads.added.len()));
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

    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.downloads_calls += 1;
        let found = ids.iter().filter_map(|id| downloads.listed(id)).collect();
        future::ready(Ok(found)).boxed()
    }

    fn files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Vec<DownloadFile>, OperationError>> {
        let files = lock(&self.downloads)
            .statuses
            .get(id)
            .map(|download| download.files.clone());
        future::ready(files.ok_or_else(|| not_found(id))).boxed()
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        let mut downloads = lock(&self.downloads);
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
        if let Some(error) = &downloads.list_error {
            return future::ready(Err(error.clone())).boxed();
        }
        let listed = (1..=downloads.added.len())
            .filter_map(|index| downloads.listed(&ClientDownloadId::new(format!("fake-{index}"))))
            .collect();
        future::ready(Ok(listed)).boxed()
    }
}

fn not_found(id: &ClientDownloadId) -> OperationError {
    OperationError::new(ErrorKind::NotFound, format!("no download {id}"))
}

/// Changes nothing; counts its runs, or fails every one when built with `failing`.
#[derive(Debug, Default)]
pub struct FakeProcessor {
    error: Option<OperationError>,
    runs: Mutex<usize>,
}

impl FakeProcessor {
    pub fn failing(error: OperationError) -> Self {
        Self {
            error: Some(error),
            runs: Mutex::default(),
        }
    }

    pub fn runs(&self) -> usize {
        *lock(&self.runs)
    }
}

impl Processor for FakeProcessor {
    fn process<'a>(
        &'a self,
        _: &'a mut Workspace,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        *lock(&self.runs) += 1;
        let result = match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(Processed::Done),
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

/// Pairs the largest files with the Parts, in order: for a film, the biggest file is it.
/// Files of equal size keep their input order.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeMatcher;

impl Matcher for FakeMatcher {
    fn match_files(&self, _: &Title, parts: &[Part], files: &[DownloadFile]) -> Vec<FileMatch> {
        let mut largest: Vec<&DownloadFile> = files.iter().collect();
        largest.sort_by_key(|file| std::cmp::Reverse(file.bytes));
        let pairs = largest.into_iter().zip(parts);
        pairs
            .map(|(file, part)| FileMatch {
                path: file.path.clone(),
                part_id: part.id.clone(),
            })
            .collect()
    }
}

/// Places nothing on disk (a `retire` still runs); remembers the destinations and reports a
/// `copy` of the bytes [`FakePlacer::report`] set, 0 until then.
#[derive(Debug, Default)]
pub struct FakePlacer {
    destinations: Mutex<Vec<DestinationPath>>,
    bytes: Mutex<u64>,
}

impl FakePlacer {
    pub fn destinations(&self) -> Vec<DestinationPath> {
        lock(&self.destinations).clone()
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
        retire: Option<crate::plugin::Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        if let Some(Err(error)) = retire.map(|retire| retire()) {
            let error = OperationError::new(crate::ErrorKind::Internal, error.to_string());
            return future::ready(Err(error)).boxed();
        }
        lock(&self.destinations).push(destination);
        future::ready(Ok(Placed {
            method: PlacementMethod::Copy,
            bytes: *lock(&self.bytes),
            fell_back: Vec::new(),
        }))
        .boxed()
    }

    fn probe(
        &self,
        _: std::path::PathBuf,
    ) -> BoxFuture<'_, Result<crate::plugin::StorageProbe, OperationError>> {
        future::ready(Ok(crate::plugin::StorageProbe {
            filesystem: "fake".into(),
            methods: vec![PlacementMethod::Copy],
            fell_back: Vec::new(),
            read_only: false,
        }))
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::id::{IndexerId, JobId, PartId, ReleaseId, TitleId};
    use crate::part::PartState;
    use crate::plugin::ReleaseDates;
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
        }
    }

    // Through `Arc<dyn _>`, as the engine holds them, which also proves the traits object-safe.
    #[tokio::test]
    async fn a_release_goes_from_indexer_to_placer() {
        let indexer: Arc<dyn IndexerProtocol> = Arc::new(FakeIndexerProtocol::new(vec![release()]));
        let client = Arc::new(FakeDownloadClient::default());
        let download_client: Arc<dyn DownloadClient> = client.clone();
        let matcher: Arc<dyn Matcher> = Arc::new(FakeMatcher);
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
        let id = download_client.add(&found[0], fetched).await.unwrap();
        let ids = [id.clone()];
        assert_eq!(
            download_client.downloads(&ids).await.unwrap()[0].state,
            DownloadState::Queued
        );
        let file = |name: &str, bytes| DownloadFile {
            path: PathBuf::from(name),
            bytes,
        };
        client.complete(&id, vec![file("sample.mkv", 1), file("dune.mkv", 9)]);
        let files = download_client.files(&id).await.unwrap();

        let title = Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
            status: None,
        };
        let part = Part {
            id: PartId::generate(),
            title_id: title.id.clone(),
            state: PartState::Processing,
            season: None,
            number: None,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
        };
        let matches = matcher.match_files(&title, &[part], &files);
        assert_eq!(matches.len(), 1, "{matches:?}");
        assert_eq!(matches[0].path, PathBuf::from("dune.mkv"));
        placer
            .place(
                SourcePath::new(&matches[0].path),
                DestinationPath::new("/films/Dune (2021)/Dune (2021).mkv"),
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
