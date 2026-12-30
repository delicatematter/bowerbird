//! The search of the Library a tuning save offers: the Titles it judges anew are searched for,
//! what is better than the held files is shown, and only an Apply downloads it. A `title.preview`
//! Task searches one Title through the queue, never what was answered under 12 hours ago
//! (last_search.rs), and Apply starts Jobs on those same answers. Why: docs/architecture/searching.md.

use std::collections::{BTreeSet, HashSet};

use bowerbird_core::comparison::episode_runs;
use bowerbird_core::id::{IndexerId, PartId, ProfileId, TaskId, TitleId};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::title::name_and_year;
use bowerbird_core::want::SearchWait;
use bowerbird_core::{
    CallContext, Caller, ComparisonReason, ErrorKind, Operation, OperationError, PartState,
    Release, SearchTerms, TokenScope, ToolClass, Word, date,
};
use bowerbird_profiles::CompiledProfile;
use bowerbird_wants::want;
use futures::future::BoxFuture;
use rusqlite::{Connection, OptionalExtension};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::Map;

use crate::decide::Judged;
use crate::engine::{Asker, Engine, asked_terms, search_now};
use crate::job::{self, Job, StepOutcome};
use crate::last_search::{self, LastSearch};
use crate::pick::{RankedBy, Subject, judge_as_job, stored};
use crate::release_rank::{RankedRelease, held_row, ranked_row};
use crate::task::{self, OwedSearch, TaskChange, TaskRecord, TaskWait};
use crate::task_handlers::{
    SEARCH_QUIT, SEARCH_QUIT_AFTER, TITLE_PREVIEW, TaskHandler, read as change_of, tagged,
    within_paced,
};

/// The one row of `library_search`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LibrarySearchRecord {
    /// What the saves changed: `scoring.hdr`, `engine.languages`, `profile.hd`, `tracker.example`.
    changed: BTreeSet<String>,
    /// The last one's time, RFC 3339, UTC.
    changed_at: String,
    /// Set while it searches, or waits for Apply.
    #[serde(default)]
    started_at: Option<String>,
}

/// A row of `library_search_title`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct TitleSearched {
    #[serde(default)]
    done: bool,
    #[serde(default)]
    not_searched: Option<String>,
    /// The searches of the Trackers that failed; none in a row an older build wrote.
    #[serde(default)]
    failed: Vec<SearchTerms>,
    #[serde(default)]
    found: Vec<Found>,
    /// Unix seconds: the oldest answer `found` was judged from.
    #[serde(default)]
    answered_at: i64,
}

