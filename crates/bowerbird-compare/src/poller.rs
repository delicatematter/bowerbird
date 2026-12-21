use std::collections::HashMap;
use std::time::Duration;

use crate::import::{ApiKey, Arr, ArrAccess, FileCutoff, ImportInput, ImportSource, Importer};
use bowerbird_core::start::{self, START_WAITS};
use bowerbird_core::store::Store;
use bowerbird_core::{ErrorKind, EventBus, Nudge, Reached, date};
use bowerbird_engine::Engine;
use bowerbird_http::HttpClient;
use bowerbird_rules::{LanguagesOf, Profiles};
use bowerbird_secrets::{SecretUse, Secrets};
use bowerbird_settings::Live;
use bowerbird_wants::warning;

use crate::CompareSettings;
use crate::compare_record::{self, CompareRecord, TheirRecord};
use crate::compare_search::{self, CompareSearch};
use crate::their_nothing;

pub const POLL_EVERY: Duration = Duration::from_secs(15 * 60);

/// Polls between Import runs: an hour, unless a run outlasts a poll and a tick is skipped.
pub const IMPORT_EVERY: u64 = 4;

/// Seconds before the newest record kept that a read starts: a record they write late in
/// the same second is not missed, and the overlap is kept once.
const OVERLAP: i64 = 60;

/// How far back a source's history is first read: their grabs are judged at once instead of
/// waiting for both sides to act on the same film or episode.
pub(crate) const READ_BACK: i64 = 30 * 86_400;

/// Shadow's loop: every `POLL_EVERY` it keeps what each stored Sonarr and Radarr's history
/// gained, imports what they added since the last import, and searches for their new grabs
/// Bowerbird has no choice for. Every `IMPORT_EVERY` polls it runs the whole Import, so what
/// they started monitoring gets its Want.
pub struct Poller {
    settings: Live<CompareSettings>,
    http: HttpClient,
    secrets: Secrets,
    store: Store,
    bus: EventBus,
    importer: Importer,
    engine: Engine,
    profiles: Profiles,
    languages: LanguagesOf,
    /// Each failing source's cause, so a WARN is logged only when it starts or changes.
    failing: HashMap<ImportSource, Reached>,
    /// When the Import last began over each source since start. One that first answers late
    /// is imported then, not at the next hour (#1240).
    imported: HashMap<ImportSource, i64>,
    /// The last Import was refused or stopped short: its WARN is logged once.
    import_failing: bool,
}

impl Poller {
    #[allow(clippy::too_many_arguments, reason = "what `main` built, passed once")]
    pub fn new(
        settings: Live<CompareSettings>,
        http: &HttpClient,
        secrets: &Secrets,
        store: &Store,
        bus: &EventBus,
        importer: Importer,
        engine: &Engine,
        profiles: &Profiles,
        languages: LanguagesOf,
    ) -> Self {
        Self {
            settings,
            http: http.clone(),
            secrets: secrets.clone(),
            store: store.clone(),
            bus: bus.clone(),
            importer,
            engine: engine.clone(),
            profiles: profiles.clone(),
            languages,
            failing: HashMap::new(),
            imported: HashMap::new(),
            import_failing: false,
        }
    }

