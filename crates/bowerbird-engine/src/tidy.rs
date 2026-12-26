//! Tidy: the Titles Tidy rules list to delete, Make room, and the deletions a rule makes by
//! itself (docs/architecture/tidy.md).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::id::{JobId, MediaPathId, TidyRuleId, TitleId};
use bowerbird_core::plugin::PlacedAs;
use bowerbird_core::store::StoreError;
use bowerbird_core::tag_rule::{InLibrary, Watched};
use bowerbird_core::tidy::{
    Candidate, Deletes, Deletion, TidyDelete, TidyLimit, is_kept, pick_for_room, rank_for_room,
};
use bowerbird_core::{
    CallContext, ConfigKind as _, ErrorKind, Kind, Library, Operation, OperationError, TidyRule,
    Title, date, text_enum,
};
use bowerbird_library::media_file::{self, HeldFiles};
use bowerbird_wants::want::{self, Commit, Shelved};
use bowerbird_wants::{warning, watched};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, NoRoom, Tidying, TitleRemoval};
use crate::job;
use crate::task::{OWN, TaskRecord};
use crate::task_handlers::{TITLE_REMOVE, TITLE_TIDY, TITLE_TIDY_BY_RULE, tidy_by_rule};

const DAY: i64 = 86_400;
/// Make room leaves out a Title that came, or was played, in this long.
const RECENT: i64 = 30 * DAY;
/// And a show watched in part with a play in this long: someone is on it.
const WATCHING: i64 = 182 * DAY;
/// What a rule deleted is counted for a week at most; kept longer, it says which Job room was
/// made for.
const DELETED_KEPT: i64 = 90 * DAY;

type Rules = BTreeMap<TidyRuleId, TidyRule>;

/// A Title that holds a file, with all a rule reads of it.
struct Entry {
    shelved: Shelved,
    held: HeldFiles,
    in_library: InLibrary,
    /// RFC 3339, UTC: the latest play.
    watched_at: Option<String>,
    /// A Job of it runs.
    busy: bool,
    /// A finished Download of it is still in the client.
    in_client: bool,
    /// A deletion of it is queued or running.
    going: bool,
}

impl Entry {
    fn title(&self) -> &Title {
        &self.shelved.title
    }

    fn matches(&self, rule: &TidyRule, fresh: bool) -> bool {
        rule.matches(
            &self.shelved.known(),
            &self.title().tags,
            &self.in_library,
            fresh,
        )
    }

    fn candidate(&self) -> Candidate {
        Candidate {
            bytes: self.held.bytes(),
            unused: (self.in_library.watched_ago)
                .or(self.in_library.arrived_ago)
                .unwrap_or_default(),
        }
    }

    /// Why Make room never recommends it.
    fn left_out(&self) -> Option<LeftOut> {
        let within = |ago: Option<u64>, most: i64| {
            ago.is_some_and(|ago| i64::try_from(ago).unwrap_or(i64::MAX) < most)
        };
        let facts = &self.in_library;
        if is_kept(&self.title().tags) {
            Some(LeftOut::Keep)
        } else if self.busy {
            Some(LeftOut::Downloading)
        } else if self.title().kind == Kind::Show
            && facts.watched == Some(Watched::Part)
            && within(facts.watched_ago, WATCHING)
        {
            Some(LeftOut::Watching)
        } else if within(facts.watched_ago, RECENT) {
            Some(LeftOut::Played)
        } else if within(facts.arrived_ago, RECENT) {
            Some(LeftOut::New)
        } else {
            None
        }
    }
}

/// Every Title that holds a file, and what the rules listed of them.
struct Shelf {
    entries: BTreeMap<TitleId, Entry>,
    /// Every syncing player answered the last read of its plays.
    fresh: bool,
    listed: Vec<Listed>,
    deleted: Vec<Deleted>,
}

struct Listed {
    rule_id: TidyRuleId,
    title_id: TitleId,
    since: i64,
    rule: String,
}

struct Deleted {
    job_id: Option<JobId>,
    deletion: Deletion,
}

