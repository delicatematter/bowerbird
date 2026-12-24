//! A Media path that is not loaded, its disk maybe not mounted (BEHAVIORS.md 8.4): the Engine
//! looks before it starts a download or places a file, holds back what goes there, and goes on by
//! itself once the Media path is loaded.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{MutexGuard, PoisonError};
use std::time::Duration;

use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Library, LoggedEvent, MediaPath, Nudge, TitleFlag};
use bowerbird_library::{
    Absent, LOOK_AGAIN, LibraryScanInput, Looks, STANDS_TO_START, absent_by_refusal, media_file,
    media_path_storage,
};
use bowerbird_wants::want::{self, Unplaceable};
use tokio::time::Instant;

use crate::engine::Engine;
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
        let looks = self.inner.library_config.looks().clone();
        let known = looks.known(media_path, stands);
        let kept = self.not_loaded(library).await?.contains(&media_path.id);
        let absent = match known {
            Some(absent) => absent,
            // Looked at again every ten minutes, not at each ask.
            None if kept => return Ok(()),
            None => {
                let there = self
                    .answer(&looks, media_path, |looks, media_path| {
                        (looks.last_is_there(media_path)).then_some(None)
                    })
                    .await;
                match there {
                    Some(absent) => absent,
                    None => {
                        let recorded = self.recorded(&media_path.id).await?;
                        self.answer(&looks, media_path, move |looks, media_path| {
                            Some(looks.look(media_path, recorded))
                        })
                        .await
                        .flatten()
                    }
                }
            }
        };
        match absent {
            Some(absent) if !kept => self.keep_not_loaded(media_path, absent).await,
            None if kept => self.is_loaded(library, media_path).await,
            _ => Ok(()),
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
            Err(_) => format!("no answer in {} seconds", ANSWERS_IN.as_secs()),
        };
        let absent = Absent::Unreadable {
            path: media_path.path.clone(),
            error,
        };
        looks.not_loaded(media_path, absent.clone());
        Some(Some(absent))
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
        self.looked_again()
            .insert(media_path.id.clone(), Instant::now());
        self.publish(logged);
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

    /// Closes its Warning, scans it, and goes on with what waited for it.
    async fn is_loaded(&self, library: &Library, media_path: &MediaPath) -> Result<(), StoreError> {
        let (id, config) = (media_path.id.clone(), library.clone());
        let closed = (self.inner.store)
            .call(move |c| bowerbird_library::loaded_again(c, &config, &id))
            .await?;
        let Some(logged) = closed else {
            return Ok(());
        };
        tracing::info!(media_path = %media_path.id, "a Media path is loaded again");
        self.looked_again().remove(&media_path.id);
        self.publish(logged);
        self.scan_one(&media_path.id).await;
        self.go_on().await
    }

    fn publish(&self, logged: Vec<LoggedEvent>) {
        for event in logged {
            self.inner.bus.publish(event);
        }
    }

    async fn scan_one(&self, media_path_id: &MediaPathId) {
        let input = LibraryScanInput {
            media_path_id: Some(media_path_id.clone()),
            confirm_gone: false,
        };
        if let Err(error) = self.queue_scans(input, OWN).await {
            tracing::warn!(media_path = %media_path_id, %error, "queuing a Media path's scan");
        }
    }

    /// Searches once for each Title passed over whose Media path is loaded now, and wakes the
    /// worker for the downloads that wait to be placed.
    pub(crate) async fn go_on(&self) -> Result<(), StoreError> {
        self.inner.wake.notify_one();
        let flagged = (self.inner.store)
            .read(|c| want::flagged(c, TitleFlag::SearchWhenLoaded))
            .await?;
        if flagged.is_empty() {
            return Ok(());
        }
        let waiting = self
            .unplaceable(flagged.iter().map(|(id, _)| id.clone()).collect())
            .await?;
        let back: Vec<(TitleId, Vec<PartId>)> = (flagged.into_iter())
            .filter(|(id, _)| !matches!(waiting.get(id), Some(Unplaceable::NotLoaded(_))))
            .map(|(id, parts)| (id, parts.into_iter().collect()))
            .collect();
        let titles = back.iter().map(|(id, _)| id.clone()).collect();
        if let Err(error) = self.queue_searches(titles, OWN).await {
            tracing::error!(%error, "searching for the Titles passed over");
            return Ok(());
        }
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                for (id, parts) in &back {
                    want::clear_flag(&transaction, id, TitleFlag::SearchWhenLoaded, parts)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await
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
                    want::set_flag(&transaction, id, TitleFlag::SearchWhenLoaded, parts)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await
    }

    /// Looks again at each Media path that is not loaded, ten minutes after the last look, and
    /// at once after a start. With every one loaded, no disk is touched.
    pub async fn look_again(&self) -> Result<(), StoreError> {
        let Some(library) = self.inner.library_config.library() else {
            return Ok(());
        };
        let looks = self.inner.library_config.looks().clone();
        let kept = self.not_loaded(&library).await?;
        for (id, absent) in looks.all_absent() {
            // Found by a check that keeps nothing itself, such as a delete's.
            if let Some(media_path) = library.media_path(&id).filter(|_| !kept.contains(&id)) {
                self.keep_not_loaded(media_path, absent).await?;
            }
        }
        for media_path in &library.media_paths {
            let id = &media_path.id;
            if !kept.contains(id) {
                continue;
            }
            let rests =
                (self.looked_again().get(id)).is_some_and(|looked| looked.elapsed() < LOOK_AGAIN);
            if rests {
                continue;
            }
            self.looked_again().insert(id.clone(), Instant::now());
            let recorded = self.recorded(id).await?;
            let looked = self
                .answer(&looks, media_path, move |looks, media_path| {
                    looks.look_again(media_path, &recorded)
                })
                .await;
            match looked {
                None => {}
                Some(Some(absent)) => self.keep_not_loaded(media_path, absent).await?,
                Some(None) => self.is_loaded(&library, media_path).await?,
            }
        }
        Ok(())
    }

    fn looked_again(&self) -> MutexGuard<'_, BTreeMap<MediaPathId, Instant>> {
        (self.inner.looked_again.lock()).unwrap_or_else(PoisonError::into_inner)
    }
}
