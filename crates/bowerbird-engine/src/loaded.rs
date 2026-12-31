//! A Media path that is not loaded, its disk maybe not mounted (BEHAVIORS.md 8.4): the Engine
//! looks before it starts a download or places a file, and holds back what goes there until a scan
//! finds the Media path loaded.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::PoisonError;
use std::time::Duration;

use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Library, MediaPath, Nudge, TitleFlag, duration_words};
use bowerbird_library::{
    Absent, LibraryScanInput, Looks, STANDS_TO_START, absent_by_refusal, gauges, media_file,
    media_path_storage,
};
use bowerbird_wants::want::{self, Unplaceable};

use crate::engine::{Engine, folder_exists};
use crate::task::OWN;

/// A disk that sleeps has this long to answer; past it, the Media path does not read.
const ANSWERS_IN: Duration = Duration::from_secs(30);

impl Engine {
    /// [`Engine::unplaceable`], once each Media path the Titles go to was looked at within the
    /// last hour: asked where a download starts.
    pub(crate) async fn unplaceable_now(
        &self,
        title_ids: BTreeSet<TitleId>,
    ) -> Result<BTreeMap<TitleId, Unplaceable>, StoreError> {
        if let Some(library) = self.inner.library_config.library() {
            let (config, ids) = (library.clone(), title_ids.clone());
            let media_paths = (self.inner.store)
                .read(move |c| media_path_storage::media_paths_for(c, &config, &ids))
                .await?;
            for id in media_paths {
                if let Some(media_path) = library.media_path(&id) {
                    self.look(&library, media_path, STANDS_TO_START).await?;
                }
            }
        }
        self.unplaceable(title_ids).await
    }

    /// Looks at the Media path unless its last answer is no older than `stands`, and keeps
    /// what changed.
    pub(crate) async fn look(
        &self,
        library: &Library,
        media_path: &MediaPath,
        stands: Duration,
    ) -> Result<(), StoreError> {
        // One kept as not loaded waits for a scan.
        if self.not_loaded(library).await?.contains(&media_path.id) {
            return Ok(());
        }
        let looks = self.inner.library_config.looks().clone();
        // An older answer that it is not loaded may be out of date: look before keeping it so.
        if looks.known(media_path, stands) == Some(None) {
            return Ok(());
        }
        let there = self
            .answer(&looks, media_path, |looks, media_path| {
                (looks.last_is_there(media_path)).then_some(None)
            })
            .await;
        let absent = match there {
            Some(absent) => absent,
            None => {
                let recorded = self.recorded(&media_path.id).await?;
                self.answer(&looks, media_path, move |looks, media_path| {
                    Some(looks.look(media_path, recorded))
                })
                .await
                .flatten()
            }
        };
        match absent {
            Some(absent) => self.keep_not_loaded(media_path, absent).await,
            None => Ok(()),
        }
    }

    /// `ask` off the runtime; a disk that does not answer in time does not read.
    async fn answer(
        &self,
        looks: &Looks,
        media_path: &MediaPath,
        ask: impl FnOnce(&Looks, &MediaPath) -> Option<Option<Absent>> + Send + 'static,
    ) -> Option<Option<Absent>> {
        let asked = tokio::task::spawn_blocking({
            let (looks, media_path) = (looks.clone(), media_path.clone());
            move || ask(&looks, &media_path)
        });
        let error = match tokio::time::timeout(ANSWERS_IN, asked).await {
            Ok(Ok(answer)) => return answer,
            Ok(Err(error)) => error.to_string(),
            Err(_) => format!("no answer in {}", duration_words(ANSWERS_IN)),
        };
        let absent = Absent::Unreadable {
            path: media_path.path.clone(),
            error,
        };
        looks.not_loaded(media_path, absent.clone());
        Some(Some(absent))
    }

