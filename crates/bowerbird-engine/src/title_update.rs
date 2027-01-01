//! `title_update`: everything a person changed on a Title's page, saved in one call. The match goes
//! first, since it replaces the Title's Tags and Parts, and one search goes last. Its plan runs
//! the same writes and rolls them back, so it answers what a save does. Why:
//! docs/architecture/engine.md.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bowerbird_core::id::{JobId, MediaPathId, PartId, ProfileId, TitleId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::want::Seeks;
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, LoggedEvent, NotSearched, Nudge, Operation,
    OperationError, Part, PartState, Scope, SeasonChange, Tag, TagOrigin, Title, TokenScope, date,
};
use bowerbird_library::guard::Cleared;
use bowerbird_library::media_file;
use bowerbird_library::media_path_choice::suggested;
use bowerbird_metadata::Matched;
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::{self, TitleChange};
use bowerbird_wants::{cleanup, tag};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{
    ClearedFiles, Engine, JudgedTitle, Owes, TAKEN_BACK, asks_held, delete_not_wanted, downloading_under, holds_nothing_asked, judge_titles, let_go, parts_to_clear, search_asked_now, search_held, search_now, stops_now,
};
use crate::job::{self, Job};
use crate::moving::{MoveMethod, MoveRefused, TitleMoveOutput};
use crate::pick::{ChosenPick, refuse_marked};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleUpdateInput {
    pub title_id: TitleId,
    /// Say what saving would do, change nothing. Asks no tracker.
    #[serde(default)]
    pub plan: bool,
    /// The entry to match it to, by one id from metadata_search or match_attempt_list. Its files
    /// stay on the parts of the same season and number.
    #[serde(default, deserialize_with = "ExternalIds::asked_if_any")]
    pub match_ids: Option<ExternalIds>,
    /// They stay through every refresh, and can change which media path new files go to.
    /// Refused over 40 characters.
    #[serde(default)]
    pub tags_added: Vec<Tag>,
    /// No automation brings them back.
    #[serde(default)]
    pub tags_removed: Vec<Tag>,
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// True: only file.replace replaces a held file, and no scan changes the profile; missing
    /// parts are still fetched. False searches for better files, and an import then leaves it as
    /// set.
    #[serde(default)]
    pub locked: Option<bool>,
    /// A film's want: on or off.
    #[serde(default)]
    pub wanted: Option<bool>,
    /// Seasons to want whole; those named in no list stay as they are.
    #[serde(default)]
    pub seasons_wanted: BTreeSet<u32>,
    /// Seasons to want no more. Their files stay. One still airing stops new episodes too.
    #[serde(default)]
    pub seasons_unwanted: BTreeSet<u32>,
    /// Of the seasons not wanted once saved: delete their files.
    #[serde(default)]
    pub seasons_deleted: BTreeSet<u32>,
    /// Whether seasons announced later are wanted.
    #[serde(default)]
    pub new_episodes: Option<bool>,
    /// Keep the film or show marked for cleanup: its marks end, no automation marks it again, and
    /// it is wanted, a show by the seasons that have files. For good: false is refused.
    #[serde(default)]
    pub keep: Option<bool>,
    /// Seasons marked for cleanup to keep: each is wanted, and never marked again.
    #[serde(default)]
    pub seasons_kept: BTreeSet<u32>,
    /// Move its files there. With none, its next file goes there.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Releases to take, as title_set_pick does: one each for different episodes.
    #[serde(default)]
    pub release_names: Vec<String>,
}

impl TitleUpdateInput {
    fn check(&self) -> Result<(), OperationError> {
        let invalid = |message: &str| Err(OperationError::new(ErrorKind::InvalidInput, message));
        Tag::check_added(&self.tags_added)?;
        if self.keep == Some(false) {
            return invalid("keep: false is not supported: Keep stays for good");
        }
        if self.match_ids.as_ref().is_some_and(ExternalIds::is_empty) {
            return invalid("match_ids: give tmdb_id, tvdb_id or imdb_id");
        }
        if self.match_ids.is_some() && !self.release_names.is_empty() {
            return invalid("release_names were listed for the old match: save the match first");
        }
        if self
            .tags_added
            .iter()
            .any(|tag| self.tags_removed.contains(tag))
        {
            return invalid("a tag is in both tags_added and tags_removed");
        }
        if !self.seasons_wanted.is_disjoint(&self.seasons_unwanted) {
            return invalid("a season is in both seasons_wanted and seasons_unwanted");
        }
        Ok(())
    }

    fn asks(&self) -> bool {
        self.searches() || self.new_episodes == Some(true) || !self.release_names.is_empty()
    }

    fn searches(&self) -> bool {
        !self.seasons_wanted.is_empty() || self.wanted == Some(true)
    }

    /// The seasons turned on; none for a film.
    fn turned_on(&self) -> Option<&BTreeSet<u32>> {
        (!self.seasons_wanted.is_empty()).then_some(&self.seasons_wanted)
    }

    fn seasons(&self) -> Option<SeasonChange> {
        let change = SeasonChange {
            wanted: self.seasons_wanted.clone(),
            unwanted: self.seasons_unwanted.clone(),
            new_episodes: self.new_episodes,
        };
        (change != SeasonChange::default()).then_some(change)
    }
}

