use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bowerbird_core::KindReceiver;
use bowerbird_core::id::LibraryId;
use bowerbird_core::{
    CallContext, ErrorKind, Event, EventBus, Kind, Library, Operation, OperationError,
};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::{FilmMatcher, Unmatchable, is_disc_folder, is_video};
use crate::media_file::{self, Adopted, Adoption, Found, LibraryPath};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryScanInput {
    pub library_id: LibraryId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryScanOutput {
    pub adopted: Vec<Adopted>,
    /// Files already recorded by an earlier scan or placement.
    pub known: u32,
    pub unmatched: Vec<Unmatched>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Unmatched {
    pub path: LibraryPath,
    pub reason: Unmatchable,
}

pub struct LibraryScan {
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) libraries: KindReceiver<Library>,
}

impl Operation for LibraryScan {
    const NAME: &'static str = "library_scan";
    const DESCRIPTION: &'static str = "Adopt the films already in a Library: match each film \
        folder to a Title (creating it if none matches), record its video file as a media \
        file and mark the Part available. Reads the Library, never changes it. Safe to rerun; \
        files recorded before are counted as known. Lists what it could not match and why.";
    type Input = LibraryScanInput;
    type Output = LibraryScanOutput;

    async fn call(
        &self,
        _: CallContext,
        input: LibraryScanInput,
    ) -> Result<LibraryScanOutput, OperationError> {
        let library = self.libraries.borrow().get(&input.library_id).cloned();
        let Some(library) = library else {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("library {}", input.library_id),
            )
            .with_hint("config_list with kind library shows the Libraries and their errors"));
        };
        // Only film folders are read so far; a show Library's would adopt nonsense.
        if !library.holds(Kind::Film) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!(
                    "library_id: Library {} holds no films; its kinds are {}",
                    input.library_id,
                    library
                        .kinds
                        .iter()
                        .map(|kind| kind.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
            .with_hint(
                "library_scan reads film folders only; add film to its kinds or scan a film Library",
            ));
        }
        let started = Instant::now();
        let root = library.path;
        // Off the store's lock: only the adoption below holds it.
        let walked = tokio::task::spawn_blocking(move || walk(&root, FilmMatcher))
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))??;
        let walk_ms = started.elapsed().as_millis();
        let library_id = input.library_id.clone();
        let bus = self.bus.clone();
        let unmatched = u32::try_from(walked.unmatched.len()).unwrap_or(u32::MAX);
        let adoption = self
            .store
            .call(move |connection| {
                record_scan(connection, &bus, &library_id, walked.found, unmatched)
            })
            .await?;
        tracing::info!(
            library = %input.library_id,
            adopted = adoption.adopted.len(),
            known = adoption.known,
            unmatched,
            walk_ms,
            total_ms = started.elapsed().as_millis(),
            "library scan finished"
        );
        Ok(LibraryScanOutput {
            adopted: adoption.adopted,
            known: adoption.known,
            unmatched: walked.unmatched,
        })
    }
}

/// Adopts what the walk found and appends the one `library_scanned` Event, in one
/// transaction.
fn record_scan(
    connection: &mut Connection,
    bus: &EventBus,
    library_id: &LibraryId,
    found: Vec<Found>,
    unmatched: u32,
) -> Result<Adoption, StoreError> {
    let transaction = connection.transaction()?;
    let adoption = media_file::adopt(&transaction, library_id, found)?;
    let titles: BTreeSet<_> = adoption.adopted.iter().map(|a| a.title_id).collect();
    let event = Event::LibraryScanned {
        library_id: library_id.clone(),
        titles: u32::try_from(titles.len()).unwrap_or(u32::MAX),
        adopted: u32::try_from(adoption.adopted.len()).unwrap_or(u32::MAX),
        known: adoption.known,
        unmatched,
    };
    let logged = event_log::append(&transaction, &event)?;
    transaction.commit()?;
    // After the commit: subscribers must never see an Event the log rolled back.
    bus.publish(logged);
    Ok(adoption)
}

#[derive(Debug, thiserror::Error)]
#[error("reading {}: {source}", path.display())]
struct WalkError {
    path: PathBuf,
    source: io::Error,
}