    /// What `ask` finds on the disk of `path`; `None` where it does not answer in time, and at
    /// once while an earlier one still hangs, so a hung disk never uses up the threads. One given
    /// up on ends when the disk answers: `ask` must do no harm that late.
    pub(crate) async fn on_disk<T: Send + 'static>(
        &self,
        path: &Path,
        ask: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        let hung = || (self.inner.hung.lock()).unwrap_or_else(PoisonError::into_inner);
        if hung().get(path).is_some_and(|asked| !asked.is_finished()) {
            return None;
        }
        let mut asked = tokio::spawn(ask);
        match tokio::time::timeout(ANSWERS_IN, &mut asked).await {
            Ok(Ok(answer)) => Some(answer),
            Ok(Err(error)) => {
                tracing::error!(%error, path = %path.display(), "asking a disk");
                None
            }
            Err(_) => {
                tracing::warn!(path = %path.display(), "a disk does not answer");
                hung().insert(path.to_owned(), asked.abort_handle());
                None
            }
        }
    }

    /// Whether `path` is a folder; `None` where its disk does not answer.
    pub(crate) async fn folder_answers(&self, path: &Path) -> Option<bool> {
        let folder = path.to_owned();
        self.on_disk(path, async move { folder_exists(&folder).await })
            .await
    }

    async fn recorded(
        &self,
        id: &MediaPathId,
    ) -> Result<Vec<bowerbird_core::LibraryPath>, StoreError> {
        let id = id.clone();
        (self.inner.store)
            .read(move |c| media_file::live_paths(c, &id))
            .await
    }

    /// The Media paths kept as not loaded.
    pub(crate) async fn not_loaded(
        &self,
        library: &Library,
    ) -> Result<BTreeSet<MediaPathId>, StoreError> {
        let library = library.clone();
        (self.inner.store)
            .read(move |c| absent_by_refusal(c, &library))
            .await
    }

    /// Raises its Warning. One whose folder reads is scanned once: every file there may have
    /// a new name, which only a scan can tell.
    async fn keep_not_loaded(
        &self,
        media_path: &MediaPath,
        absent: Absent,
    ) -> Result<(), StoreError> {
        let reads = matches!(absent, Absent::NoneFound { .. });
        let (id, path) = (media_path.id.clone(), media_path.path.clone());
        let logged = (self.inner.store)
            .call(move |c| bowerbird_library::refuse_absent(c, &id, &path, &absent))
            .await?;
        if logged.is_empty() {
            return Ok(());
        }
        for event in logged {
            self.inner.bus.publish(event);
        }
        if reads {
            self.scan_one(&media_path.id).await;
        } else {
            // Its files read not found now.
            self.inner.bus.nudge(Nudge::Scan {
                media_path_id: media_path.id.clone(),
                running: false,
            });
        }
        Ok(())
    }

    async fn scan_one(&self, media_path_id: &MediaPathId) {
        let input = LibraryScanInput {
            media_path_id: Some(media_path_id.clone()),
            ..LibraryScanInput::default()
        };
        if let Err(error) = self.queue_scans(input, OWN).await {
            tracing::warn!(media_path = %media_path_id, %error, "queuing a media path's scan");
        }
    }

    /// Notes that something was passed over for these Parts while their Media path was not
    /// loaded.
    pub(crate) async fn pass_over(
        &self,
        passed: Vec<(TitleId, Vec<PartId>)>,
    ) -> Result<(), StoreError> {
        if passed.is_empty() {
            return Ok(());
        }
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                for (id, parts) in &passed {
                    want::set_flag(&transaction, id, TitleFlag::SearchAgain, parts)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await
    }

    /// `library` without the Media paths where no scan ever ended; whole when that cannot be read.
    pub(crate) async fn scanned_before(&self, library: Option<Library>) -> Option<Library> {
        let mut library = library?;
        let of = library.clone();
        let scanned = (self.inner.store).read(move |c| gauges::scanned_since(c, &of, i64::MIN));
        match scanned.await {
            Ok(scanned) => library.media_paths.retain(|one| scanned.contains(&one.id)),
            Err(error) => tracing::error!(%error, "reading which media paths were scanned"),
        }
        Some(library)
    }

    /// At a start: a scan of each Media path kept as not loaded, which closes its Warning if it
    /// is loaded now.
    pub async fn scan_not_loaded(&self) -> Result<(), StoreError> {
        if let Some(library) = self.inner.library_config.library() {
            for id in self.not_loaded(&library).await? {
                self.scan_one(&id).await;
            }
        }
        Ok(())
    }
}