bowerbird_core::text_enum! {
    /// Which change of a save a refusal is about.
    pub enum SavePart ("save part") {
        Match = "match",
        Tags = "tags",
        Wanted = "wanted",
        Delete = "delete",
        Keep = "keep",
        Profile = "profile",
        Locked = "locked",
        Move = "move",
        Release = "release",
    }
}

/// Move to's constants where one fits, else the error's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum SaveRefused {
    File(MoveRefused),
    Error(ErrorKind),
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SaveRefusal {
    pub part: SavePart,
    pub cause: SaveRefused,
    /// The values behind it, or `cause` again when it says all.
    pub reason: String,
}

impl SaveRefusal {
    fn file(part: SavePart, cause: MoveRefused, reason: String) -> Self {
        Self {
            part,
            cause: SaveRefused::File(cause),
            reason: match (part, cause) {
                _ if !reason.is_empty() => reason,
                (SavePart::Delete, MoveRefused::Shadow) => "Shadow deletes no files".to_owned(),
                (_, MoveRefused::Shadow) => "Shadow moves no files".to_owned(),
                _ => cause.to_string(),
            },
        }
    }

    fn of(part: SavePart, error: OperationError) -> Self {
        Self {
            part,
            cause: SaveRefused::Error(error.kind),
            reason: error.message,
        }
    }

    fn words(&self) -> String {
        format!("{}: {}", self.part, self.reason)
    }
}

/// What is searched for: the seasons, or a film.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SaveSearch {
    /// Empty for a film.
    pub seasons: Vec<u32>,
    /// The trackers it waits for first; null when it starts at once.
    pub waits: Option<NotSearched>,
}

/// What the title looks for once saved.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SaveLooks {
    /// Films or episodes missing.
    pub missing: u32,
    /// Held ones it takes a better file for.
    pub better: u32,
    /// The seasons those are of; empty for a film.
    pub better_seasons: Vec<u32>,
    /// What it takes for those: `better` where they differ; null with none.
    pub seeks: Option<Seeks>,
    /// Why nothing would search or take a release for them; null while something may.
    pub not_searched: Option<NotSearched>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SaveMove {
    pub from: MediaPathId,
    pub to: MediaPathId,
    /// The title's folder before and after, absolute.
    pub from_folder: PathBuf,
    pub to_folder: PathBuf,
    pub files: u32,
    pub bytes: u64,
    pub method: MoveMethod,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SeasonDeletion {
    pub season: u32,
    /// The folder that holds its files, absolute.
    pub folder: PathBuf,
    pub files: u32,
    pub bytes: u64,
}

/// A download that stops and leaves the client with its data.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CanceledDownload {
    pub job_id: JobId,
    pub release_name: Option<String>,
    pub seasons: Vec<u32>,
    /// To tell the person first: its tracker likely counts this a hit and run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_and_run: Option<String>,
}

/// Only what the save does: a part that does nothing is null or empty.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleUpdateOutput {
    /// As saved, or for a plan as it would be. A new match can join it into the title that is
    /// that entry already: `id` is then that one's.
    pub title: Title,
    /// Null when nothing is searched for.
    pub search: Option<SaveSearch>,
    /// A plan's; null once saved, when `title_read` says it.
    pub looks: Option<SaveLooks>,
    #[serde(rename = "move")]
    pub moves: Option<SaveMove>,
    pub deleted: Vec<SeasonDeletion>,
    /// Files of `seasons_deleted` that stay, each with why.
    pub kept: Vec<String>,
    pub canceled: Vec<CanceledDownload>,
    /// Running downloads the new profile rules out. Each goes on until another release that
    /// fits is found, then leaves the client with its data.
    pub ruled_out: Vec<CanceledDownload>,
    /// The releases taken.
    pub release_names: Vec<String>,
    /// Whether new episodes are wanted once saved; null when that stays.
    pub new_episodes: Option<bool>,
    /// A plan's: any one refuses the whole save.
    pub refused: Vec<SaveRefusal>,
    /// Another media path whose tags it has once saved: a move to offer. Null when the save changes no tag or moves it.
    pub suggested_media_path_id: Option<MediaPathId>,
    /// False for a plan.
    pub applied: bool,
    /// The jobs started; empty for a plan.
    pub jobs: Vec<Job>,
    /// Once saved: why what it asked for was not searched.
    pub not_searched: Option<NotSearched>,
    /// What changed, in words; null for a plan, and when nothing did.
    pub change: Option<String>,
}

pub struct TitleUpdate {
    pub(crate) engine: Engine,
}

impl Operation for TitleUpdate {
    const NAME: &'static str = "title_update";
    const DESCRIPTION: &'static str = "Change one title, one thing or several at once, and \
        search once: its match, tags, profile, Locked, wanted seasons, new episodes, Keep, media \
        path, picked releases, and files of seasons no longer wanted to delete. What is left out \
        stays. A new profile or match searches every season, a season turned on only that \
        season, unlocking for better files; tags, locking and a move search nothing. One refused \
        part refuses the whole save.";
    type Input = TitleUpdateInput;
    type Output = TitleUpdateOutput;

    /// As `title_delete` and `title_move` do.
    async fn also_needs(
        &self,
        input: &TitleUpdateInput,
    ) -> Result<Vec<TokenScope>, OperationError> {
        let deletes = (!input.seasons_deleted.is_empty()).then_some(TokenScope::Delete);
        let moves = input.media_path_id.as_ref().map(|_| TokenScope::Manage);
        Ok(deletes.into_iter().chain(moves).collect())
    }