impl From<WalkError> for OperationError {
    fn from(error: WalkError) -> Self {
        let kind = match error.source.kind() {
            io::ErrorKind::NotFound => ErrorKind::NotFound,
            _ => ErrorKind::Unavailable,
        };
        OperationError::new(kind, error.to_string())
            .with_hint("check the Library's path exists and the process may read it")
    }
}

#[derive(Debug, Default)]
struct Walked {
    found: Vec<Found>,
    unmatched: Vec<Unmatched>,
}

/// One level of film folders under the root, plus films loose at the root. Subfolders of
/// a film folder hold extras, so they are not entered.
fn walk(root: &Path, matcher: FilmMatcher) -> Result<Walked, WalkError> {
    let mut walked = Walked::default();
    for entry in entries(root).map_err(|source| WalkError {
        path: root.to_owned(),
        source,
    })? {
        let Some(name) = entry.name.to_str() else {
            walked.unmatched.push(Unmatched {
                path: LibraryPath::new(entry.name.to_string_lossy()),
                reason: Unmatchable::NotUtf8,
            });
            continue;
        };
        if entry.is_dir {
            folder(root, name, matcher, &mut walked);
        } else if is_video(Path::new(name)) {
            let path = LibraryPath::new(name);
            match matcher.identify(None, name) {
                Ok(film) => walked.found.push(Found {
                    path,
                    bytes: entry.bytes,
                    film,
                }),
                Err(reason) => walked.unmatched.push(Unmatched { path, reason }),
            }
        }
    }
    Ok(walked)
}

fn folder(root: &Path, name: &str, matcher: FilmMatcher, walked: &mut Walked) {
    let unmatched = |reason| Unmatched {
        path: LibraryPath::new(name),
        reason,
    };
    let Ok(entries) = entries(&root.join(name)) else {
        walked.unmatched.push(unmatched(Unmatchable::Unreadable));
        return;
    };
    let disc = entries
        .iter()
        .any(|entry| entry.is_dir && entry.name.to_str().is_some_and(is_disc_folder));
    let mut videos: Vec<Entry> = entries
        .into_iter()
        .filter(|entry| {
            let path = Path::new(&entry.name);
            !entry.is_dir && is_video(path)
        })
        .collect();
    // Largest first: that one is the film, any other is a second cut or a stray.
    videos.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    let mut videos = videos.into_iter();
    let Some(film) = videos.next() else {
        let reason = if disc {
            Unmatchable::DiscFolder
        } else {
            Unmatchable::NoVideo
        };
        walked.unmatched.push(unmatched(reason));
        return;
    };
    for extra in videos {
        let path = LibraryPath::new(format!("{name}/{}", extra.name.to_string_lossy()));
        walked.unmatched.push(Unmatched {
            path,
            reason: Unmatchable::ExtraVideo,
        });
    }
    let Some(file) = film.name.to_str() else {
        let path = format!("{name}/{}", film.name.to_string_lossy());
        walked.unmatched.push(Unmatched {
            path: LibraryPath::new(path),
            reason: Unmatchable::NotUtf8,
        });
        return;
    };
    let path = LibraryPath::new(format!("{name}/{file}"));
    match matcher.identify(Some(name), file) {
        Ok(identified) => walked.found.push(Found {
            path,
            bytes: film.bytes,
            film: identified,
        }),
        Err(reason) => walked.unmatched.push(Unmatched { path, reason }),
    }
}

struct Entry {
    name: std::ffi::OsString,
    is_dir: bool,
    bytes: u64,
}

