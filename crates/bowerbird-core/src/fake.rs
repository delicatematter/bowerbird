//! In-memory plugins, so the engine and each plugin can be tested alone. Behind the `fake`
//! feature: add `bowerbird-core = { workspace = true, features = ["fake"] }` to
//! `[dev-dependencies]`. They touch no disk and no network.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

use crate::operation::{ErrorKind, OperationError};
use crate::parsed_release::ParsedRelease;
use crate::part::Part;
use crate::plugin::{
    Candidate, ClientDownloadId, Decision, DestinationPath, DownloadClient, DownloadFile,
    DownloadState, DownloadStatus, FileMatch, IndexerProtocol, Matcher, MetadataSource, Parser,
    Placed, PlacementMethod, Placer, Processor, RemoveFiles, Rule, SearchQuery, SourcePath,
    TitleMetadata, TitleQuery, Workspace,
};
use crate::release::Release;
use crate::title::{ExternalIds, Title};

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
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        // Any one id in common is a match.
        let found = self.titles.iter().find(|t| {
            (ids.tmdb_id.is_some() && t.ids.tmdb_id == ids.tmdb_id)
                || (ids.imdb_id.is_some() && t.ids.imdb_id == ids.imdb_id)
        });
        let result = found
            .cloned()
            .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no Title with these ids"));
        future::ready(result).boxed()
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

impl IndexerProtocol for FakeIndexerProtocol {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        lock(&self.queries).push(query.clone());
        future::ready(Ok(self.releases.clone())).boxed()
    }
}

/// Returns what was set for a name; any other name parses to just its title.
#[derive(Debug, Clone, Default)]
pub struct FakeParser {
    parsed: HashMap<String, ParsedRelease>,
}

impl FakeParser {
    pub fn with(mut self, name: impl Into<String>, parsed: ParsedRelease) -> Self {
        self.parsed.insert(name.into(), parsed);
        self
    }
}

impl Parser for FakeParser {
    fn parse(&self, name: &str) -> ParsedRelease {
        self.parsed
            .get(name)
            .cloned()
            .unwrap_or_else(|| ParsedRelease {
                titles: vec![name.to_owned()],
                ..ParsedRelease::default()
            })
    }
}

type Decide = dyn Fn(&Candidate<'_>) -> Decision + Send + Sync;

/// Decides by a closure.
pub struct FakeRule {
    decide: Box<Decide>,
}

impl FakeRule {
    pub fn new(decide: impl Fn(&Candidate<'_>) -> Decision + Send + Sync + 'static) -> Self {
        Self {
            decide: Box::new(decide),
        }
    }

    pub fn accept_all(score: i32) -> Self {
        Self::new(move |_| Decision::accept(score, "fake accepts everything"))
    }

    pub fn reject_all() -> Self {
        Self::new(|_| Decision::reject("fake rejects everything"))
    }
}

impl Rule for FakeRule {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        Ok((self.decide)(candidate))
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
    statuses: HashMap<ClientDownloadId, DownloadStatus>,
    removed: Vec<ClientDownloadId>,
}

impl FakeDownloadClient {
    pub fn set_status(&self, id: &ClientDownloadId, status: DownloadStatus) {
        lock(&self.downloads).statuses.insert(id.clone(), status);
    }

    pub fn complete(&self, id: &ClientDownloadId, files: Vec<DownloadFile>) {
        self.set_status(
            id,
            DownloadStatus {
                state: DownloadState::Completed,
                progress: 1.0,
                message: None,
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
}

impl DownloadClient for FakeDownloadClient {
    /// Ids are `fake-1`, `fake-2`, … in order of adding; each starts `queued`.
    fn add<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        let mut downloads = lock(&self.downloads);
        downloads.added.push(release.clone());
        let id = ClientDownloadId::new(format!("fake-{}", downloads.added.len()));
        downloads.statuses.insert(
            id.clone(),
            DownloadStatus {
                state: DownloadState::Queued,
                progress: 0.0,
                message: None,
                files: Vec::new(),
            },
        );
        future::ready(Ok(id)).boxed()
    }

    fn status<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadStatus, OperationError>> {
        let status = lock(&self.downloads).statuses.get(id).cloned();
        future::ready(status.ok_or_else(|| not_found(id))).boxed()
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        _: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        let mut downloads = lock(&self.downloads);
        let result = match downloads.statuses.remove(id) {
            Some(_) => {
                downloads.removed.push(id.clone());
                Ok(())
            }
            None => Err(not_found(id)),
        };
        future::ready(result).boxed()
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
    fn process<'a>(&'a self, _: &'a mut Workspace) -> BoxFuture<'a, Result<(), OperationError>> {
        *lock(&self.runs) += 1;
        let result = match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        };
        future::ready(result).boxed()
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
                part_id: part.id,
            })
            .collect()
    }
}

/// Places nothing on disk; remembers the destinations and reports a `copy` of 0 bytes.
#[derive(Debug, Default)]
pub struct FakePlacer {
    destinations: Mutex<Vec<DestinationPath>>,
}

impl FakePlacer {
    pub fn destinations(&self) -> Vec<DestinationPath> {
        lock(&self.destinations).clone()
    }
}

impl Placer for FakePlacer {
    fn place(
        &self,
        _: SourcePath,
        destination: DestinationPath,
        _: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        lock(&self.destinations).push(destination);
        future::ready(Ok(Placed {
            method: PlacementMethod::Copy,
            bytes: 0,
            fell_back: Vec::new(),
        }))
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::id::{IndexerId, PartId, TitleId};
    use crate::part::PartState;
    use crate::plugin::ReleaseDates;
    use crate::release::DownloadLink;
    use crate::title::Kind;

    fn release() -> Release {
        Release {
            indexer_id: IndexerId::new("fake"),
            name: "Dune.2021.2160p.WEB-DL.x265-GROUP".into(),
            link: DownloadLink::new("magnet:?xt=urn:btih:0"),
            bytes: Some(1),
            seeders: Some(1),
            peers: None,
            published_at: None,
            categories: vec![2000],
            ids: ExternalIds::default(),
            info_url: None,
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
        };
        let found = indexer.search(&query).await.unwrap();
        let id = download_client.add(&found[0]).await.unwrap();
        assert_eq!(
            download_client.status(&id).await.unwrap().state,
            DownloadState::Queued
        );
        let file = |name: &str, bytes| DownloadFile {
            path: PathBuf::from(name),
            bytes,
        };
        client.complete(&id, vec![file("sample.mkv", 1), file("dune.mkv", 9)]);
        let status = download_client.status(&id).await.unwrap();

        let title = Title {
            id: TitleId::new(1),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
        };
        let part = Part {
            id: PartId::new(1),
            title_id: title.id,
            state: PartState::Processing,
            season: None,
            number: None,
            release_dates: ReleaseDates::default(),
        };
        let matches = matcher.match_files(&title, &[part], &status.files);
        assert_eq!(matches.len(), 1, "{matches:?}");
        assert_eq!(matches[0].path, PathBuf::from("dune.mkv"));
        placer
            .place(
                SourcePath::new(&matches[0].path),
                DestinationPath::new("/films/Dune (2021)/Dune (2021).mkv"),
                &[PlacementMethod::Copy],
            )
            .await
            .unwrap();
        download_client
            .remove(&id, RemoveFiles::Keep)
            .await
            .unwrap();
        assert!(download_client.status(&id).await.is_err(), "removed");
    }
}