    async fn call(
        &self,
        context: CallContext,
        input: TitleUpdateInput,
    ) -> Result<TitleUpdateOutput, OperationError> {
        self.engine.save_title(input, &context.caller).await
    }
}

/// What the store's part of a save did, in its transaction.
#[derive(Default)]
struct Written {
    said: Vec<String>,
    logged: Vec<LoggedEvent>,
    /// It took another match.
    matched: bool,
    /// Something it kept is wanted again.
    kept_anew: bool,
    /// What to delete once the save is committed, each file with its path.
    to_delete: Option<(Title, Vec<Cleared>, Vec<PathBuf>)>,
    deleted: Vec<SeasonDeletion>,
    kept: Vec<String>,
    refused: Vec<SaveRefusal>,
}

/// What [`Engine::write_save`] needs beside the store.
#[derive(Clone)]
struct Writing {
    engine: Engine,
    matched: Option<Matched>,
    today: String,
    by: String,
}

impl Engine {
    pub(crate) async fn save_title(
        &self,
        input: TitleUpdateInput,
        caller: &Caller,
    ) -> Result<TitleUpdateOutput, OperationError> {
        input.check()?;
        let mut refused = Vec::new();
        let matched = match self.entry_of(&input).await {
            Ok(matched) => matched,
            Err(error) => {
                refused.push(SaveRefusal::of(SavePart::Match, error));
                None
            }
        };
        if let Some(profile_id) = &input.profile_id
            && let Err(error) =
                bowerbird_wants::check_profile(&self.inner.plugins.profiles, profile_id)
        {
            refused.push(SaveRefusal::of(SavePart::Profile, error));
        }
        let writing = Writing {
            engine: self.clone(),
            matched,
            today: date::today(),
            by: caller.to_string(),
        };
        let input = std::sync::Arc::new(input);
        let mut planned = self.plan_save(&input, &writing, refused).await?;
        planned
            .canceled
            .extend(self.stopped_by_picks(&input).await?);
        let canceled = &planned.canceled;
        (planned.ruled_out).retain(|one| canceled.iter().all(|other| other.job_id != one.job_id));
        if input.plan {
            return Ok(planned);
        }
        if !planned.refused.is_empty() {
            let words: Vec<String> = planned.refused.iter().map(SaveRefusal::words).collect();
            return Err(OperationError::new(ErrorKind::Conflict, words.join("; "))
                .with_hint("nothing was saved: call with plan: true for each refusal"));
        }
        let picks = self.choose_picks(&input, caller).await?;
        if !input.seasons_deleted.is_empty() {
            self.find_moved(&input.title_id, true).await?;
        }
        let (title_id, written) = self.write_save(&input, &writing).await?;
        let mut said = written.said;
        if let Some(to) = &input.media_path_id {
            // Queued before anything is fetched, so no placement stands in its way.
            let _queuing = self.queuing([title_id.clone()]).await;
            let plan = self.plan_move(&title_id, Some(to.clone())).await?;
            let output = self.apply_move(plan, None, &writing.by).await?;
            said.push(match output.folder {
                Some(_) => format!("moving to {to}"),
                None => format!("media path {to}"),
            });
            planned.moves = self.save_move(&output, &BTreeSet::new());
        }
        let (mut jobs, mut not_searched) = (Vec::new(), None);
        // Before the Profile, whose search then leaves the picked Parts to it.
        for pick in picks {
            let (job, _) = self.take_pick(title_id.clone(), pick, caller).await?;
            said.extend(job.release_name.iter().map(|name| format!("taking {name}")));
            jobs.push(job);
        }
        if input.profile_id.is_some() || input.locked.is_some() {
            let change = TitleChange {
                profile_id: input.profile_id.clone(),
                locked: input.locked,
            };
            let changed = self
                .set_title(title_id.clone(), change, writing.by.clone())
                .await?
                .1;
            said.extend(changed.change);
            jobs.extend(changed.jobs);
            not_searched = changed.not_searched;
        }
        let matched = written.matched;
        if matched || written.kept_anew || input.searches() {
            match self.not_searched(&title_id).await? {
                Some(why) => {
                    if input.searches() {
                        let owes = Owes::Held(input.turned_on().cloned());
                        self.owe(&title_id, why, owes).await?;
                    }
                    not_searched = Some(why);
                }
                None => jobs.extend(self.search_saved(&title_id, matched, &input).await?),
            }
        }
        let id = title_id.clone();
        let title = self.inner.store.call(move |c| want::title(c, &id)).await?;
        if planned.moves.is_some() || matched {
            self.inner.bus.nudge(Nudge::Title { title_id });
        }
        Ok(TitleUpdateOutput {
            title,
            deleted: written.deleted,
            kept: written.kept,
            looks: None,
            applied: true,
            jobs,
            not_searched,
            change: (!said.is_empty()).then(|| said.join(" · ")),
            ..planned
        })
    }