impl Shelf {
    fn read(connection: &Connection, now: i64) -> Result<Self, StoreError> {
        let mut held = media_file::held_files(connection)?;
        let players = watched::players(connection)?;
        let plays = watched::all(connection)?;
        let busy: HashSet<TitleId> = (job::running(connection)?.into_iter())
            .map(|row| row.job.title_id)
            .collect();
        let in_client = job::titles_in_client(connection)?;
        let going = going(connection)?;
        let ago = |at: i64| u64::try_from(now.saturating_sub(at)).unwrap_or_default();
        let mut entries = BTreeMap::new();
        for shelved in want::shelved(connection)? {
            let title_id = shelved.title.id.clone();
            let Some(held) = held.remove(&title_id) else {
                continue;
            };
            let player = players.get(&title_id);
            let played = plays.get(&title_id).map_or(0, |watched| watched.parts);
            let watched_at = player.and_then(|player| player.at.clone());
            let in_library = InLibrary {
                bytes: held.bytes(),
                arrived_ago: held.arrived.map(ago),
                watched_ago: watched_at.as_deref().and_then(date::seconds).map(ago),
                watched: player.map(|player| {
                    if played > 0 && played as usize >= held.parts.len() {
                        Watched::All
                    } else if player.begun {
                        Watched::Part
                    } else {
                        Watched::Never
                    }
                }),
                watched_by: player.map(|one| one.users.clone()).unwrap_or_default(),
            };
            let entry = Entry {
                busy: busy.contains(&title_id),
                in_client: in_client.contains(&title_id),
                going: going.contains(&title_id),
                shelved,
                held,
                in_library,
                watched_at,
            };
            entries.insert(title_id, entry);
        }
        Ok(Self {
            entries,
            fresh: watched::is_fresh(connection)?,
            listed: listed(connection)?,
            deleted: deleted(connection)?,
        })
    }

    fn gone(&self) -> Vec<Deletion> {
        self.deleted.iter().map(|one| one.deletion).collect()
    }

    /// The Titles of the rule's list that it still matches, with since when: the oldest first.
    fn on_list<'a>(&'a self, id: &TidyRuleId, rule: &TidyRule) -> Vec<(&'a Entry, i64)> {
        let stamp = stamp(rule);
        let mut on_list: Vec<(&Entry, i64)> = (self.listed.iter())
            .filter(|row| rule.enabled && row.rule_id == *id && row.rule == stamp)
            .filter_map(|row| Some((self.entries.get(&row.title_id)?, row.since)))
            .filter(|(entry, _)| entry.matches(rule, self.fresh))
            .collect();
        on_list.sort_by(|(a, since), (b, other)| {
            (since, b.held.bytes(), &a.title().id).cmp(&(other, a.held.bytes(), &b.title().id))
        });
        on_list
    }

    /// When each Title a rule deletes by itself goes, all rules through the one limit. A Title
    /// `held_back`, whose space deleting it does not free, is not planned.
    fn plan(
        &self,
        rules: &Rules,
        limit: &TidyLimit,
        held_back: impl Fn(&Entry) -> bool,
        now: i64,
    ) -> BTreeMap<TitleId, (TidyRuleId, Deletes)> {
        let mut waiting: Vec<(TidyRuleId, TitleId, Deletion)> = Vec::new();
        let mut seen = HashSet::new();
        for (id, rule) in by(rules, TidyDelete::ByItself) {
            for (entry, since) in self.on_list(id, rule) {
                let at = since.saturating_add(rule.delete_after.as_i64());
                if entry.busy || entry.going || held_back(entry) {
                    continue;
                }
                let bytes = entry.held.bytes();
                waiting.push((id.clone(), entry.title().id.clone(), Deletion { at, bytes }));
            }
        }
        // Each once, under the rule that deletes it first.
        waiting.sort_by_key(|(_, _, deletion)| deletion.at);
        waiting.retain(|(_, title_id, _)| seen.insert(title_id.clone()));
        let deletions: Vec<Deletion> = waiting.iter().map(|(_, _, one)| *one).collect();
        (waiting.into_iter())
            .zip(limit.schedule(&self.gone(), &deletions, now))
            .map(|((rule_id, title_id, _), deletes)| (title_id, (rule_id, deletes)))
            .collect()
    }
}

fn by(rules: &Rules, delete: TidyDelete) -> impl Iterator<Item = (&TidyRuleId, &TidyRule)> {
    (rules.iter()).filter(move |(_, rule)| rule.enabled && rule.delete == delete)
}

/// What of a rule a listed Title waited under: all but its name.
fn stamp(rule: &TidyRule) -> String {
    let rule = TidyRule {
        name: String::new(),
        ..rule.clone()
    };
    serde_json::to_string(&rule).unwrap_or_default()
}