/// One Release better than what is held, and the Parts its search asked for.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Found {
    group: Vec<PartId>,
    parts: Option<String>,
    reason: Option<Word<ComparisonReason>>,
    held: Option<RankedRelease>,
    release: RankedRelease,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibrarySearchGetInput {
    /// Answer `found` and `not_searched` too.
    #[serde(default)]
    pub rows: bool,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct LibrarySearchOutput {
    pub state: LibrarySearchState,
    /// What the saves since the last search changed: `scoring.hdr`, `engine.languages`,
    /// `profile.hd`, `tracker.example`.
    pub changed: Vec<String>,
    /// RFC 3339, UTC: the last such save.
    pub changed_at: Option<String>,
    pub started_at: Option<String>,
    /// The titles it searches.
    pub titles: u32,
    /// Those done.
    pub searched: u32,
    /// Titles with a held file something better was found for.
    pub replacements: u32,
    /// Titles with something missing that was found.
    pub added: u32,
    /// What Apply downloads.
    pub bytes: u64,
    /// The trackers its queued searches wait for.
    pub waits_for: Vec<IndexerId>,
    /// When the first of them takes a search again; null while it searches.
    pub waits: Option<TaskWait>,
    pub found: Vec<FoundRelease>,
    pub not_searched: Vec<TitleNotSearched>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySearchState {
    /// No save changed a judgment since the last search.
    #[default]
    None,
    /// One did: a search is offered.
    Offered,
    /// Titles are searched; the values it judges by cannot be saved.
    Searching,
    /// Every title is searched: Apply or cancel.
    Searched,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FoundRelease {
    pub title_id: TitleId,
    /// With its year.
    pub title: String,
    /// `S03E07–E09`; null for a film.
    pub parts: Option<String>,
    /// Why it betters the held file; null for what is missing.
    pub reason: Option<Word<ComparisonReason>>,
    /// Null for what is missing.
    pub held: Option<RankedRelease>,
    pub release: RankedRelease,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleNotSearched {
    pub title_id: TitleId,
    pub title: String,
    pub reason: String,
    /// When trackers did not answer: what each was asked, and why it failed.
    pub terms: Vec<SearchTerms>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySearchAction {
    Start,
    Apply,
    Cancel,
    Dismiss,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibrarySearchInput {
    /// `apply` downloads, for a person only; `dismiss` drops the offer.
    pub action: LibrarySearchAction,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibrarySearchDone {
    /// With `start`, the titles queued; with `apply`, the jobs started.
    pub started: u32,
}

const NOT_ENDED: &str = "the search did not end";
/// Its answers' links are gone, so it cannot be applied.
const TOO_OLD: &str = "found over 12 hrs ago";

/// Those of `part_ids` a search may still bring a file for: missing, or held and not settled by
/// a person, and in no running Job.
pub(crate) fn open_parts(
    connection: &Connection,
    part_ids: &[PartId],
) -> Result<Vec<PartId>, StoreError> {
    let mut open = Vec::new();
    for id in part_ids {
        let part = match want::part(connection, id) {
            Err(StoreError::NotFound(_)) => continue,
            part => part?,
        };
        if matches!(part.state, PartState::Missing | PartState::Available)
            && job::held_elsewhere(connection, None, id)?.is_none()
            && !want::is_kept_as_is(connection, id)?
        {
            open.push(id.clone());
        }
    }
    Ok(open)
}

/// The Releases Jobs for `group` would take out of `releases`: the best, then as `let_go_starts`
/// goes on, the best of the rest for the Parts it leaves.
pub(crate) fn picks(
    subject: &Subject,
    profile: &CompiledProfile,
    by: &RankedBy,
    group: &[PartId],
    releases: Vec<Release>,
) -> Vec<Judged> {
    let (mut left, mut releases) = (group.to_vec(), releases);
    let mut picks = Vec::new();
    while !left.is_empty() && !releases.is_empty() {
        let (mut judged, best) = judge_as_job(subject, profile, by, &left, releases);
        let Some(best) = best else {
            break;
        };
        let pick = judged.swap_remove(best);
        left.retain(|part| !pick.held.contains(part));
        releases = (judged.into_iter())
            .filter(|other| other.outcome == StepOutcome::Accepted)
            .filter(|other| other.held.iter().any(|part| left.contains(part)))
            .filter(|other| !other.held.iter().any(|part| pick.held.contains(part)))
            .map(|other| other.release)
            .collect();
        picks.push(pick);
    }
    picks
}

/// A show's Parts, `S03E07–E09`; none for a film.
pub(crate) fn parts_label(subject: &Subject, part_ids: &[PartId]) -> Option<String> {
    let parts = subject.of(part_ids);
    let numbers = (parts.iter()).filter_map(|part| Some((part.season?, part.number?)));
    episode_runs(numbers.collect())
}

fn read(connection: &Connection) -> Result<Option<LibrarySearchRecord>, StoreError> {
    let body: Option<String> = connection
        .query_row("SELECT body FROM library_search WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    body.map(|body| record::decode("library_search", "1", &body))
        .transpose()
}

fn write(connection: &Connection, search: &LibrarySearchRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT OR REPLACE INTO library_search (id, body) VALUES (1, ?1)",
        [record::encode(search)?],
    )?;
    Ok(())
}

fn forget(connection: &Connection) -> Result<(), StoreError> {
    connection.execute("DELETE FROM library_search", [])?;
    connection.execute("DELETE FROM library_search_title", [])?;
    Ok(())
}

/// Whether it searches or waits for Apply.
fn active(connection: &Connection) -> Result<bool, StoreError> {
    Ok(read(connection)?.is_some_and(|search| search.started_at.is_some()))
}

/// Its Titles still listed, by name.
fn titles(
    connection: &Connection,
) -> Result<Vec<(bowerbird_core::Title, TitleSearched)>, StoreError> {
    let rows: Vec<(TitleId, String)> = connection
        .prepare(
            "SELECT title_id, library_search_title.body FROM library_search_title
             JOIN title ON title.id = title_id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut titles = Vec::new();
    for (id, body) in rows {
        let title = want::title(connection, &id)?;
        if !title.removed {
            // One another build wrote that does not read is searched again.
            titles.push((title, serde_json::from_str(&body).unwrap_or_default()));
        }
    }
    titles.sort_by_cached_key(|(title, _)| title.name.to_lowercase());
    Ok(titles)
}

fn conflict(why: &str) -> StoreError {
    StoreError::Conflict(why.to_owned())
}

/// A Title read for its search.
struct Reading {
    subject: Subject,
    groups: Vec<Vec<PartId>>,
    searches: Vec<LastSearch>,
}

impl Engine {
    /// Offers a search of `title_ids`, which a save of `changed` judges anew, with those
    /// offered before.
    pub async fn offer_library_search(
        &self,
        changed: BTreeSet<String>,
        title_ids: Vec<TitleId>,
    ) -> Result<(), OperationError> {
        if title_ids.is_empty() {
            return Ok(());
        }
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let mut search = read(&transaction)?.unwrap_or(LibrarySearchRecord {
                    changed: BTreeSet::new(),
                    changed_at: String::new(),
                    started_at: None,
                });
                search.changed.extend(changed);
                search.changed_at = date::timestamp(date::now_seconds());
                write(&transaction, &search)?;
                for title_id in title_ids {
                    transaction.execute(
                        "INSERT OR IGNORE INTO library_search_title (title_id, body)
                         VALUES (?1, '{}')",
                        [title_id],
                    )?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(())
    }

    /// Searches `title_ids`, which a save judges anew, and judges the running Downloads under
    /// `profile_ids` again: what the person switched on in its Preview. A search offered for
    /// those Titles before is made with it.
    pub async fn search_tuned(
        &self,
        title_ids: Vec<TitleId>,
        profile_ids: BTreeSet<ProfileId>,
        by: &str,
    ) -> Result<(), OperationError> {
        self.recheck_downloads(profile_ids).await?;
        let searched = title_ids.clone();
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                for title_id in searched {
                    transaction.execute(
                        "DELETE FROM library_search_title WHERE title_id = ?1",
                        [title_id],
                    )?;
                }
                if titles(&transaction)?.is_empty() {
                    forget(&transaction)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.queue_searches(title_ids, by).await?;
        self.tasks_changed();
        Ok(())
    }

    /// Refuses a change of the values it judges by while it searches or waits for Apply.
    pub async fn library_search_lets_tune(&self) -> Result<(), OperationError> {
        if self.inner.store.call(|c| active(c)).await? {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                "the library is searched by these values: apply or cancel that search first",
            ));
        }
        Ok(())
    }

    async fn start_library_search(&self, by: String) -> Result<u32, OperationError> {
        let title_ids = (self.inner.store)
            .call(|c| {
                let transaction = c.transaction()?;
                let Some(mut search) = read(&transaction)? else {
                    return Err(conflict("no saved value changed: nothing to search for"));
                };
                if search.started_at.is_some() {
                    return Err(conflict("the library is searched already"));
                }
                search.started_at = Some(date::timestamp(date::now_seconds()));
                write(&transaction, &search)?;
                transaction.execute("UPDATE library_search_title SET body = '{}'", [])?;
                let titles = titles(&transaction)?;
                transaction.commit()?;
                Ok(titles
                    .into_iter()
                    .map(|(title, _)| title.id)
                    .collect::<Vec<_>>())
            })
            .await?;
        let queued = title_ids.len();
        let tasks = (title_ids.into_iter())
            .map(|title_id| {
                let change = TaskChange {
                    kind: TITLE_PREVIEW.into(),
                    title_id: Some(title_id),
                    fields: Map::new(),
                };
                TaskRecord::new(change, &by)
            })
            .collect();
        self.queue_tasks(tasks).await?;
        self.tasks_changed();
        Ok(u32::try_from(queued).unwrap_or(u32::MAX))
    }

    /// Drops the searches not made; what was found stays kept 12 hours, and the search offered.
    async fn cancel_library_search(&self) -> Result<(), OperationError> {
        let kinds = self.kinds();
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let Some(mut search) = read(&transaction)?.filter(|s| s.started_at.is_some())
                else {
                    return Err(conflict("the library is not searched now"));
                };
                search.started_at = None;
                write(&transaction, &search)?;
                transaction.execute("UPDATE library_search_title SET body = '{}'", [])?;
                task::cancel_kind(&transaction, &kinds, TITLE_PREVIEW)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(())
    }

    async fn dismiss_library_search(&self) -> Result<(), OperationError> {
        (self.inner.store)
            .call(|c| {
                let transaction = c.transaction()?;
                if active(&transaction)? {
                    return Err(conflict("the library is searched now: cancel that instead"));
                }
                forget(&transaction)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(())
    }

    /// Starts a Job for each season, film or episode something better was found for, on the
    /// answers it was found in, asking no Tracker. Titles not searched yet are left to the Feed,
    /// and so is one whose answers are past 12 hours.
    async fn apply_library_search(&self) -> Result<Vec<Job>, OperationError> {
        let profiles = self.inner.plugins.profiles.clone();
        let (now, kinds) = (self.now(), self.kinds());
        let indexers = self.inner.plugins.indexers.clone();
        let started = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                if !active(&transaction)? {
                    return Err(conflict("the library is not searched now"));
                }
                let mut started = Vec::new();
                for (title, searched) in titles(&transaction)? {
                    let groups: BTreeSet<Vec<PartId>> = searched
                        .found
                        .into_iter()
                        .map(|found| found.group)
                        .collect();
                    if groups.is_empty() {
                        continue;
                    }
                    let open: HashSet<PartId> = (search_now(&transaction, &profiles, &title)?
                        .into_iter())
                    .flatten()
                    .collect();
                    let used = crate::plugins::searched_trackers(indexers.as_ref(), &title);
                    let subject = stored(&transaction, &title.id, None)?;
                    let searches = last_search::of_title(&transaction, &title.id)?;
                    for mut group in groups {
                        let parts = subject.of(&group);
                        let answer = last_search::fresh_for(&searches, &parts, &used, now);
                        group.retain(|id| open.contains(id));
                        // An empty offer would ask the Trackers.
                        let Some(answer) = answer.filter(|a| !a.releases.is_empty()) else {
                            continue;
                        };
                        let offered = &answer.releases;
                        let jobs = job::start_found(&transaction, &title.id, group, offered)?;
                        started.extend(jobs);
                    }
                }
                forget(&transaction)?;
                task::cancel_kind(&transaction, &kinds, TITLE_PREVIEW)?;
                transaction.commit()?;
                Ok(started)
            })
            .await?;
        self.tasks_changed();
        self.started(started.iter().map(|job| &job.id));
        Ok(started)
    }

    async fn library_search(&self, rows: bool) -> Result<LibrarySearchOutput, OperationError> {
        let kinds = self.kinds();
        let read = move |c: &mut Connection| {
            let Some(search) = read(c)? else {
                return Ok(None);
            };
            let queued = task::waiting_of_kind(c, &kinds, TITLE_PREVIEW)?;
            Ok(Some((search, titles(c)?, queued)))
        };
        let Some((search, titles, queued)) = self.inner.store.call(read).await? else {
            return Ok(LibrarySearchOutput::default());
        };
        let mut output = LibrarySearchOutput {
            state: LibrarySearchState::Offered,
            changed: search.changed.into_iter().collect(),
            changed_at: Some(search.changed_at),
            titles: u32::try_from(titles.len()).unwrap_or(u32::MAX),
            started_at: search.started_at,
            ..LibrarySearchOutput::default()
        };
        if output.started_at.is_none() {
            return Ok(output);
        }
        let now = self.now();
        for (title, mut searched) in titles {
            if !searched.found.is_empty() && now - searched.answered_at >= last_search::FRESH_FOR {
                searched.found.clear();
                searched.not_searched = Some(TOO_OLD.to_owned());
                searched.failed.clear();
            }
            let waits = !searched.done && queued.contains_key(&title.id);
            if waits {
                continue;
            }
            output.searched += 1;
            let reason = if searched.done {
                searched.not_searched
            } else {
                Some(NOT_ENDED.to_owned())
            };
            if let Some(reason) = reason.filter(|_| rows) {
                output.not_searched.push(TitleNotSearched {
                    title_id: title.id.clone(),
                    title: name_and_year(&title.name, title.year),
                    reason,
                    terms: searched.failed,
                });
            }
            let any = |held: bool| searched.found.iter().any(|one| one.held.is_some() == held);
            output.replacements += u32::from(any(true));
            output.added += u32::from(any(false));
            for found in searched.found {
                output.bytes += found.release.bytes.unwrap_or(0);
                if rows {
                    output.found.push(FoundRelease {
                        title_id: title.id.clone(),
                        title: name_and_year(&title.name, title.year),
                        parts: found.parts,
                        reason: found.reason,
                        held: found.held,
                        release: found.release,
                    });
                }
            }
        }
        if output.searched == output.titles {
            output.state = LibrarySearchState::Searched;
            return Ok(output);
        }
        output.state = LibrarySearchState::Searching;
        let waits: Option<Vec<&TaskRecord>> = (queued.values())
            .map(|task| task.waits.is_some().then_some(task))
            .collect();
        if let Some(waiting) = waits {
            output.waits_for = (waiting.iter())
                .flat_map(|task| &task.owed)
                .flat_map(|owed| &owed.trackers)
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            output.waits = (waiting.iter())
                .filter_map(|task| task.waits.clone())
                .min_by(|a, b| a.until.cmp(&b.until));
        }
        Ok(output)
    }

    /// Runs a `title.preview` Task: asks each Tracker with no answer under 12 hours old, then
    /// judges as a Job would and keeps what is better. While a Tracker's limits hold its
    /// search back, the Task waits, to ask that one alone.
    async fn preview_title(
        &self,
        task_id: &TaskId,
        title_id: &TitleId,
    ) -> Result<(), OperationError> {
        if !self.inner.store.call(|c| active(c)).await? {
            return Ok(());
        }
        if let Some(why) = (self.not_searched(title_id).await?).filter(|why| !why.waits()) {
            let reason = why.words().to_owned();
            let searched = TitleSearched {
                not_searched: Some(reason),
                ..TitleSearched::default()
            };
            return self.previewed(title_id, searched).await;
        }
        let Reading {
            subject,
            groups,
            searches,
        } = self.read_for_preview(title_id).await?;
        let used = self.searched_trackers(&subject.title);
        let mut failed = BTreeSet::new();
        let mut steps = Vec::new();
        let mut owed = Vec::new();
        let mut first: Option<SearchWait> = None;
        for group in &groups {
            let parts = subject.of(group);
            let answer = last_search::fresh_for(&searches, &parts, &used, self.now());
            let ask: Vec<IndexerId> = (used.iter())
                .filter(|id| !answer.is_some_and(|answer| answer.answered.contains(*id)))
                .cloned()
                .collect();
            if ask.is_empty() {
                continue;
            }
            let gathered = self
                .gather(
                    &subject.title,
                    &parts,
                    (&subject.parts, Some(&subject.inputs.orders)),
                    (&[], None),
                    &mut steps,
                    date::now_seconds(),
                    Asker::Preview(&ask),
                )
                .await;
            failed.extend(
                (gathered.found.into_iter().filter_map(Result::err))
                    .filter(|id| !gathered.held.contains_key(id)),
            );
            let Some(wait) = gathered
                .held
                .values()
                .min_by_key(|wait| wait.until)
                .copied()
            else {
                continue;
            };
            if first.is_none_or(|first| wait.until < first.until) {
                first = Some(wait);
            }
            owed.push(OwedSearch {
                part_ids: group.clone(),
                trackers: gathered.held.into_keys().collect(),
                job_id: None,
                followed_only: false,
                missing_only: false,
                since: date::now_seconds(),
            });
        }
        let waits = first.is_some();
        let id = task_id.clone();
        let waits = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let waits = waits && active(&transaction)?;
                task::set_owed(&transaction, &id, owed, first.filter(|_| waits))?;
                transaction.commit()?;
                Ok(waits)
            })
            .await?;
        if waits {
            return Ok(());
        }
        let (mut searched, unanswered) = self.found_better(title_id, used).await?;
        searched.not_searched = unanswered.then(|| {
            let names: Vec<&str> = failed.iter().map(IndexerId::as_str).collect();
            format!("{} did not answer", names.join(", "))
        });
        if unanswered {
            searched.failed = asked_terms(&steps);
            (searched.failed)
                .retain(|one| one.failed.is_some() && failed.contains(&one.indexer_id));
        }
        self.previewed(title_id, searched).await
    }

    async fn read_for_preview(&self, title_id: &TitleId) -> Result<Reading, OperationError> {
        let profiles = self.inner.plugins.profiles.clone();
        let id = title_id.clone();
        Ok((self.inner.store)
            .call(move |c| {
                let subject = stored(c, &id, None)?;
                Ok(Reading {
                    groups: search_now(c, &profiles, &subject.title)?,
                    searches: last_search::of_title(c, &id)?,
                    subject,
                })
            })
            .await?)
    }

    /// What the Title's fresh answers hold better than its files, and whether some of its
    /// searches got no answer at all.
    async fn found_better(
        &self,
        title_id: &TitleId,
        used: BTreeSet<IndexerId>,
    ) -> Result<(TitleSearched, bool), OperationError> {
        let reading = self.read_for_preview(title_id).await?;
        let title = &reading.subject.title;
        let profile_id = self.profile_of(title, None).await?;
        let profile = self.inner.plugins.profiles.compiled(&profile_id)?;
        let by = self.ranked_by(title);
        let now = self.now();
        // Parses and judges every Release: CPU work.
        let judging = tokio::task::spawn_blocking(move || {
            let Reading {
                subject,
                groups,
                searches,
            } = reading;
            let (mut picked, mut unanswered, mut answered_at) = (Vec::new(), false, now);
            for group in groups {
                let parts = subject.of(&group);
                let Some(answer) = last_search::fresh_for(&searches, &parts, &used, now) else {
                    unanswered = true;
                    continue;
                };
                answered_at = answered_at.min(answer.at);
                for pick in picks(&subject, &profile, &by, &group, answer.releases.clone()) {
                    picked.push((group.clone(), pick));
                }
            }
            (subject, profile, by, picked, unanswered, answered_at)
        });
        let (subject, profile, by, picked, unanswered, answered_at) = judging
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        let read = move |c: &mut Connection| {
            let mut found = Vec::new();
            for (group, pick) in picked {
                let against =
                    (pick.compared.iter().find(|one| one.better)).or_else(|| pick.compared.first());
                let mut held =
                    held_row(c, &subject.title, &pick.held, (&profile, &by))?.map(|(row, _)| row);
                // The score it was held against, as Decide read it.
                if let (Some(row), Some(score)) = (
                    &mut held,
                    against.and_then(|against| against.held.score.clone()),
                ) {
                    row.score = score;
                }
                found.push(Found {
                    group,
                    parts: parts_label(&subject, &pick.held),
                    reason: against.map(|against| against.reason.clone()),
                    held,
                    release: ranked_row(&pick, &profile, &subject, true, false),
                });
            }
            Ok(found)
        };
        let searched = TitleSearched {
            found: self.inner.store.call(read).await?,
            answered_at,
            ..TitleSearched::default()
        };
        Ok((searched, unanswered))
    }

    /// Keeps the Title's result, unless the search was canceled or applied meanwhile.
    async fn previewed(
        &self,
        title_id: &TitleId,
        mut searched: TitleSearched,
    ) -> Result<(), OperationError> {
        let id = title_id.clone();
        searched.done = true;
        Ok((self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                if active(&transaction)? {
                    transaction.execute(
                        "UPDATE library_search_title SET body = ?2 WHERE title_id = ?1",
                        (&id, record::encode(&searched)?),
                    )?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await?)
    }
}

/// Searches one Title for the search of the Library, and starts no Job.
pub(crate) struct TitlePreviewTask;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LibrarySearchChange {
    title_id: TitleId,
}

impl TaskHandler for TitlePreviewTask {
    fn kind(&self) -> &'static str {
        TITLE_PREVIEW
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<LibrarySearchChange>(generator, self.kind())
    }

    fn bulk(&self) -> bool {
        true
    }

    fn searches(&self) -> bool {
        true
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let searching: LibrarySearchChange = change_of(&task.change)?;
            let paced = || engine.inner.tracker_lines.paced(&searching.title_id);
            let search = async {
                (engine.preview_title(&task.id, &searching.title_id).await)
                    .map(|()| None)
                    .map_err(|error| error.message)
            };
            within_paced(SEARCH_QUIT_AFTER, SEARCH_QUIT, paced, search).await
        })
    }
}

pub struct LibrarySearchGet {
    pub(crate) engine: Engine,
}

impl Operation for LibrarySearchGet {
    const NAME: &'static str = "library_search_get";
    const DESCRIPTION: &'static str = "The library search a tuning save offers, and what it found.";
    const READ_ONLY: bool = true;
    type Input = LibrarySearchGetInput;
    type Output = LibrarySearchOutput;

    async fn call(
        &self,
        _: CallContext,
        input: LibrarySearchGetInput,
    ) -> Result<LibrarySearchOutput, OperationError> {
        self.engine.library_search(input.rows).await
    }
}

pub struct LibrarySearchOp {
    pub(crate) engine: Engine,
}

impl Operation for LibrarySearchOp {
    const NAME: &'static str = "library_search";
    const DESCRIPTION: &'static str = "Search for better files after a tuning save, download what \
        library_search_get lists (a person only), or stop.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = LibrarySearchInput;
    type Output = LibrarySearchDone;

    async fn call(
        &self,
        context: CallContext,
        input: LibrarySearchInput,
    ) -> Result<LibrarySearchDone, OperationError> {
        let engine = &self.engine;
        let started = match input.action {
            LibrarySearchAction::Start => {
                (engine.start_library_search(context.caller.to_string())).await?
            }
            LibrarySearchAction::Apply => {
                if matches!(context.caller, Caller::Token { .. }) {
                    return Err(OperationError::new(
                        ErrorKind::Forbidden,
                        "an agent does not apply a library search",
                    )
                    .with_hint("a person presses Apply on the library search page"));
                }
                let jobs = engine.apply_library_search().await?;
                u32::try_from(jobs.len()).unwrap_or(u32::MAX)
            }
            LibrarySearchAction::Cancel => {
                engine.cancel_library_search().await?;
                0
            }
            LibrarySearchAction::Dismiss => {
                engine.dismiss_library_search().await?;
                0
            }
        };
        Ok(LibrarySearchDone { started })
    }
}