    /// The Releases `release_names` names, each for Parts of its own. Their lists were just
    /// shown, so no Tracker is asked again unless one aged out.
    async fn choose_picks(
        &self,
        input: &TitleUpdateInput,
        caller: &Caller,
    ) -> Result<Vec<ChosenPick>, OperationError> {
        let mut picks: Vec<ChosenPick> = Vec::new();
        for name in &input.release_names {
            let pick = (self.choose_pick(&input.title_id, name.clone(), caller)).await?;
            let shares = |other: &&ChosenPick| {
                (other.picked.iter()).any(|part| pick.picked.iter().any(|one| one.id == part.id))
            };
            if let Some(other) = picks.iter().find(shares) {
                let words = format!("{name} and {} hold the same episode", other.release.name);
                return Err(OperationError::new(ErrorKind::Conflict, words));
            }
            picks.push(pick);
        }
        Ok(picks)
    }

    /// The running Downloads the Releases taken stop. One that cannot be taken is refused at
    /// the save.
    async fn stopped_by_picks(
        &self,
        input: &TitleUpdateInput,
    ) -> Result<Vec<CanceledDownload>, StoreError> {
        let mut canceled = Vec::new();
        for name in &input.release_names {
            let Ok(Some((stopped, parts))) = self.stopped_by_pick(&input.title_id, name).await
            else {
                continue;
            };
            let (lines, job_id) = (self.hit_and_runs(), stopped.job_id.clone());
            let hit_and_run = (self.inner.store)
                .call(move |c| lines.of(c, &job_id))
                .await?;
            canceled.push(CanceledDownload {
                job_id: stopped.job_id,
                release_name: Some(stopped.release_name),
                seasons: seasons_of(&parts, |_| true),
                hit_and_run,
            });
        }
        Ok(canceled)
    }

    /// The entry `match_ids` names, from the metadata source.
    async fn entry_of(&self, input: &TitleUpdateInput) -> Result<Option<Matched>, OperationError> {
        let Some(ids) = &input.match_ids else {
            return Ok(None);
        };
        let id = input.title_id.clone();
        let (title, places) = (self.inner.store)
            .call(move |c| {
                let unmatched = want::of_title(c, &id)?.is_some_and(|want| !want.matched);
                Ok((want::title(c, &id)?, unmatched))
            })
            .await?;
        let source = self.inner.plugins.metadata_source.as_ref();
        let metadata = source.lookup(title.kind, ids).await?;
        let store = &self.inner.store;
        let metadata = bowerbird_metadata::completed(source, store, &title.id, metadata).await?;
        if places {
            return bowerbird_metadata::with_namesakes(source, metadata)
                .await
                .map(Some);
        }
        Ok(Some(Matched {
            metadata,
            namesakes: None,
        }))
    }