/// Sorted by name so a report reads in order; dot files are skipped. Follows symlinks.
fn entries(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        // A dangling symlink is not worth failing the folder over.
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        entries.push(Entry {
            name,
            is_dir: metadata.is_dir(),
            bytes: metadata.len(),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::{EventBus, Kind, PartState, Scope};
    use bowerbird_store::StoreSettings;
    use bowerbird_store::want::{self, NewWant};

    use super::*;
    use crate::media_file::MIGRATIONS;

    fn touch(root: &Path, path: &str, bytes: u64) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(&path).unwrap().set_len(bytes).unwrap();
    }

    async fn scan(store: &Store, bus: &EventBus, root: &Path) -> (Adoption, Vec<Unmatched>) {
        let walked = walk(root, FilmMatcher).unwrap();
        let library_id = LibraryId::new("films");
        let bus = bus.clone();
        let unmatched = u32::try_from(walked.unmatched.len()).unwrap();
        let adoption = store
            .call(move |connection| {
                record_scan(connection, &bus, &library_id, walked.found, unmatched)
            })
            .await
            .unwrap();
        (adoption, walked.unmatched)
    }

    #[tokio::test]
    async fn adopts_film_folders_and_lists_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("films");
        touch(&root, "Dune (2021)/Dune (2021) [Bluray-1080p].mkv", 2000);
        touch(&root, "Dune (2021)/Dune (2021)-trailer.mkv", 50);
        touch(&root, "Dune (2021)/Dune (2021) [Bluray-1080p].nfo", 1);
        touch(
            &root,
            "Arrival (2016)/Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
            1500,
        );
        touch(&root, "Arrival (2016)/Sample/arrival-sample.mkv", 10);
        touch(&root, "Heat (1995)/Heat (1995) [Remux-2160p].mkv", 9000);
        touch(&root, "Heat (1995)/Heat (1995) [DVD].avi", 700);
        touch(&root, "Alien (1979) [Bluray-1080p].mkv", 1200);
        touch(&root, "Empty (2020)/Empty (2020).nfo", 1);
        touch(&root, "Home Videos/birthday.mp4", 100);
        touch(&root, "Silver Tide (2009)/Silver Tide (2009).ISO", 2500);
        touch(&root, "Brazil (1985)/VIDEO_TS/VTS_01_1.VOB", 1000);
        touch(&root, ".DS_Store", 1);

        let settings = StoreSettings {
            path: dir.path().join("bowerbird.db"),
        };
        let store = Store::new(settings, &[MIGRATIONS]);
        let wanted = store
            .call(|connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: bowerbird_core::ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                    library_id: LibraryId::new("films"),
                };
                want::add(connection, &EventBus::default(), input)
            })
            .await
            .unwrap();

        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let (adoption, unmatched) = scan(&store, &bus, &root).await;
        let adopted: Vec<(&str, bool)> = adoption
            .adopted
            .iter()
            .map(|a| (a.path.as_str(), a.title_created))
            .collect();
        assert_eq!(
            adopted,
            vec![
                ("Alien (1979) [Bluray-1080p].mkv", true),
                (
                    "Arrival (2016)/Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
                    true
                ),
                ("Dune (2021)/Dune (2021) [Bluray-1080p].mkv", false),
                ("Heat (1995)/Heat (1995) [Remux-2160p].mkv", true),
                ("Silver Tide (2009)/Silver Tide (2009).ISO", true),
            ]
        );
        assert_eq!(
            adoption.adopted[2].title_id, wanted.title.id,
            "Dune reuses the Want's Title"
        );
        let unmatched: Vec<(&str, Unmatchable)> = unmatched
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(
            unmatched,
            vec![
                ("Brazil (1985)", Unmatchable::DiscFolder),
                ("Empty (2020)", Unmatchable::NoVideo),
                ("Heat (1995)/Heat (1995) [DVD].avi", Unmatchable::ExtraVideo),
                ("Home Videos/birthday.mp4", Unmatchable::NoYear),
            ]
        );

        let title_id = wanted.title.id;
        let parts = store
            .call(move |connection| want::parts(connection, title_id))
            .await
            .unwrap();
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].state, PartState::Available);

        let summary = |adopted, known| Event::LibraryScanned {
            library_id: LibraryId::new("films"),
            titles: adopted,
            adopted,
            known,
            unmatched: 4,
        };
        assert_eq!(events.try_recv().unwrap().event, summary(5, 0));

        let (again, _) = scan(&store, &bus, &root).await;
        assert_eq!(again.adopted, Vec::new());
        assert_eq!(again.known, 5);
        assert_eq!(events.try_recv().unwrap().event, summary(0, 5));
        let logged = store
            .call(|connection| {
                event_log::recent(
                    connection,
                    &event_log::Recent {
                        limit: 10,
                        ..Default::default()
                    },
                )
            })
            .await
            .unwrap();
        let scans = logged
            .iter()
            .filter(|e| e.event.name() == "library_scanned");
        assert_eq!(scans.count(), 2, "one Event per scan, in the log too");
    }
}