    pub fn start(mut self) {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(POLL_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut round = 0;
            loop {
                tick.tick().await;
                self.round(round).await;
                round = round.wrapping_add(1);
            }
        });
    }

    /// Poll `round`, counted from 0 at start.
    pub async fn round(&mut self, round: u64) {
        let waits: &[Duration] = if round == 0 { &START_WAITS } else { &[] };
        let mut read = Vec::new();
        for source in [ImportSource::Sonarr, ImportSource::Radarr] {
            let Some(access) = self.access(source) else {
                continue;
            };
            match self.read(source, &access, waits).await {
                Ok(true) => {
                    self.failing.remove(&source);
                    self.warning(source, None).await;
                    read.push((source, access));
                }
                // The store failed, and said so.
                Ok(false) => {}
                Err(cause) => {
                    if self.failing.insert(source, cause) != Some(cause) {
                        tracing::warn!(
                            source = source.as_str(),
                            cause = cause.as_str(),
                            "compare history unreadable"
                        );
                    }
                    self.warning(source, Some(cause)).await;
                }
            }
        }
        // Kept, quiet or failed: an open Compare page's last read and Late follow each round.
        self.bus.nudge(Nudge::Compare);
        let since = (read.iter())
            .map(|(source, _)| self.imported.get(source).copied())
            .collect::<Option<Vec<i64>>>()
            .and_then(|imported| imported.into_iter().min());
        match since {
            _ if read.is_empty() => {}
            Some(since) if !round.is_multiple_of(IMPORT_EVERY) => {
                self.import(read, Some(since - OVERLAP)).await;
            }
            _ => self.import(read, None).await,
        }
        if self.search().await > 0 {
            self.bus.nudge(Nudge::Compare);
        }
    }

    /// Searches once for each grab due (`compare_search::due`), one at a time; how many
    /// were kept.
    async fn search(&self) -> usize {
        let (profiles, languages) = (self.profiles.clone(), (self.languages)());
        let when_done = self.engine.when_done();
        let now = date::now_seconds();
        let due = self
            .store
            .call(move |connection| {
                compare_search::due(connection, &profiles, (&languages, when_done), now)
            })
            .await;
        let due = match due {
            Ok(due) => due,
            Err(error) => {
                tracing::error!(%error, "reading the grabs to search for");
                return 0;
            }
        };
        let mut kept = 0;
        for one in due {
            let answer = (self.engine)
                .release_list_held_at(one.input, one.grabbed_at)
                .await;
            let search = CompareSearch::of(answer, &one.release, date::now_seconds());
            let (source, ids) = (one.source, one.record_ids);
            let written = self
                .store
                .call(move |connection| compare_search::keep(connection, source, &ids, &search))
                .await;
            match written {
                Ok(()) => kept += 1,
                Err(error) => tracing::error!(%error, "keeping a compare search"),
            }
        }
        kept
    }

    /// A stored connection's address and key; none for one not stored, or whose key Secret
    /// only a hand edit left unset.
    fn access(&self, source: ImportSource) -> Option<ArrAccess> {
        let settings = self.settings.get();
        let (url, name) = settings.of(source).given()?;
        let key = self.secrets.get(name, SecretUse::part(source.as_str()))?;
        Some(ArrAccess {
            url: url.to_owned(),
            api_key: ApiKey::new(key.expose().to_owned()),
        })
    }

    /// Raises `source`'s `history_unreadable` for `cause`, or closes it for none.
    async fn warning(&self, source: ImportSource, cause: Option<Reached>) {
        let message = cause.map(|cause| {
            let why = match cause {
                Reached::Refused => "refused the key",
                Reached::WrongApp => "answered in a shape Bowerbird cannot read",
                Reached::Down | Reached::Ready => "did not answer, or answered an error",
            };
            format!("{}'s history: {why}", source.display_name())
        });
        let logged = self
            .store
            .call(move |connection| match message {
                Some(message) => warning::history_unreadable(connection, source.as_str(), message),
                None => warning::history_read(connection, source.as_str()),
            })
            .await;
        match logged {
            Ok(logged) => logged
                .into_iter()
                .for_each(|logged| self.bus.publish(logged)),
            Err(error) => {
                tracing::error!(%error, source = source.as_str(), "keeping the history Warning");
            }
        }
    }

    /// False when the store failed. A read with no answer or an error answer is tried again after each
    /// of `waits`.
    async fn read(
        &self,
        source: ImportSource,
        access: &ArrAccess,
        waits: &[Duration],
    ) -> Result<bool, Reached> {
        let arr = Arr::new(source, access.clone(), self.http.clone()).map_err(|_| Reached::Down)?;
        let now = date::now_seconds();
        let read_to = self
            .store
            .call(move |connection| compare_record::read_to(connection, source, now))
            .await;
        let (read_to, answered) = match read_to {
            Ok(read_to) => read_to,
            Err(error) => {
                tracing::error!(%error, source = source.as_str(), "reading the compare read point");
                return Ok(false);
            }
        };
        let from = if answered {
            read_to - OVERLAP
        } else {
            (read_to - OVERLAP).min(now - READ_BACK)
        };
        let mut params = vec![("date", date::timestamp(from))];
        match source {
            ImportSource::Sonarr => {
                params.push(("includeSeries", "true".to_owned()));
                params.push(("includeEpisode", "true".to_owned()));
            }
            ImportSource::Radarr => params.push(("includeMovie", "true".to_owned())),
        }
        let answer: Vec<serde_json::Value> = start::tried(
            source.as_str(),
            waits,
            |answer| matches!(answer, Err(Reached::Down)),
            || arr.read("/api/v3/history/since", &params),
        )
        .await?;
        let answered = answer.len();
        // One record of a shape this build cannot read must not stop the others.
        let read: Vec<TheirRecord> = answer
            .into_iter()
            .filter_map(|record| serde_json::from_value(record).ok())
            .collect();
        if read.is_empty() && answered > 0 {
            return Err(Reached::WrongApp);
        }
        let newest = read.iter().filter_map(TheirRecord::at).max();
        let records: Vec<(i64, CompareRecord)> = read
            .into_iter()
            .filter_map(|record| Some((record.id, record.kept()?)))
            .collect();
        let read_at = date::now_seconds();
        let kept = self
            .store
            .call(move |connection| {
                compare_record::keep(connection, source, &records, newest, read_at)
            })
            .await;
        match kept {
            Ok(0) => Ok(true),
            Ok(new) => {
                tracing::info!(
                    source = source.as_str(),
                    records = new,
                    "compare history read"
                );
                Ok(true)
            }
            Err(error) => {
                tracing::error!(%error, source = source.as_str(), "keeping compare history");
                Ok(false)
            }
        }
    }

    /// The Import over the sources just read, with its defaults: only what was added there
    /// from `added_since` on, when given. One already running, a person's, is left alone
    /// until the next round.
    async fn import(&mut self, sources: Vec<(ImportSource, ArrAccess)>, added_since: Option<i64>) {
        let began = date::now_seconds();
        let mut input = ImportInput::default();
        let names: Vec<ImportSource> = sources.iter().map(|(source, _)| *source).collect();
        for (source, access) in sources {
            match source {
                ImportSource::Radarr => {
                    input.radarr_url = Some(access.url);
                    input.radarr_api_key = Some(access.api_key);
                }
                ImportSource::Sonarr => {
                    input.sonarr_url = Some(access.url);
                    input.sonarr_api_key = Some(access.api_key);
                }
            }
        }
        let ran = match added_since {
            None => self
                .importer
                .run(input)
                .await
                .map(|(state, cutoffs)| Some((state, Some(cutoffs)))),
            Some(since) => self
                .importer
                .run_added(input, since)
                .await
                .map(|state| state.map(|state| (state, None))),
        };
        if matches!(&ran, Err(refused) if refused.kind == ErrorKind::Conflict) {
            return;
        }
        let ran = match ran {
            Ok(Some((state, cutoffs))) => {
                if let Some(cutoffs) = cutoffs {
                    self.keep_cutoffs(&names, cutoffs, state.error.is_none())
                        .await;
                }
                Ok(state)
            }
            // Nothing was added.
            Ok(None) => {
                self.imported
                    .extend(names.into_iter().map(|source| (source, began)));
                self.import_failing = false;
                return;
            }
            Err(refused) => Err(refused),
        };
        self.imported
            .extend(names.into_iter().map(|source| (source, began)));
        let failing = !matches!(&ran, Ok(ran) if ran.error.is_none());
        let warn = failing && !self.import_failing;
        self.import_failing = failing;
        let ran = match ran {
            Ok(ran) => ran,
            Err(refused) => {
                if warn {
                    // Its message may hold the address.
                    tracing::warn!(
                        "exception.type" = refused.kind.as_str(),
                        "compare import refused"
                    );
                }
                return;
            }
        };
        if warn {
            tracing::warn!("compare import stopped short");
        }
        let counts = ran.counts;
        if counts.titles_added + counts.wants_added > 0 {
            tracing::info!(
                titles_added = counts.titles_added,
                wants_added = counts.wants_added,
                "compare import ran"
            );
        }
    }

    /// Keeps what the Import read of each source's file cutoffs; `whole` when it read
    /// every item.
    async fn keep_cutoffs(&self, sources: &[ImportSource], cutoffs: Vec<FileCutoff>, whole: bool) {
        let sources = sources.to_vec();
        let read_at = date::now_seconds();
        let kept = self
            .store
            .call(move |connection| {
                for source in sources {
                    their_nothing::keep(connection, source, &cutoffs, whole, read_at)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            tracing::error!(%error, "keeping their file cutoffs");
        }
    }
}