    async fn write_save(
        &self,
        input: &std::sync::Arc<TitleUpdateInput>,
        writing: &Writing,
    ) -> Result<(TitleId, Written), OperationError> {
        let (input, writing) = (input.clone(), writing.clone());
        let files = self.inner.files.clone();
        let (title_id, mut written) = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let (title_id, mut written) = write(&transaction, &input, &writing)?;
                // It changed since the plan: rolled back whole.
                if !written.refused.is_empty() {
                    let words: Vec<String> =
                        written.refused.iter().map(SaveRefusal::words).collect();
                    return Err(StoreError::Conflict(words.join("; ")));
                }
                let Some((title, cleared, named)) = written.to_delete.take() else {
                    transaction.commit()?;
                    return Ok((title_id, written));
                };
                let (went, stayed) =
                    delete_not_wanted(&files, transaction, cleared, named, TAKEN_BACK)?;
                written.kept.extend(stayed);
                match went.len() {
                    0 => {}
                    1 => written.said.push("1 file deleted".to_owned()),
                    n => written.said.push(format!("{n} files deleted")),
                }
                let event = Event::SeasonDeleted {
                    by: writing.by,
                    title,
                    seasons: input.seasons_deleted.iter().copied().collect(),
                    files: went,
                    kept: written.kept.clone(),
                };
                written.logged.push(event_log::append(c, &event)?);
                Ok((title_id, written))
            })
            .await?;
        for event in std::mem::take(&mut written.logged) {
            self.inner.bus.publish(event);
        }
        Ok((title_id, written))
    }

    /// The writes of a save, rolled back, and what they would start and stop.
    async fn plan_save(
        &self,
        input: &std::sync::Arc<TitleUpdateInput>,
        writing: &Writing,
        mut refused: Vec<SaveRefusal>,
    ) -> Result<TitleUpdateOutput, OperationError> {
        let unsearched = self
            .not_searched(&input.title_id)
            .await?
            // A match saved with it lifts this one.
            .filter(|why| !(input.match_ids.is_some() && *why == NotSearched::NotMatched));
        let profiles = self.inner.plugins.profiles.clone();
        let (asked, saving) = (input.clone(), writing.clone());
        let hit_and_runs = self.hit_and_runs();
        let (mut planned, downloading) = (self.inner.store)
            .call(move |c| {
                // Dropping the transaction rolls it back.
                let transaction = c.transaction()?;
                let running = running_of(&transaction, &asked.title_id)?;
                let before = want::title(&transaction, &asked.title_id)?.profile_id;
                let followed = follows(&transaction, &asked.title_id)?;
                let (title_id, mut written) = write(&transaction, &asked, &saving)?;
                let changes = if asked.profile_id.is_some() {
                    SavePart::Profile
                } else {
                    SavePart::Locked
                };
                let wider = part(&transaction, &mut written, changes, |c| {
                    let wider = set_profile(c, &asked, &title_id)?;
                    if asked.locked == Some(true) {
                        let unplaceable_of = saving.engine.unplaceable_of();
                        want::refuse_to_stop_moving(c, &unplaceable_of, &title_id)?;
                    }
                    Ok(wider)
                })?
                .unwrap_or(Wider::No);
                let title = want::title(&transaction, &title_id)?;
                let parts = want::parts(&transaction, &title_id)?;
                let mut canceled = Vec::new();
                for job in running {
                    if stops_now(&transaction, &job)? {
                        canceled.push(CanceledDownload {
                            hit_and_run: hit_and_runs.of(&transaction, &job.id)?,
                            seasons: seasons_of(&parts, |part| job.part_ids.contains(&part.id)),
                            job_id: job.id,
                            release_name: job.release_name,
                        });
                    }
                }
                let barred = unsearched.filter(|why| !why.waits());
                let groups = if barred.is_some() {
                    Vec::new()
                } else if wider == Wider::Whole {
                    search_now(&transaction, &profiles, &title)?
                } else {
                    let mut groups = Vec::new();
                    if written.matched || written.kept_anew || asked.searches() {
                        groups = search_asked_now(&transaction, &title, written.matched)?;
                        if asked.searches() && wider == Wider::No {
                            let seasons = asked.turned_on();
                            let held = search_held(&transaction, &profiles, &title, seasons)?;
                            groups.extend(held);
                        }
                        // The Release taken is what a film would be searched for.
                        if !asked.release_names.is_empty() && !title.kind.is_show() {
                            groups.clear();
                        }
                    }
                    if wider == Wider::Better {
                        groups.extend(search_held(&transaction, &profiles, &title, None)?);
                    }
                    groups
                };
                let looks = looks(&transaction, &profiles, &title, &groups)?;
                let search = (!groups.is_empty()).then(|| SaveSearch {
                    seasons: seasons_of(&parts, |part| {
                        groups.iter().any(|group| group.contains(&part.id))
                    }),
                    waits: unsearched,
                });
                let mut downloading = Vec::new();
                if let Some(to) = asked
                    .profile_id
                    .as_ref()
                    .filter(|to| Some(*to) != before.as_ref())
                {
                    for one in downloading_under(&transaction, to)? {
                        // One that must finish is not replaced.
                        if one.title.id == title_id
                            && hit_and_runs.of(&transaction, &one.row.job.id)?.is_none()
                        {
                            downloading.push(one);
                        }
                    }
                }
                let follows = follows(&transaction, &title_id)?;
                let retagged = !(asked.tags_added.is_empty() && asked.tags_removed.is_empty());
                let library = (saving.engine.inner.library_config.library())
                    .filter(|_| retagged && asked.media_path_id.is_none());
                let current = want::media_paths_of_title(&transaction, &title_id)?.current;
                let suggested_media_path_id =
                    library.and_then(|library| suggested(&library, &title, current.as_ref()));
                let planned = TitleUpdateOutput {
                    title,
                    search,
                    looks: Some(SaveLooks {
                        not_searched: barred,
                        ..looks
                    }),
                    moves: None,
                    deleted: written.deleted,
                    kept: written.kept,
                    canceled,
                    ruled_out: Vec::new(),
                    release_names: asked.release_names.clone(),
                    new_episodes: (follows != followed).then_some(follows),
                    refused: written.refused,
                    suggested_media_path_id,
                    applied: false,
                    jobs: Vec::new(),
                    not_searched: None,
                    change: None,
                };
                Ok((planned, downloading))
            })
            .await?;
        if let Some(to) = &input.profile_id
            && !downloading.is_empty()
        {
            let profile = self.inner.plugins.profiles.compiled(to)?;
            for one in downloading {
                if self.rules_out(profile.clone(), &one).await? {
                    let job = one.row.job;
                    planned.ruled_out.push(CanceledDownload {
                        seasons: seasons_of(&one.parts, |part| job.part_ids.contains(&part.id)),
                        job_id: job.id,
                        release_name: job.release_name,
                        hit_and_run: None,
                    });
                }
            }
        }
        if let Some(to) = &input.media_path_id {
            match self.plan_move(&input.title_id, Some(to.clone())).await {
                Ok(plan) => {
                    refused.extend(plan.output.refused.iter().map(|refusal| {
                        SaveRefusal::file(SavePart::Move, refusal.cause, refusal.reason.clone())
                    }));
                    let id = input.title_id.clone();
                    let seasons = input.seasons_deleted.clone();
                    let going = (self.inner.store)
                        .call(move |c| files_of(c, &id, &seasons))
                        .await?;
                    let going = going.into_iter().map(|(_, file)| file.path).collect();
                    planned.moves = self.save_move(&plan.output, &going);
                }
                Err(error) => refused.push(SaveRefusal::of(SavePart::Move, error)),
            }
        }
        refused.append(&mut planned.refused);
        planned.refused = refused;
        Ok(planned)
    }

    /// `output` in short, without the files `going` deletes first; none when no file is left.
    fn save_move(
        &self,
        output: &TitleMoveOutput,
        going: &BTreeSet<bowerbird_core::LibraryPath>,
    ) -> Option<SaveMove> {
        let files: Vec<_> = (output.files.iter())
            .filter(|file| !going.contains(&file.path))
            .collect();
        let (folder, from_folder) = output.folder.as_ref().zip(output.deletes_folder.clone())?;
        (!files.is_empty()).then(|| SaveMove {
            from: output.from.clone(),
            to: output.to.clone(),
            from_folder,
            to_folder: (self.media_path_dir(&output.to))
                .unwrap_or_default()
                .join(folder.as_str()),
            files: count(files.len()),
            bytes: files.iter().map(|file| file.bytes).sum(),
            method: if output.copies {
                MoveMethod::Copy
            } else {
                MoveMethod::Rename
            },
        })
    }

    /// Starts a Job for each group of missing Parts the save asked for and nothing holds yet, and
    /// of held ones of what it turned on.
    /// While the Trackers wait, the worker searches them once they take a search.
    async fn search_saved(
        &self,
        title_id: &TitleId,
        all: bool,
        input: &std::sync::Arc<TitleUpdateInput>,
    ) -> Result<Vec<Job>, OperationError> {
        let (id, input) = (title_id.clone(), input.clone());
        let profiles = self.inner.plugins.profiles.clone();
        let started = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let title = want::title(&transaction, &id)?;
                let mut groups = search_asked_now(&transaction, &title, all)?;
                if input.searches() {
                    let seasons = input.turned_on();
                    groups.extend(search_held(&transaction, &profiles, &title, seasons)?);
                }
                if !groups.is_empty() {
                    job::ask_every(&transaction, &id, None)?;
                }
                let started = job::start_in(&transaction, &id, &groups, &[], None)?;
                transaction.commit()?;
                Ok(started)
            })
            .await?;
        self.started(started.iter().map(|job| &job.id));
        Ok(started)
    }
}