/// The Titles a deletion of which is queued or running.
fn going(connection: &Connection) -> Result<HashSet<TitleId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_extract(body, '$.change.title_id') FROM task
         WHERE json_extract(body, '$.state') IN ('queued', 'running')
             AND json_extract(body, '$.change.kind') IN (?1, ?2, ?3)",
    )?;
    let kinds = [TITLE_TIDY, TITLE_TIDY_BY_RULE, TITLE_REMOVE];
    let rows = statement.query_map(kinds, |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn listed(connection: &Connection) -> Result<Vec<Listed>, StoreError> {
    let mut statement =
        connection.prepare("SELECT rule_id, title_id, since, rule FROM tidy_listed")?;
    let rows = statement.query_map([], |row| {
        Ok(Listed {
            rule_id: TidyRuleId::new(row.get::<_, String>(0)?),
            title_id: row.get(1)?,
            since: row.get(2)?,
            rule: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn deleted(connection: &Connection) -> Result<Vec<Deleted>, StoreError> {
    let mut statement = connection.prepare("SELECT job_id, at, bytes FROM tidy_deleted")?;
    let rows = statement.query_map([], |row| {
        Ok(Deleted {
            job_id: row.get(0)?,
            deletion: Deletion {
                at: row.get(1)?,
                bytes: u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
            },
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Makes the stored lists what the rules match now. The rows of a rule that cannot tell, its
/// plays not fresh, stay as they are and are not shown.
fn relist(
    connection: &Connection,
    shelf: &Shelf,
    rules: &Rules,
    now: i64,
) -> Result<(), StoreError> {
    let mut had = HashSet::new();
    for row in &shelf.listed {
        let kept = rules.get(&row.rule_id).is_some_and(|rule| {
            let blind = rule.reads_plays() && !shelf.fresh;
            rule.enabled
                && row.rule == stamp(rule)
                && (shelf.entries.get(&row.title_id))
                    .is_some_and(|entry| blind || entry.matches(rule, shelf.fresh))
        });
        if kept {
            had.insert((row.rule_id.clone(), row.title_id.clone()));
        } else {
            connection.execute(
                "DELETE FROM tidy_listed WHERE rule_id = ?1 AND title_id = ?2",
                (row.rule_id.as_str(), &row.title_id),
            )?;
        }
    }
    for (id, rule) in rules.iter().filter(|(_, rule)| rule.enabled) {
        let stamp = stamp(rule);
        for (title_id, entry) in &shelf.entries {
            if entry.matches(rule, shelf.fresh) && !had.contains(&(id.clone(), title_id.clone())) {
                connection.execute(
                    "INSERT INTO tidy_listed (rule_id, title_id, since, rule)
                     VALUES (?1, ?2, ?3, ?4)",
                    (id.as_str(), title_id, now, &stamp),
                )?;
            }
        }
    }
    connection.execute(
        "DELETE FROM tidy_deleted WHERE at < ?1",
        [now.saturating_sub(DELETED_KEPT)],
    )?;
    Ok(())
}

text_enum! {
    /// Whether deleting a Title gives its space back.
    pub enum Frees ("what deleting frees") {
        Space = "space",
        /// Its download still seeds from the same blocks.
        Seeding = "seeding",
        /// A file of it has another name on disk.
        Linked = "linked",
    }
}

text_enum! {
    /// Why Make room leaves a Title out.
    pub enum LeftOut ("reason to leave out") {
        Keep = "keep",
        Downloading = "downloading",
        /// Watched in part, the latest play in the last 6 months.
        Watching = "watching",
        /// Played in the last 30 days.
        Played = "played",
        /// Came in the last 30 days.
        New = "new",
        Seeding = "seeding",
        Linked = "linked",
    }
}

/// Reads on disk what each of `entries` frees. Blocks.
fn frees(library: &Library, copied: &HashSet<MediaPathId>, entry: &Entry) -> Frees {
    if entry.in_client && !(entry.held.files.keys()).all(|(id, _)| copied.contains(id)) {
        return Frees::Seeding;
    }
    let linked = (entry.held.files.keys()).any(|(id, path)| {
        let full = library.media_path(id).map(|at| at.path.join(path.as_str()));
        full.and_then(|full| std::fs::metadata(full).ok())
            .is_some_and(|metadata| metadata.nlink() > 1)
    });
    if linked { Frees::Linked } else { Frees::Space }
}

/// One pass of the `tidy` Schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tidied {
    /// Titles under To delete.
    pub listed: usize,
    /// Deletions rules queued.
    pub deleting: usize,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TidyGetInput {
    /// A `tidy_rule` item to preview.
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub rule: Option<serde_json::Value>,
    /// Answers `room` for its disk.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// To free there.
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TidyGetOutput {
    /// Different Titles under To delete.
    pub titles: u32,
    pub bytes: u64,
    /// Each enabled rule's list, by its id.
    pub rules: Vec<RuleList>,
    /// Media paths by the disk they share.
    pub disks: Vec<Disk>,
    /// What `rule` matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matches: Option<Matches>,
    /// What to delete to free `bytes` on the disk of `media_path_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomMade>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RuleList {
    pub rule_id: TidyRuleId,
    /// Titles it matches now; one saved since the last pass is not listed yet.
    pub matches: u32,
    /// It reads plays, and the last read of them failed or no player syncs: it matches nothing.
    pub plays_missing: bool,
    pub titles: Vec<ToDelete>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TidyTitle {
    pub title_id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub bytes: u64,
    /// `null` while no player that syncs has it.
    pub watched: Option<Watched>,
    /// RFC 3339, UTC: the latest play.
    pub watched_at: Option<String>,
    /// RFC 3339, UTC: when its newest file came.
    pub arrived_at: Option<String>,
    /// Its deletion is queued or running.
    pub deleting: bool,
}

impl TidyTitle {
    fn of(entry: &Entry) -> Self {
        let title = entry.title();
        Self {
            title_id: title.id.clone(),
            kind: title.kind,
            name: title.name.clone(),
            year: title.year,
            bytes: entry.held.bytes(),
            watched: entry.in_library.watched,
            watched_at: entry.watched_at.clone(),
            arrived_at: entry.held.arrived.map(date::timestamp),
            deleting: entry.going,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ToDelete {
    #[serde(flatten)]
    pub title: TidyTitle,
    /// RFC 3339, UTC.
    pub since: String,
    pub frees: Frees,
    /// RFC 3339, UTC: when its rule deletes it, no sooner. Absent when a person must.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletes_at: Option<String>,
    /// Larger than the limit, so its rule leaves it to a person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub over_limit: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Disk {
    pub media_path_ids: Vec<MediaPathId>,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Matches {
    pub titles: u32,
    pub bytes: u64,
    /// The largest few.
    pub names: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RoomMade {
    /// The first to delete first: all that are recommended, and the next few.
    pub titles: Vec<RoomTitle>,
    /// How many more it could be.
    pub more: u32,
    /// The largest few.
    pub left_out: Vec<LeftOutTitle>,
    pub left_out_more: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RoomTitle {
    #[serde(flatten)]
    pub title: TidyTitle,
    /// One of those that make the room asked for.
    pub recommended: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LeftOutTitle {
    #[serde(flatten)]
    pub title: TidyTitle,
    pub reason: LeftOut,
}

/// How many names [`Matches`] gives.
const NAMES: usize = 3;
/// How many Titles [`RoomMade`] gives beside those it recommends, and how many it leaves out.
const ROOM_SHOWN: usize = 50;

pub(crate) struct TidyGet {
    pub(crate) engine: Engine,
}

impl Operation for TidyGet {
    const NAME: &'static str = "tidy_get";
    const DESCRIPTION: &'static str = "What to delete to free space: each Tidy rule's list, and with \
        `bytes` which Titles free that much. task_add title.tidy deletes one; the Tag `keep` \
        keeps one.";
    const READ_ONLY: bool = true;
    type Input = TidyGetInput;
    type Output = TidyGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TidyGetInput,
    ) -> Result<TidyGetOutput, OperationError> {
        self.engine.tidy_get(input).await
    }
}

impl Engine {
    async fn shelf(&self, now: i64) -> Result<Shelf, StoreError> {
        (self.inner.store).read(move |c| Shelf::read(c, now)).await
    }

    /// The Media paths whose files are placed as copies: deleting one there frees its space
    /// though its download still seeds.
    fn copied(&self, library: &Library) -> HashSet<MediaPathId> {
        let checks = self.scan().copy_checks();
        (library.media_paths.iter())
            .filter(|at| {
                let placed = (at.own_download_folder())
                    .and_then(|folder| checks.placed(&at.id, &at.path, folder));
                placed == Some(PlacedAs::Copy)
            })
            .map(|at| at.id.clone())
            .collect()
    }

    /// What each of `wanted` frees, read on disk off the runtime.
    async fn frees_of(
        &self,
        shelf: Shelf,
        wanted: impl Fn(&Entry) -> bool + Send + 'static,
    ) -> Result<(Shelf, HashMap<TitleId, Frees>), OperationError> {
        let Some(library) = self.inner.library_config.library() else {
            return Ok((shelf, HashMap::new()));
        };
        let copied = self.copied(&library);
        let read = tokio::task::spawn_blocking(move || {
            let frees = (shelf.entries.iter())
                .filter(|(_, entry)| wanted(entry))
                .map(|(id, entry)| (id.clone(), frees(&library, &copied, entry)))
                .collect();
            (shelf, frees)
        });
        read.await
            .map_err(|_| OperationError::new(ErrorKind::Internal, "reading files to tidy"))
    }

    async fn tidy_get(&self, input: TidyGetInput) -> Result<TidyGetOutput, OperationError> {
        let draft = (input
            .rule
            .map(serde_json::from_value::<TidyRule>)
            .transpose())
        .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))?;
        if let Some(error) = draft.iter().flat_map(TidyRule::validate).next() {
            let words = format!("{}: {}", error.field, error.message);
            return Err(OperationError::new(ErrorKind::InvalidInput, words));
        }
        let now = date::now_seconds();
        let rules = (self.inner.plugins.tidy.rules)();
        let limit = (self.inner.plugins.tidy.limit)();
        let disks = self.disks().await;
        let room = input.media_path_id.map(|asked| {
            let on: BTreeSet<MediaPathId> = (disks.iter())
                .find(|disk| disk.media_path_ids.contains(&asked))
                .map(|disk| disk.media_path_ids.iter().cloned().collect())
                .unwrap_or_default();
            (on, input.bytes)
        });
        if room.as_ref().is_some_and(|(on, _)| on.is_empty()) {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                "no such Media path",
            ));
        }
        let shelf = self.shelf(now).await?;
        let mut asked: HashSet<TitleId> = shelf.listed.iter().map(|r| r.title_id.clone()).collect();
        if let Some((on, _)) = &room {
            asked.extend(
                (shelf.entries.iter())
                    .filter(|(_, entry)| is_on(entry, on))
                    .map(|(id, _)| id.clone()),
            );
        }
        let (shelf, frees) =
            (self.frees_of(shelf, move |entry| asked.contains(&entry.title().id))).await?;
        let frees_of = |entry: &Entry| {
            let known = frees.get(&entry.title().id);
            known.copied().unwrap_or(Frees::Space)
        };
        let plan = shelf.plan(&rules, &limit, |entry| frees_of(entry) != Frees::Space, now);
        let mut listed: BTreeMap<TitleId, u64> = BTreeMap::new();
        let lists = (rules.iter().filter(|(_, rule)| rule.enabled))
            .map(|(id, rule)| {
                let titles = (shelf.on_list(id, rule).into_iter())
                    .map(|(entry, since)| {
                        let title = TidyTitle::of(entry);
                        listed.insert(title.title_id.clone(), title.bytes);
                        let own = (plan.get(&title.title_id)).filter(|(by, _)| by == id);
                        ToDelete {
                            since: date::timestamp(since),
                            frees: frees_of(entry),
                            deletes_at: own.and_then(|(_, deletes)| match deletes {
                                Deletes::At(at) => Some(date::timestamp(*at)),
                                Deletes::OverLimit | Deletes::NoLimit => None,
                            }),
                            over_limit: own.is_some_and(|(_, d)| *d == Deletes::OverLimit),
                            title,
                        }
                    })
                    .collect();
                RuleList {
                    rule_id: id.clone(),
                    matches: count(
                        (shelf.entries.values())
                            .filter(|entry| entry.matches(rule, shelf.fresh))
                            .count(),
                    ),
                    plays_missing: rule.reads_plays() && !shelf.fresh,
                    titles,
                }
            })
            .collect();
        Ok(TidyGetOutput {
            titles: count(listed.len()),
            bytes: listed
                .values()
                .fold(0, |sum, bytes| sum.saturating_add(*bytes)),
            rules: lists,
            disks,
            matches: draft.map(|rule| matches(&shelf, &rule)),
            room: room.map(|(on, bytes)| make_room(&shelf, &on, bytes, frees_of)),
        })
    }

    /// The Library's Media paths by the disk they share.
    async fn disks(&self) -> Vec<Disk> {
        let Some(library) = self.inner.library_config.library() else {
            return Vec::new();
        };
        let placer = self.inner.plugins.placer.clone();
        let read = tokio::task::spawn_blocking(move || {
            let mut disks: Vec<(PathBuf, Disk)> = Vec::new();
            for at in &library.media_paths {
                let shared = (disks.iter_mut())
                    .find(|(path, _)| *path == at.path || placer.shares_room(path, &at.path));
                match shared {
                    Some((_, disk)) => disk.media_path_ids.push(at.id.clone()),
                    None => disks.push((
                        at.path.clone(),
                        Disk {
                            media_path_ids: vec![at.id.clone()],
                            free_bytes: placer.free_bytes(&at.path),
                            total_bytes: placer.total_bytes(&at.path),
                        },
                    )),
                }
            }
            disks.into_iter().map(|(_, disk)| disk).collect()
        });
        read.await.unwrap_or_default()
    }

    /// Lists what the rules match, queues what one deletes by itself today, keeps the Warning,
    /// and tries again to make room for what waits for it.
    pub async fn tidy(&self) -> Result<Tidied, OperationError> {
        let now = self.now();
        let rules = (self.inner.plugins.tidy.rules)();
        let limit = (self.inner.plugins.tidy.limit)();
        let stored = rules.clone();
        let shelf = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                relist(&transaction, &Shelf::read(&transaction, now)?, &stored, now)?;
                let shelf = Shelf::read(&transaction, now)?;
                transaction.commit()?;
                Ok(shelf)
            })
            .await?;
        let on_list: HashSet<TitleId> = shelf.listed.iter().map(|r| r.title_id.clone()).collect();
        let (shelf, frees) =
            (self.frees_of(shelf, move |entry| on_list.contains(&entry.title().id))).await?;
        let held_back = |entry: &Entry| frees.get(&entry.title().id) != Some(&Frees::Space);
        let plan = shelf.plan(&rules, &limit, held_back, now);
        let mut waiting: BTreeSet<TitleId> = (plan.iter())
            .filter(|(_, (_, deletes))| matches!(deletes, Deletes::OverLimit | Deletes::NoLimit))
            .map(|(title_id, _)| title_id.clone())
            .collect();
        for (id, rule) in by(&rules, TidyDelete::AsksFirst) {
            waiting.extend((shelf.on_list(id, rule).iter()).map(|(e, _)| e.title().id.clone()));
        }
        let mut listed = BTreeSet::new();
        for (id, rule) in &rules {
            listed.extend((shelf.on_list(id, rule).iter()).map(|(e, _)| e.title().id.clone()));
        }
        let mut due = Vec::new();
        for (title_id, (rule_id, deletes)) in plan {
            if matches!(deletes, Deletes::At(at) if at <= now)
                && self.may_go(&title_id).await.is_ok()
            {
                due.push(TaskRecord::new(tidy_by_rule(title_id, rule_id, None), OWN));
            }
        }
        let deleting = self.queue_tasks(due).await?.len();
        self.warn_to_delete(Some(waiting)).await?;
        self.make_room_for_waiting().await?;
        Ok(Tidied {
            listed: listed.len(),
            deleting,
        })
    }

    /// Keeps the Warning naming the Titles a person has to delete or keep: `waiting`, or those it
    /// names already, without the ones deleted or kept since.
    pub(crate) async fn warn_to_delete(
        &self,
        waiting: Option<BTreeSet<TitleId>>,
    ) -> Result<(), StoreError> {
        let logged = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let logged = warning::titles_to_delete(&transaction, waiting)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        logged
            .into_iter()
            .for_each(|event| self.inner.bus.publish(event));
        Ok(())
    }

    /// What a deletion would refuse, nothing changed.
    async fn may_go(&self, title_id: &TitleId) -> Result<(), OperationError> {
        self.tidy_title(title_id.clone(), Commit::Plan, OWN.to_owned())
            .await
            .map(|_| ())
    }

    /// Deletes a Title and its files at a person's word.
    pub(crate) async fn tidy_title(
        &self,
        title_id: TitleId,
        commit: Commit,
        by: String,
    ) -> Result<TitleRemoval, OperationError> {
        let tidying = Tidying {
            rule: None,
            expects: Box::new(|_| Ok(Ok(()))),
        };
        self.remove(title_id, commit, by, true, Some(tidying)).await
    }

    /// Deletes a Title for its rule, all of it checked once more in the deletion's transaction:
    /// the rule still says so, the Title is still on its list for long enough, and the limit
    /// has room. For `job_id`, only while that Job is still short of room. The answer is why it
    /// deleted nothing.
    pub(crate) async fn tidy_for_rule(
        &self,
        title_id: TitleId,
        rule_id: TidyRuleId,
        job_id: Option<JobId>,
    ) -> Result<(), String> {
        let rules = (self.inner.plugins.tidy.rules)();
        let expected = match job_id {
            Some(_) => TidyDelete::WhenSpaceRunsLow,
            None => TidyDelete::ByItself,
        };
        let Some(rule) = rules
            .get(&rule_id)
            .filter(|rule| rule.delete == expected)
            .cloned()
        else {
            return Err("its rule changed".into());
        };
        if let Some(job_id) = &job_id {
            let waiting = (self.inner.store.read(|c| job::waiting_for_room(c)).await)
                .map_err(|error| error.to_string())?;
            let waits = waiting.into_iter().find(|waits| waits.job_id == *job_id);
            let short = match &waits {
                Some(waits) => self.short_for(&waits.title, &waits.release).await,
                None => None,
            };
            if short.is_none() {
                return Err("no more room is needed".into());
            }
        }
        // Read on disk before the transaction, which only the store's thread waits for.
        let shelf = self
            .shelf(self.now())
            .await
            .map_err(|error| error.to_string())?;
        let asked = title_id.clone();
        let (_, frees) = (self
            .frees_of(shelf, move |entry| entry.title().id == asked)
            .await)
            .map_err(|error| error.message)?;
        if frees.get(&title_id) != Some(&Frees::Space) {
            return Err("it frees nothing".into());
        }
        let limit = (self.inner.plugins.tidy.limit)();
        let (now, name) = (self.now(), rule.name.clone());
        let going = title_id.clone();
        let expects = move |c: &Connection| {
            let shelf = Shelf::read(c, now)?;
            let on_list = shelf.on_list(&rule_id, &rule);
            let Some((entry, since)) = (on_list.iter()).find(|(e, _)| e.title().id == going) else {
                return Ok(Err("its rule no longer lists it".to_owned()));
            };
            if since.saturating_add(rule.delete_after.as_i64()) > now {
                return Ok(Err("it is not listed for long enough".to_owned()));
            }
            if entry.busy {
                return Ok(Err("a download of it runs".to_owned()));
            }
            let bytes = entry.held.bytes();
            if !limit.allows(&shelf.gone(), &[bytes], now) {
                return Ok(Err("the limit is reached".to_owned()));
            }
            // Dropped with the transaction when the removal is refused after this.
            c.execute(
                "INSERT INTO tidy_deleted (title_id, rule_id, job_id, at, bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (
                    &going,
                    rule_id.as_str(),
                    &job_id,
                    now,
                    i64::try_from(bytes).unwrap_or(i64::MAX),
                ),
            )?;
            Ok(Ok(()))
        };
        let tidying = Tidying {
            rule: Some(name),
            expects: Box::new(expects),
        };
        (self
            .remove(title_id, Commit::Apply, OWN.to_owned(), true, Some(tidying))
            .await)
            .map(|_| ())
            .map_err(|error| error.message)
    }

    /// Whether deletions to make room are queued or running.
    pub(crate) async fn making_room(&self) -> Result<bool, StoreError> {
        (self.inner.store)
            .read(|c| {
                let sql = "SELECT EXISTS (SELECT 1 FROM task
                     WHERE json_extract(body, '$.state') IN ('queued', 'running')
                         AND json_extract(body, '$.change.kind') = ?1
                         AND json_extract(body, '$.change.job_id') IS NOT NULL)";
                Ok(c.query_row(sql, [TITLE_TIDY_BY_RULE], |row| row.get(0))?)
            })
            .await
    }

    /// Whether the room the Job is short of is being made: by deletions queued here, or already
    /// underway. Only for a Title with no file at all; nothing is deleted unless the Titles the
    /// rules may delete now free enough, within the limit. Room is made once while Jobs wait:
    /// when that did not help, more deletions would not either.
    pub(crate) async fn make_room(
        &self,
        job_id: &JobId,
        title_id: &TitleId,
        short: &NoRoom,
    ) -> bool {
        match self.pick_to_make_room(job_id, title_id, short).await {
            Ok(making) => making,
            Err(error) => {
                tracing::error!(%error, "making room by Tidy rules");
                false
            }
        }
    }

    async fn pick_to_make_room(
        &self,
        job_id: &JobId,
        title_id: &TitleId,
        short: &NoRoom,
    ) -> Result<bool, OperationError> {
        let rules = (self.inner.plugins.tidy.rules)();
        if by(&rules, TidyDelete::WhenSpaceRunsLow).next().is_none() {
            return Ok(false);
        }
        let _picking = self.inner.making_room.lock().await;
        if self.making_room().await? {
            return Ok(true);
        }
        let Some(library) = self.inner.library_config.library() else {
            return Ok(false);
        };
        let (now, limit) = (self.now(), (self.inner.plugins.tidy.limit)());
        let shelf = self.shelf(now).await?;
        let waiting = self.inner.store.read(|c| job::waiting_for_room(c)).await?;
        let made = (shelf.deleted.iter())
            .filter_map(|one| one.job_id.as_ref())
            .any(|made_for| {
                made_for == job_id || waiting.iter().any(|waits| waits.job_id == *made_for)
            });
        if made || shelf.entries.contains_key(title_id) {
            return Ok(false);
        }
        let on = self.sharing(&library, &short.dir).await;
        // By the first rule that lists it.
        let mut ripe: BTreeMap<TitleId, TidyRuleId> = BTreeMap::new();
        for (id, rule) in by(&rules, TidyDelete::WhenSpaceRunsLow) {
            for (entry, since) in shelf.on_list(id, rule) {
                let waited = since.saturating_add(rule.delete_after.as_i64()) <= now;
                if waited && is_on(entry, &on) && entry.left_out().is_none() {
                    ripe.entry(entry.title().id.clone())
                        .or_insert_with(|| id.clone());
                }
            }
        }
        let asked: HashSet<TitleId> = ripe.keys().cloned().collect();
        let (shelf, frees) =
            (self.frees_of(shelf, move |entry| asked.contains(&entry.title().id))).await?;
        let mut may_go = Vec::new();
        for (title_id, rule_id) in ripe {
            if frees.get(&title_id) == Some(&Frees::Space)
                && self.may_go(&title_id).await.is_ok()
                && let Some(entry) = shelf.entries.get(&title_id)
            {
                may_go.push((title_id, rule_id, entry.candidate()));
            }
        }
        let candidates: Vec<Candidate> = may_go.iter().map(|(_, _, one)| *one).collect();
        let needs = short.needs.saturating_sub(short.free);
        let picked = pick_for_room(&candidates, &rank_for_room(&candidates), needs);
        let picked: Vec<_> = picked.iter().filter_map(|at| may_go.get(*at)).collect();
        let bytes: Vec<u64> = picked.iter().map(|(_, _, one)| one.bytes).collect();
        let enough = bytes
            .iter()
            .fold(0u64, |sum, bytes| sum.saturating_add(*bytes))
            >= needs;
        if picked.is_empty() || !enough || !limit.allows(&shelf.gone(), &bytes, now) {
            return Ok(false);
        }
        let tasks = (picked.into_iter())
            .map(|(title_id, rule_id, _)| {
                let change = tidy_by_rule(title_id.clone(), rule_id.clone(), Some(job_id.clone()));
                TaskRecord::new(change, OWN)
            })
            .collect();
        Ok(!self.queue_tasks(tasks).await?.is_empty())
    }

    /// The Media paths on the disk `dir` is on.
    async fn sharing(&self, library: &Library, dir: &Path) -> BTreeSet<MediaPathId> {
        let (placer, dir) = (Arc::clone(&self.inner.plugins.placer), dir.to_path_buf());
        let media_paths = library.media_paths.clone();
        let read = tokio::task::spawn_blocking(move || {
            (media_paths.into_iter())
                .filter(|at| at.path == dir || placer.shares_room(&at.path, &dir))
                .map(|at| at.id)
                .collect()
        });
        read.await.unwrap_or_default()
    }

    /// [`Engine::make_room`] for each Job that waits: its Title was not listed long enough, or the
    /// limit was reached, when it first looked.
    async fn make_room_for_waiting(&self) -> Result<(), StoreError> {
        for waits in self.inner.store.read(|c| job::waiting_for_room(c)).await? {
            if let Some(short) = self.short_for(&waits.title, &waits.release).await {
                self.make_room(&waits.job_id, &waits.title.id, &short).await;
            }
        }
        Ok(())
    }
}

/// Whether every file of it is in one of the Media paths `on`.
fn is_on(entry: &Entry, on: &BTreeSet<MediaPathId>) -> bool {
    entry.held.files.keys().all(|(id, _)| on.contains(id))
}

fn matches(shelf: &Shelf, rule: &TidyRule) -> Matches {
    let mut matched: Vec<&Entry> = (shelf.entries.values())
        .filter(|entry| entry.matches(rule, shelf.fresh))
        .collect();
    matched.sort_by_key(|entry| std::cmp::Reverse(entry.held.bytes()));
    Matches {
        titles: count(matched.len()),
        bytes: (matched.iter()).fold(0, |sum, entry| sum.saturating_add(entry.held.bytes())),
        names: (matched.iter().take(NAMES))
            .map(|entry| entry.title().name.clone())
            .collect(),
    }
}

fn make_room(
    shelf: &Shelf,
    on: &BTreeSet<MediaPathId>,
    bytes: u64,
    frees_of: impl Fn(&Entry) -> Frees,
) -> RoomMade {
    let mut left_out = Vec::new();
    let mut may_go = Vec::new();
    for entry in shelf.entries.values().filter(|entry| is_on(entry, on)) {
        let reason = entry.left_out().or(match frees_of(entry) {
            Frees::Space => None,
            Frees::Seeding => Some(LeftOut::Seeding),
            Frees::Linked => Some(LeftOut::Linked),
        });
        match reason {
            Some(reason) => left_out.push(LeftOutTitle {
                title: TidyTitle::of(entry),
                reason,
            }),
            None => may_go.push(entry),
        }
    }
    left_out.sort_by_key(|one| std::cmp::Reverse(one.title.bytes));
    let candidates: Vec<Candidate> = may_go.iter().map(|entry| entry.candidate()).collect();
    let ranked = rank_for_room(&candidates);
    let picked = pick_for_room(&candidates, &ranked, bytes);
    let left_out_more = count(left_out.len().saturating_sub(ROOM_SHOWN));
    left_out.truncate(ROOM_SHOWN);
    let last = (ranked.iter().rposition(|at| picked.contains(at))).map_or(0, |at| at + 1);
    let shown = last + ROOM_SHOWN;
    RoomMade {
        more: count(ranked.len().saturating_sub(shown)),
        titles: (ranked.iter().take(shown))
            .filter_map(|at| {
                Some(RoomTitle {
                    title: TidyTitle::of(may_go.get(*at)?),
                    recommended: picked.contains(at),
                })
            })
            .collect(),
        left_out,
        left_out_more,
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