/// What the Title's Want looks for, each held file judged as `title_read` judges it, and a better
/// file for each other one the save's `groups` search.
fn looks(
    connection: &Connection,
    profiles: &Profiles,
    title: &Title,
    groups: &[Vec<PartId>],
) -> Result<SaveLooks, StoreError> {
    let parts = want::shown_parts(connection, &title.id)?;
    let missing = (parts.iter())
        .filter(|part| matches!(part.state, PartState::Missing | PartState::Searching))
        .count();
    let judged = judge_titles(connection, profiles, &[title], (None, None))?;
    let mut sought: BTreeMap<PartId, Seeks> = (judged.get(&title.id).into_iter())
        .flat_map(JudgedTitle::seeks)
        .collect();
    for part in parts
        .iter()
        .filter(|part| part.state == PartState::Available)
    {
        if groups.iter().any(|group| group.contains(&part.id)) {
            sought.entry(part.id.clone()).or_insert(Seeks::Better);
        }
    }
    let mut kinds: Vec<Seeks> = sought.values().copied().collect();
    kinds.dedup();
    let seeks = match kinds[..] {
        [] => None,
        [one] => Some(one),
        _ => Some(Seeks::Better),
    };
    Ok(SaveLooks {
        missing: count(missing),
        better: count(sought.len()),
        better_seasons: seasons_of(&parts, |part| sought.contains_key(&part.id)),
        seeks,
        not_searched: None,
    })
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn seasons_of(parts: &[Part], takes: impl Fn(&Part) -> bool) -> Vec<u32> {
    let seasons: BTreeSet<u32> = (parts.iter())
        .filter(|part| takes(part))
        .filter_map(|part| part.season)
        .collect();
    seasons.into_iter().collect()
}

/// Its Jobs with a Download that are not stopping already.
fn running_of(connection: &Connection, title_id: &TitleId) -> Result<Vec<Job>, StoreError> {
    let mut running = Vec::new();
    for row in job::running(connection)? {
        if row.job.title_id == *title_id
            && row.job.client_download_id.is_some()
            && !stops_now(connection, &row.job)?
        {
            running.push(row.job);
        }
    }
    Ok(running)
}

fn follows(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(want::of_title(connection, title_id)?.is_some_and(|want| want.scope.future))
}

/// Does one part of a save; refused, it leaves nothing behind and the others are still tried.
fn part<T>(
    transaction: &Connection,
    written: &mut Written,
    part: SavePart,
    work: impl FnOnce(&Connection) -> Result<T, StoreError>,
) -> Result<Option<T>, StoreError> {
    transaction.execute_batch("SAVEPOINT save_part")?;
    match work(transaction) {
        Ok(done) => {
            transaction.execute_batch("RELEASE save_part")?;
            Ok(Some(done))
        }
        Err(error @ (StoreError::Conflict(_) | StoreError::NotFound(_))) => {
            transaction.execute_batch("ROLLBACK TO save_part; RELEASE save_part")?;
            written.refused.push(SaveRefusal::of(part, error.into()));
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The parts of a save the store does itself, in order. The Title a match joined it into comes
/// back in its place.
fn write(
    transaction: &Connection,
    input: &TitleUpdateInput,
    writing: &Writing,
) -> Result<(TitleId, Written), StoreError> {
    let Writing {
        engine,
        matched,
        today,
        by,
    } = writing;
    let mut written = Written::default();
    let mut title_id = input.title_id.clone();
    let title = want::title(transaction, &title_id)?;
    if title.removed {
        return Err(StoreError::Conflict(format!(
            "{} is removed; title_create brings it back",
            title.name
        )));
    }
    if let Some(matched) = matched {
        let library = engine.inner.library_config.clone();
        let done = part(transaction, &mut written, SavePart::Match, |c| {
            change_match(c, &title_id, matched, library, today, by)
        })?;
        if let Some(Some((id, logged))) = done {
            title_id = id;
            written.logged.extend(logged);
            written.matched = true;
            let title = want::title(transaction, &title_id)?;
            written.said.push(format!("matched to {}", title.name));
        }
    }
    for (tags, origin) in [
        (&input.tags_removed, TagOrigin::Removed),
        (&input.tags_added, TagOrigin::Added),
    ] {
        for one in tags {
            if let Some((said, logged)) = tag::change(transaction, &title_id, one, origin, by)? {
                written.said.push(said);
                written.logged.push(logged);
            }
        }
    }
    let kept = part(transaction, &mut written, SavePart::Keep, |c| {
        keep(c, input, &title_id, by)
    })?;
    if let Some((said, logged, anew)) = kept {
        written.said.extend(said);
        written.logged.extend(logged);
        written.kept_anew = anew;
    }
    let profiled =
        input.profile_id.is_some() || want::title(transaction, &title_id)?.profile_id.is_some();
    let asked = part(transaction, &mut written, SavePart::Wanted, |c| {
        if input.asks() && !profiled {
            return Err(StoreError::Conflict("no profile: give profile_id".into()));
        }
        if let Some(on) = input.wanted {
            if want::title(c, &title_id)?.kind.is_show() {
                return Err(StoreError::Conflict(
                    "a show is wanted by its seasons".into(),
                ));
            }
            let scope = if on {
                Scope::default()
            } else {
                Scope::nothing()
            };
            let asked = want::ask_scope(c, &title_id, &scope, today, by.as_str())?;
            want::refuse_to_stop_moving(c, &engine.unplaceable_of(), &title_id)?;
            return Ok(asked);
        }
        let Some(change) = input.seasons() else {
            return Ok((None, Vec::new()));
        };
        let asked = want::change_seasons(c, &title_id, &change, today, by.as_str())?;
        want::refuse_to_stop_moving(c, &engine.unplaceable_of(), &title_id)?;
        Ok(asked)
    })?;
    part(transaction, &mut written, SavePart::Release, |c| {
        (input.release_names.iter()).try_for_each(|name| refuse_marked(c, &title_id, name))
    })?;
    if let Some((said, logged)) = asked {
        written.said.extend(said);
        written.logged.extend(logged);
    }
    if !input.seasons_deleted.is_empty() {
        delete_seasons(transaction, input, engine, &title_id, &mut written)?;
    }
    Ok((title_id, written))
}

/// Keeps what is named, in words and as its Events, and whether any of it is wanted anew.
fn keep(
    transaction: &Connection,
    input: &TitleUpdateInput,
    title_id: &TitleId,
    by: &str,
) -> Result<(Vec<String>, Vec<LoggedEvent>, bool), StoreError> {
    let title = (input.keep == Some(true)).then_some(None);
    let (mut said, mut logged, mut anew) = (Vec::new(), Vec::new(), false);
    for season in title
        .into_iter()
        .chain(input.seasons_kept.iter().copied().map(Some))
    {
        let (events, wanted) = cleanup::keep(transaction, title_id, season, by)?;
        if !events.is_empty() {
            said.push(season.map_or_else(
                || "kept".to_owned(),
                |season| format!("season {season} kept"),
            ));
        }
        logged.extend(events);
        anew |= wanted;
    }
    Ok((said, logged, anew))
}

/// The match step, by where the Title stands; none when it is that entry already, as when the
/// worker matched it meanwhile.
fn change_match(
    transaction: &Connection,
    title_id: &TitleId,
    matched: &Matched,
    library: bowerbird_library::LibraryConfig,
    today: &str,
    by: &str,
) -> Result<Option<(TitleId, Vec<LoggedEvent>)>, StoreError> {
    let Matched {
        metadata,
        namesakes,
    } = matched;
    let by = Some(by);
    match want::of_title(transaction, title_id)? {
        Some(want) if !want.matched => {
            let (want, logged) = want::match_title_in(
                transaction,
                &want.id,
                metadata,
                *namesakes,
                today,
                date::now_seconds(),
                &media_file::adopt_kept_of(library),
                by,
            )?;
            Ok(Some((want.title.id, logged)))
        }
        None if want::is_adopted_unmatched(transaction, title_id)? => {
            let (joined, logged) =
                want::match_adopted_in(transaction, title_id, metadata, *namesakes, today, by)?;
            Ok(Some((joined?.0.id, logged)))
        }
        _ => {
            let ids = want::title(transaction, title_id)?.ids;
            if metadata.ids.same_title(&ids) == Some(true) {
                return Ok(None);
            }
            let (_, logged) = want::rematch(transaction, title_id, metadata, today, by)?;
            Ok(Some((title_id.clone(), logged)))
        }
    }
}

/// The live files of `seasons`, once each, with the season each is counted in.
fn files_of(
    connection: &Connection,
    title_id: &TitleId,
    seasons: &BTreeSet<u32>,
) -> Result<Vec<(u32, media_file::MediaFile)>, StoreError> {
    let parts = want::parts(connection, title_id)?;
    let mut files: Vec<(u32, media_file::MediaFile)> = Vec::new();
    for file in media_file::live_of_title(connection, title_id)? {
        let season = (parts.iter().find(|part| part.id == file.part_id)).and_then(|p| p.season);
        let seen = (files.iter())
            .any(|(_, f)| f.media_path_id == file.media_path_id && f.path == file.path);
        if let Some(season) = season.filter(|season| seasons.contains(season) && !seen) {
            files.push((season, file));
        }
    }
    Ok(files)
}

/// Deletes the files of the seasons named, none of them wanted by now. A file that also holds an
/// episode of a season that stays is kept.
fn delete_seasons(
    transaction: &Connection,
    input: &TitleUpdateInput,
    engine: &Engine,
    title_id: &TitleId,
    written: &mut Written,
) -> Result<(), StoreError> {
    let seasons = &input.seasons_deleted;
    let scope = want::of_title(transaction, title_id)?.map(|want| want.scope);
    let parts = want::parts(transaction, title_id)?;
    let of_seasons = |part: &&Part| part.season.is_some_and(|season| seasons.contains(&season));
    let wanted = (parts.iter().filter(of_seasons)).find(|part| {
        (scope.as_ref()).is_some_and(|scope| scope.wanted_of(part.season, &parts) > 0)
    });
    if let Some(season) = wanted.and_then(|part| part.season) {
        written.refused.push(SaveRefusal {
            part: SavePart::Delete,
            cause: SaveRefused::Error(ErrorKind::Conflict),
            reason: format!("season {season} is wanted: only a season not wanted is deleted"),
        });
        return Ok(());
    }
    let files = files_of(transaction, title_id, seasons)?;
    let mut refuse = |cause, reason| {
        (written.refused).push(SaveRefusal::file(SavePart::Delete, cause, reason));
    };
    if engine.inner.mode.is_shadow() && !files.is_empty() {
        refuse(MoveRefused::Shadow, String::new());
        return Ok(());
    }
    let library_config = &engine.inner.library_config;
    let of_seasons = |part: &Part| part.season.is_some_and(|season| seasons.contains(&season));
    let ClearedFiles {
        cleared,
        deleted,
        kept,
        gone,
        ..
    } = match parts_to_clear(transaction, library_config, title_id, of_seasons)? {
        Ok(going) => let_go(transaction, title_id, going)?,
        Err(absent) => {
            refuse(MoveRefused::Absent, absent.message);
            return Ok(());
        }
    };
    written.kept.extend(kept);
    let library = engine.inner.library_config.library();
    for season in seasons {
        let of_season: Vec<PathBuf> = (files.iter())
            .filter(|(of, file)| of == season && gone.iter().any(|gone| gone.id == file.id))
            .filter_map(|(_, file)| {
                let media_path = library.as_ref()?.media_path(&file.media_path_id)?;
                Some(media_path.path.join(file.path.as_str()))
            })
            .collect();
        let bytes = (files.iter())
            .filter(|(of, file)| of == season && gone.iter().any(|gone| gone.id == file.id))
            .map(|(_, file)| file.bytes)
            .sum();
        if let Some(folder) = common_folder(&of_season) {
            written.deleted.push(SeasonDeletion {
                season: *season,
                folder,
                files: count(of_season.len()),
                bytes,
            });
        }
    }
    if gone.is_empty() {
        return Ok(());
    }
    let title = want::title(transaction, title_id)?;
    written.to_delete = Some((title, cleared, deleted));
    Ok(())
}

/// The deepest folder that holds every one of `files`; none for none.
fn common_folder(files: &[PathBuf]) -> Option<PathBuf> {
    let mut folders = files.iter().filter_map(|file| file.parent());
    let mut common: &Path = folders.next()?;
    for folder in folders {
        while !folder.starts_with(common) {
            common = common.parent()?;
        }
    }
    Some(common.to_path_buf())
}

/// What setting the Profile and Locked searches for, besides what the save asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wider {
    No,
    /// [`search_held`].
    Better,
    /// [`search_now`].
    Whole,
}

/// The Profile and Locked as [`Engine::set_title`] sets them, for a plan, and what that
/// searches for.
fn set_profile(
    transaction: &Connection,
    input: &TitleUpdateInput,
    title_id: &TitleId,
) -> Result<Wider, StoreError> {
    let before = want::title(transaction, title_id)?;
    let profile_id = input.profile_id.as_ref();
    if profile_id.is_none() && input.locked.is_none() {
        return Ok(Wider::No);
    }
    let adopts = match profile_id {
        Some(to) if asks_held(transaction, &before)? => {
            if want::ask_held_in(transaction, title_id, to, false, None)?.is_none() {
                return Err(holds_nothing_asked(&before));
            }
            true
        }
        _ => false,
    };
    let change = TitleChange {
        profile_id: profile_id.cloned(),
        locked: input.locked,
    };
    want::set_title_in(transaction, title_id, &change)?;
    let new = profile_id.is_some_and(|to| before.profile_id.as_ref() != Some(to));
    if new {
        job::forget_picks(transaction, title_id, None)?;
    }
    Ok(if adopts || new {
        Wider::Whole
    } else if before.locked && input.locked == Some(false) {
        Wider::Better
    } else {
        Wider::No
    })
}
