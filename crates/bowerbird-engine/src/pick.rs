//! Choose: a person lists what the Trackers have for a film, a season or an episode,
//! and takes one Release in place of the one Bowerbird would choose. The pick starts its
//! Job at Fetch, as if Decide had chosen it: there is no second way to choose.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_automations::{ReleaseValues, Trigger};
use bowerbird_core::condition::Known;
use bowerbird_core::id::{IndexerId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::missed::{SAME_FILE, SAME_FILE_ASKED};
use bowerbird_core::part;
use bowerbird_core::plugin::{EpisodeOrder, NameChecks, PartMetadata, ReleaseDates};
use bowerbird_core::reading::{Named, Orders, Reading};
use bowerbird_core::store::Store;
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    Announced, Caller, ChosenWhy, Comparison, ErrorKind, ExternalIds, Facts, Kind, Languages,
    Nudge, OperationError, Part, PartNumber, PartState, Quality, Release, SearchTerms, Size, Tag,
    Title, blocking, date, languages_words,
};
use bowerbird_library::{media_file, media_path_storage};
use bowerbird_profiles::{
    ChainDecision, CompiledProfile, DecideOf, Decided, Profiles, REJECT_DISC, REJECT_EXTRAS,
    TITLE_MATCH, TrackerOrder, Unmet,
};
use bowerbird_settings::Live;
use bowerbird_wants::{automation, cleanup, want};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::decide::Holder;
use crate::decide::{self, Judged, ListedBy, Wanted};
use crate::engine::{
    Asker, DecideInputs, Engine, Gathered, asked_terms, decide_inputs_at, judged_step,
};
use crate::job::{self, Job, NewStepResult, RuledOut, Stage, StepOutcome};
use crate::plugins::Indexers;
use crate::refusal::Refused;
use crate::release_rank::RankedRelease;
use crate::{EngineSettings, MatchingSettings};

/// How long a list's answers stay good. A pick in that time takes them with no second
/// search; after it, a pick searches once more. Seeders move within the hour, and a
/// person reads a list and picks in minutes.
const KEPT_FOR: Duration = Duration::from_secs(30 * 60);

/// Lists kept at most: every Title a person is picking for at once.
const KEPT_LISTS: usize = 32;

/// The season and episode a list is for; none of either for a film.
type AtPart = (Option<u32>, Option<u32>);

/// The Trackers' answers to one list.
struct Kept {
    of: ListOf,
    /// `None` for a pick's own search.
    at_part: Option<AtPart>,
    answers: Answers,
}

/// What every Tracker asked answered.
#[derive(Clone)]
struct Answers {
    /// When they were asked for: the first time, for those a later ask took over.
    at: Instant,
    releases: Vec<Release>,
    /// Trackers whose search failed.
    unsearched: Vec<IndexerId>,
    terms: Vec<SearchTerms>,
}

impl Answers {
    fn none() -> Self {
        Self {
            at: Instant::now(),
            releases: Vec::new(),
            unsearched: Vec::new(),
            terms: Vec::new(),
        }
    }

    /// Those of the Trackers that answered.
    fn of_answered(mut self) -> Self {
        let failed = std::mem::take(&mut self.unsearched);
        (self.releases).retain(|release| !failed.contains(&release.indexer_id));
        (self.terms).retain(|one| !failed.contains(&one.indexer_id));
        self
    }
}

/// Whose list: a stored Title, else a film or show by its ids.
#[derive(Clone)]
struct ListOf {
    kind: Kind,
    ids: ExternalIds,
    title_id: Option<TitleId>,
}

impl ListOf {
    fn of(subject: &Subject) -> Self {
        Self {
            kind: subject.title.kind,
            ids: subject.title.ids.clone(),
            title_id: subject.saved.then(|| subject.title.id.clone()),
        }
    }

    /// The same Title: a stored one by its id, as a matched Want may carry no ids. A change
    /// of match shares no id with the old entry, so its list is not the old one's.
    fn is(&self, other: &ListOf) -> bool {
        self.kind == other.kind
            && match (&self.title_id, &other.title_id) {
                (Some(a), Some(b)) => {
                    a == b && (self.ids == other.ids || same_title(&self.ids, &other.ids))
                }
                _ => same_title(&self.ids, &other.ids),
            }
    }
}

/// A list asked for with `progress` whose Trackers are still asked.
struct Open {
    list: u64,
    of: ListOf,
    at_part: AtPart,
    so_far: SoFar,
    /// Why the search ended with no answers; the next ask takes it.
    failed: Option<OperationError>,
}

/// What an [`Open`] list has.
#[derive(Clone)]
struct SoFar {
    /// Never empty: the last one stands until the list is ready.
    asking: BTreeSet<IndexerId>,
    /// Those of the Trackers that answered: a pick may take one while the rest are asked.
    answers: Answers,
}

/// The lists the Engine keeps for picks, newest last, and those still asked for.
#[derive(Default)]
pub(crate) struct PickLists {
    kept: Vec<Kept>,
    open: Vec<Open>,
    opened: u64,
}

impl PickLists {
    /// The open list for the Title and the season and episode asked.
    fn so_far(&mut self, of: &ListOf, at_part: AtPart) -> Result<Option<SoFar>, OperationError> {
        let Some(at) = (self.open.iter()).position(|one| one.at_part == at_part && one.of.is(of))
        else {
            return Ok(None);
        };
        if let Some(error) = self.open[at].failed.take() {
            self.open.remove(at);
            return Err(error);
        }
        Ok(Some(self.open[at].so_far.clone()))
    }

    fn open(&mut self, of: ListOf, at_part: AtPart, so_far: SoFar) -> u64 {
        self.opened += 1;
        self.open.push(Open {
            list: self.opened,
            of,
            at_part,
            so_far,
            failed: None,
        });
        self.opened
    }

    fn is_open(&self, of: &ListOf, at_part: AtPart) -> bool {
        (self.open.iter()).any(|one| one.of.is(of) && one.at_part == at_part)
    }

    /// `releases`: none when its search failed.
    fn answered(
        &mut self,
        list: u64,
        id: &IndexerId,
        terms: Vec<SearchTerms>,
        releases: Option<Vec<Release>>,
    ) {
        let Some(one) = self.open.iter_mut().find(|one| one.list == list) else {
            return;
        };
        let SoFar { asking, answers } = &mut one.so_far;
        let last = asking.len() == 1;
        if !last && asking.remove(id) {
            answers.terms.extend(terms);
            if releases.is_none() {
                answers.unsearched.push(id.clone());
            }
        }
        answers.releases.extend(releases.into_iter().flatten());
    }

    fn end(&mut self, list: u64, answers: Result<Answers, OperationError>) {
        let Some(at) = self.open.iter().position(|one| one.list == list) else {
            return;
        };
        match answers {
            Ok(answers) => {
                let one = self.open.remove(at);
                self.keep(Kept {
                    of: one.of,
                    at_part: Some(one.at_part),
                    answers,
                });
            }
            Err(error) => self.open[at].failed = Some(error),
        }
    }

    fn keep(&mut self, kept: Kept) {
        let now = Instant::now();
        (self.kept).retain(|old| now.duration_since(old.answers.at) < KEPT_FOR);
        self.kept.push(kept);
        if self.kept.len() > KEPT_LISTS {
            self.kept.remove(0);
        }
    }

    /// The newest list still good for the Title and the season and episode asked.
    fn answers(&self, of: &ListOf, at_part: AtPart) -> Option<Answers> {
        let now = Instant::now();
        (self.kept.iter().rev())
            .find(|kept| {
                now.duration_since(kept.answers.at) < KEPT_FOR
                    && kept.of.is(of)
                    && kept.at_part == Some(at_part)
            })
            .map(|kept| kept.answers.clone())
    }

    /// Every copy named `name` in the newest list still good for the Title, an open one first,
    /// and what that list was for, as [`Kept::at_part`].
    fn copies(&self, of: &ListOf, name: &str) -> Option<(Vec<Release>, Option<AtPart>)> {
        let now = Instant::now();
        let open =
            (self.open.iter().rev()).map(|one| (&one.of, Some(one.at_part), &one.so_far.answers));
        let kept = (self.kept.iter().rev())
            .filter(|kept| now.duration_since(kept.answers.at) < KEPT_FOR)
            .map(|kept| (&kept.of, kept.at_part, &kept.answers));
        open.chain(kept).find_map(|(listed, at_part, answers)| {
            if !listed.is(of) {
                return None;
            }
            let copies: Vec<Release> = (answers.releases.iter())
                .filter(|release| release.name.eq_ignore_ascii_case(name))
                .cloned()
                .collect();
            (!copies.is_empty()).then_some((copies, at_part))
        })
    }
}

/// Some id both carry, and it is the same.
pub(crate) fn same_title(a: &ExternalIds, b: &ExternalIds) -> bool {
    a.tmdb_id.is_some() && a.tmdb_id == b.tmdb_id
        || a.tvdb_id.is_some() && a.tvdb_id == b.tvdb_id
        || a.imdb_id.is_some() && a.imdb_id == b.imdb_id
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleListReleasesInput {
    /// A title in the library, with or without a want.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// For one not added.
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default, deserialize_with = "ExternalIds::asked")]
    pub ids: ExternalIds,
    /// The profile it would be added with.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// For one not added. `daily` searches by air date.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// For one not added: what automations would add, taken off.
    #[serde(default)]
    pub tags_removed: Vec<Tag>,
    /// Required for a show: it is listed one season, or one episode, at a time.
    #[serde(default)]
    pub season: Option<u32>,
    /// One episode of `season`.
    #[serde(default)]
    pub episode: Option<u32>,
    /// Answer at once and search on: a `release_list` nudge tells to ask again while `asking`
    /// names a tracker.
    #[serde(default)]
    pub progress: bool,
    /// Ask again after that nudge: the answers as they stand. Any other ask searches the
    /// trackers whose search failed once more.
    #[serde(default)]
    pub follow: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListReleasesOutput {
    /// With `progress`, the trackers still asked: `releases` holds what the others brought.
    pub asking: Vec<IndexerId>,
    /// One row per release name, best first: the one Best would take, the rest it
    /// accepts, then those ruled out.
    pub releases: Vec<ListedRelease>,
    /// Trackers whose search failed: what they have is not listed.
    pub unsearched: Vec<IndexerId>,
    /// What each search asked, and how many releases it brought or why it failed.
    pub terms: Vec<SearchTerms>,
    /// False when nothing asked for is out yet: no tracker was asked, and there is nothing
    /// to pick.
    pub out: bool,
    /// The release a running download holds everything asked for with: a pick replaces it.
    pub running_release: Option<String>,
    /// To tell the person before a pick replaces it: its tracker likely counts that a hit and
    /// run.
    pub hit_and_run: Option<String>,
    /// What is held of what was asked for, as one row scored as the rest. Null when nothing is.
    pub held_file: Option<RankedRelease>,
    /// What set the one Best would take above the rest. For Compare alone.
    #[serde(skip)]
    pub why: Option<ChosenWhy>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedRelease {
    pub name: String,
    /// Its name gives a season and no single episodes: a season pack, or its extras.
    pub pack: bool,
    /// The tracker of the copy a pick fetches; another tracker's copy of the same name is
    /// the same release.
    pub indexer_id: IndexerId,
    pub quality: Quality,
    /// Its whole size.
    pub size: Option<Size>,
    /// A rate, `17.5GB/h`: `size` over the running time of the parts it holds, as the profile
    /// judges it. Null without a size or a known running time.
    pub per_hour: Option<String>,
    pub seeders: Option<u32>,
    /// Its points, ruled out or not. Against a held file, those that count against it: the
    /// score `compared` gives, which leaves out `full_season`, and the tracker's when the
    /// file's is not known.
    pub score: i64,
    /// The one Best would take.
    pub best: bool,
    /// Why the profile or a rule rules it out, in a word or two; null when nothing does.
    /// `Blocked`: its download was canceled, or another picked over it, and a pick may still take it. `Unsure`: its
    /// numbers read as several episodes, and a pick settles it for this one.
    pub ruled_out: Option<String>,
    /// The rule that rules it out, like `min_seeders`; null when no rule does.
    pub rule: Option<String>,
    /// `ruled_out` in full, as the search's judged step says it: `meets no level of hd: …`.
    /// Null when `ruled_out` is null, and for Running and Not wanted.
    pub reason: Option<String>,
    /// A pick may overrule the profile and the rules on seeders, dubs and subtitles, but not a
    /// disc image not placed, other episodes, a release refused before for a fault or a shared
    /// file. Only a person's may take one read as another film or show, or as extras.
    pub pickable: bool,
    /// A held file of a part asked for came from it. False when unknown, as for an adopted
    /// file.
    pub held: bool,
    /// Against each held file it would replace, parts that share a verdict as one. Absent
    /// when it replaces none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schemars(default)]
    pub compared: Vec<Comparison>,
    /// `Level 1, 2160p`, and its facts; none when it meets no level. For Compare alone.
    #[serde(skip)]
    pub level_name: Option<String>,
    #[serde(skip)]
    pub facts: Option<Facts>,
}

/// What a list or a pick judges against.
#[derive(Clone)]
pub(crate) struct Subject {
    pub(crate) title: Title,
    pub(crate) parts: Vec<Part>,
    pub(crate) inputs: DecideInputs,
    /// Parts a running Job holds, but for a Shadow choice's: it fetched nothing, so a pick is
    /// free of it.
    pub(crate) elsewhere: HashSet<PartId>,
    /// The Title's Jobs downloading at Fetch.
    downloading: Vec<job::RunningDownload>,
    /// Read from the store, not only looked up.
    saved: bool,
}

/// A pick [`Engine::choose_pick`] lets through.
pub(crate) struct ChosenPick {
    pub(crate) release: Release,
    /// The Parts it is taken for.
    pub(crate) picked: Vec<Part>,
    /// The Download that holds every Part asked for, which the pick replaces.
    replacing: Option<job::RunningDownload>,
    steps: Vec<NewStepResult>,
}

const RUNNING: &str = "Running";
const DOWNLOAD_RUNNING: &str = "a download is already running for it";
const HOLDS_NONE_ASKED: &str = "it holds no part asked for";

impl Subject {
    /// What Decide judges a pick or a Job for `job_parts` by.
    fn wanted<'a>(
        &'a self,
        read: &'a DecideSettings,
        orders: &'a Orders<'a>,
        pack_for: Option<&'a [PartId]>,
        job_parts: &'a [PartId],
    ) -> Wanted<'a> {
        Wanted {
            title: &self.title,
            languages: &read.languages,
            allow_unchecked_files: read.allow_unchecked_files,
            names: read.names,
            job_parts,
            pack_for,
            parts: &self.parts,
            orders,
            on_disk: &self.inputs.on_disk,
            incomplete: &self.inputs.incomplete,
            sharing: &self.inputs.sharing,
            refused: &self.inputs.refused,
            running: &self.inputs.running,
            holders: &self.inputs.holders,
            uncounted: &self.inputs.uncounted,
            left_out: &self.inputs.left_out,
            same_named: &self.inputs.same_named,
            file_lists: &self.inputs.file_lists,
            in_client: &self.inputs.in_client,
        }
    }

    /// The Parts a pick may bring: those asked for and every one still missing, less the
    /// skipped and those a running Job holds against a pick. One a search holds is missing.
    pub(crate) fn job_parts(&self, asked: &[PartId]) -> Vec<PartId> {
        (self.parts.iter())
            .filter(|part| {
                asked.contains(&part.id)
                    || matches!(part.state, PartState::Missing | PartState::Searching)
            })
            .filter(|part| part.state != PartState::Skipped && !self.elsewhere.contains(&part.id))
            .map(|part| part.id.clone())
            .collect()
    }

    /// Every one of `parts` is held by a running Job that chose its Release.
    fn running(&self, parts: &[PartId]) -> bool {
        !parts.is_empty() && parts.iter().all(|part| self.elsewhere.contains(part))
    }

    /// Frees `asked` from the one Download that holds them all, or several of a season, which a
    /// pick replaces (BEHAVIORS.md 1.24), and answers it. Refused when `name` is its Release.
    fn free_for_pick(
        &mut self,
        asked: &[PartId],
        name: Option<&str>,
    ) -> Result<Option<job::RunningDownload>, OperationError> {
        let mut holding = (self.downloading.iter())
            .filter(|one| one.part_ids.iter().any(|part| asked.contains(part)));
        let (Some(one), None) = (holding.next().cloned(), holding.next()) else {
            return Ok(None);
        };
        let of_asked = |part: &&PartId| asked.contains(part);
        let brings = one.part_ids.iter().filter(of_asked).count();
        // A season's pack beside files held or missing; a lone episode's Download goes on.
        if (brings < asked.len() && brings < 2)
            || self.elsewhere.iter().filter(of_asked).count() > brings
        {
            return Ok(None);
        }
        if let Some(name) = name.filter(|name| one.release_name.eq_ignore_ascii_case(name)) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("{name} cannot be picked: {DOWNLOAD_RUNNING}"),
            ));
        }
        self.elsewhere.retain(|part| !asked.contains(part));
        Ok(Some(one))
    }

    /// The Parts of `asked` the Want covers. Read before [`Self::unskip_asked`].
    fn covered(&self, asked: &[PartId]) -> Vec<PartId> {
        (self.parts.iter())
            .filter(|part| part.state != PartState::Skipped && asked.contains(&part.id))
            .map(|part| part.id.clone())
            .collect()
    }

    /// Parts asked for that the Want leaves out read skipped again, as [`Self::covered`]
    /// read them.
    fn reskip_uncovered(&mut self, asked: &[PartId], covered: &[PartId]) {
        for part in &mut self.parts {
            if asked.contains(&part.id) && !covered.contains(&part.id) {
                part.state = PartState::Skipped;
            }
        }
    }

    /// Parts asked for that the Want leaves out read missing: a pick asks for them.
    pub(crate) fn unskip_asked(&mut self, asked: &[PartId]) {
        for part in &mut self.parts {
            if part.state == PartState::Skipped && asked.contains(&part.id) {
                part.state = PartState::Missing;
            }
        }
    }

    /// The Parts a pick of `name` asks for, and those its search asks by: what the list it was
    /// picked from was for ([`Kept::at_part`]), else what [`named`] reads. Read from the season
    /// and episode, as the list can be older than the stored Title.
    fn asked_by_pick(
        &self,
        name: &str,
        at_part: Option<AtPart>,
    ) -> Result<(Vec<PartId>, Vec<PartId>), OperationError> {
        if let Some((season, episode)) = at_part {
            let asked = asked(&self.title, &self.parts, season, episode)?;
            if !asked.is_empty() {
                return Ok((asked.clone(), asked));
            }
        }
        named(&self.title, &self.parts, &self.inputs.orders, name)
    }

    pub(crate) fn of(&self, ids: &[PartId]) -> Vec<Part> {
        (self.parts.iter())
            .filter(|part| ids.contains(&part.id))
            .cloned()
            .collect()
    }
}

/// The Parts asked for by season and episode: a film's one, a season's, or one episode.
/// Empty for a season the source lists nothing of yet.
fn asked(
    title: &Title,
    parts: &[Part],
    season: Option<u32>,
    episode: Option<u32>,
) -> Result<Vec<PartId>, OperationError> {
    let invalid = |message: &str| OperationError::new(ErrorKind::InvalidInput, message);
    let picked: Vec<PartId> = match (title.kind.is_show(), season, episode) {
        (false, None, None) => parts.iter().map(|part| part.id.clone()).collect(),
        (false, ..) => return Err(invalid("a film has no season or episode")),
        (true, None, _) => return Err(invalid("give the season: a show is listed by season")),
        (true, Some(season), episode) => (parts.iter())
            .filter(|part| part.season == Some(season))
            .filter(|part| episode.is_none() || part.number == episode)
            .map(|part| part.id.clone())
            .collect(),
    };
    Ok(picked)
}

/// Refuses a pick of `name` for what is marked for cleanup. One that names nothing the Title has
/// passes: taking it says why it cannot.
pub(crate) fn refuse_marked(
    connection: &rusqlite::Connection,
    title_id: &TitleId,
    name: &str,
) -> Result<(), StoreError> {
    let title = want::title(connection, title_id)?;
    let parts = want::parts(connection, title_id)?;
    let orders = want::orders(connection, title_id)?;
    let Ok((asked, _)) = named(&title, &parts, &orders, name) else {
        return Ok(());
    };
    let seasons: BTreeSet<Option<u32>> = (parts.iter())
        .filter(|part| asked.contains(&part.id))
        .map(|part| part.season)
        .collect();
    cleanup::refuse_marked(connection, title_id, seasons)
}

/// Whether one of `asked` is out (`part::is_out`), so a Release can exist. An unsaved
/// Subject's states are made up for the pick, so only its dates count.
fn any_out(subject: &Subject, asked: &[PartId]) -> bool {
    let today = date::today();
    let film_year = ReleaseDates::film_year(subject.title.kind, subject.title.year);
    (subject.parts.iter())
        .filter(|part| asked.contains(&part.id))
        .any(|part| {
            let state = subject.saved.then_some(part.state);
            part::is_out(part, &subject.parts, film_year, state, &today)
        })
}

/// The Parts a Release's name gives, read as Decide reads it, or every Part when it names none;
/// and the Parts its search asks by. An Unsure name gives every Part one of its readings is.
/// Skipped Parts count: a pick asks for them (`want::ask_pick`). A season pack is read as Decide
/// reads it (`decide::pack_parts`), the Parts the Want covers standing in for the Job's, and
/// searched by its own number, which the Tracker lists it under. A name for a season or episode
/// the Title lacks is refused: it is a mistake, not a Release that is not out yet.
fn named(
    title: &Title,
    parts: &[Part],
    orders: &[EpisodeOrder],
    name: &str,
) -> Result<(Vec<PartId>, Vec<PartId>), OperationError> {
    let parsed = bowerbird_profiles::parser::for_kind(title.kind).parse(name);
    let names_none = parsed.seasons.is_empty()
        && parsed.numbers.is_empty()
        && parsed.absolute_numbers.is_empty()
        && parsed.air_date.is_none();
    let ids = |parts: Vec<&Part>| -> Vec<PartId> { parts.iter().map(|p| p.id.clone()).collect() };
    let (named, search) = if names_none {
        let all = ids(parts.iter().collect());
        (all.clone(), all)
    } else if parsed.extras {
        // It names no episode, only the seasons a person may pick it for.
        let of_season = |part: &&Part| part.season.is_some_and(|s| parsed.seasons.contains(&s));
        let season = ids(parts.iter().filter(of_season).collect());
        (season.clone(), season)
    } else {
        let orders = Orders::new(orders, parts);
        let (named, search) = match decide::named(&parsed, None, parts, &orders, &[]) {
            Named::Parts(named) => (named.clone(), named),
            Named::Unsure(readings) => {
                let named: Vec<&Part> = readings.iter().filter_map(Reading::part).collect();
                (named.clone(), named)
            }
            Named::NoPart => (Vec::new(), Vec::new()),
            // No aired season has the number: refused, as a season the Title lacks.
            Named::Pack { aired, .. } if aired.is_empty() => (Vec::new(), Vec::new()),
            Named::Pack { aired, other } => {
                let covered = |part: &Part| part.state != PartState::Skipped;
                let read = decide::pack_parts(&aired, &other, covered, |_| false).read_for;
                let named = if read.is_empty() { aired.clone() } else { read };
                (named, aired)
            }
        };
        (ids(named), ids(search))
    };
    if named.is_empty() {
        return Err(OperationError::new(
            ErrorKind::NotFound,
            format!(
                "{name} names no season or episode {} has: check the season and episode",
                title.name
            ),
        ));
    }
    Ok((named, search))
}

/// Why a pick for `parts` may not overrule it, in a word or two. A person who knows better
/// takes one read as another Title or as extras. An agent may not: it reads the same name
/// Bowerbird did, so it knows no better (principle B11).
fn not_pickable(
    judged: &Judged,
    subject: &Subject,
    parts: &[PartId],
    by_person: bool,
) -> Option<&'static str> {
    // `rule_words` holds each Rule's words. Placement would refuse a disc image.
    let never: &[&str] = if by_person {
        &[REJECT_DISC]
    } else {
        &[TITLE_MATCH, REJECT_EXTRAS, REJECT_DISC]
    };
    for rule in never {
        if (judged.decision.as_ref()).is_some_and(|d| d.rejects(rule)) {
            return Some(RuledOut::Rules.short(Some(rule)));
        }
    }
    if unread_refusal(judged, subject, parts).is_some() {
        return Some(RuledOut::Refused.short(None));
    }
    match judged.ruled_out {
        Some(why @ RuledOut::Parts) => return Some(why.short(None)),
        Some(why @ RuledOut::Refused) if !refusals_overruled(judged, subject) => {
            return Some(why.short(None));
        }
        _ => {}
    }
    // Replacing a file that also holds an episode the pick leaves out would lose that one.
    let shared = parts.iter().any(|part| {
        (subject.inputs.sharing.get(part))
            .is_some_and(|others| others.iter().any(|other| !parts.contains(other)))
    });
    shared.then_some("Shared file")
}

/// It holds nothing of this Title by its name: another Title's, or extras.
fn is_whole_refused(judged: &Judged) -> bool {
    (judged.decision.as_ref()).is_some_and(ChainDecision::rejects_whole)
}

/// The Refusal for `parts` that Decide did not read, as it reads nothing more of a Release of
/// another Title or of extras. None for one a pick overrules.
fn unread_refusal<'a>(
    judged: &Judged,
    subject: &'a Subject,
    parts: &[PartId],
) -> Option<&'a Refused> {
    if !is_whole_refused(judged) {
        return None;
    }
    (parts.iter())
        .filter_map(|part| subject.inputs.refused.get(part))
        .flatten()
        .find(|refused| refused.is(&judged.release) && !refused.overruled_by_pick())
}

/// Refused only because a person canceled its Download or picked another over it, for every
/// Part it holds.
fn blocked(judged: &Judged, subject: &Subject) -> bool {
    every_refusal(judged, subject, |refused| refused.blocked)
}

/// Refused only for what a pick overrules, for every Part it holds.
fn refusals_overruled(judged: &Judged, subject: &Subject) -> bool {
    every_refusal(judged, subject, Refused::overruled_by_pick)
}

fn every_refusal(judged: &Judged, subject: &Subject, is: impl Fn(&Refused) -> bool) -> bool {
    let mut refusals = (judged.held.iter())
        .filter_map(|part| subject.inputs.refused.get(part))
        .flatten()
        .filter(|refused| refused.is(&judged.release))
        .peekable();
    refusals.peek().is_some() && refusals.all(is)
}

/// The first Rule that rejects it, when Rules rule it out.
pub(crate) fn ruling_rule(judged: &Judged) -> Option<&str> {
    if judged.ruled_out != Some(RuledOut::Rules) {
        return None;
    }
    (judged.decision.iter())
        .flat_map(|decision| decision.rejections())
        .next()
        .map(|rejection| rejection.rule.as_str())
}

/// Why the Profile or a Rule rules it out, in a word or two.
pub(crate) fn ruled_out_words(judged: &Judged, subject: &Subject) -> Option<String> {
    let ruled_out = judged.ruled_out?;
    let words = match ruled_out {
        RuledOut::NotUpgrade if judged.held_file() => SAME_FILE,
        RuledOut::NotUpgrade if judged.maybe_held() => SAME_FILE_ASKED,
        // Only a pick tells a cancel from other Refusals: it may still take a blocked one.
        RuledOut::Refused if blocked(judged, subject) => "Blocked",
        RuledOut::NoLevel => {
            return Some(
                judged
                    .unmet
                    .map_or_else(|| ruled_out.short(None).to_owned(), Unmet::short),
            );
        }
        RuledOut::Rules => {
            let rule = ruling_rule(judged);
            // The row names the language nowhere else; `audio` reads it as the reason, not a fact.
            if rule == Some(bowerbird_profiles::LANGUAGES) {
                return Some(format!("{} audio", languages_words(&judged.audio)));
            }
            ruled_out.short(rule)
        }
        _ => ruled_out.short(None),
    };
    Some(words.to_owned())
}

/// What Decide reads of the `engine` settings for a Title.
pub(crate) struct DecideSettings {
    pub(crate) languages: Languages,
    pub(crate) allow_unchecked_files: bool,
    pub(crate) names: NameChecks,
}

/// What Decide ranks a Title's Releases by besides its Profile.
pub(crate) struct RankedBy {
    pub(crate) order: TrackerOrder,
    pub(crate) read: DecideSettings,
    pub(crate) used: HashSet<IndexerId>,
}

/// Every Release judged as Decide would for `job_parts`, a season pack read for `asked`
/// (`Wanted::pack_for`), and the index of the one it takes.
pub(crate) fn judge(
    subject: &Subject,
    profile: &CompiledProfile,
    by: &RankedBy,
    asked: &[PartId],
    job_parts: &[PartId],
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    judge_for(subject, profile, by, Some(asked), job_parts, releases)
}

/// [`judge`] as a Job for `job_parts` judges what its own search found.
pub(crate) fn judge_as_job(
    subject: &Subject,
    profile: &CompiledProfile,
    by: &RankedBy,
    job_parts: &[PartId],
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    judge_for(subject, profile, by, None, job_parts, releases)
}

fn judge_for(
    subject: &Subject,
    profile: &CompiledProfile,
    by: &RankedBy,
    pack_for: Option<&[PartId]>,
    job_parts: &[PartId],
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    let order = &by.order;
    let orders = Orders::new(&subject.inputs.orders, &subject.parts);
    let wanted = subject.wanted(&by.read, &orders, pack_for, job_parts);
    let parser = bowerbird_profiles::parser::for_kind(subject.title.kind);
    let (judged, best) = decide::decide(parser, profile, &wanted, order, &by.used, releases);
    let mut sequence: Vec<usize> = (0..judged.len()).collect();
    // Best first, then the rest Decide accepts, then those ruled out, each by Decide's rank.
    sequence.sort_by_key(|&index| {
        let one = &judged[index];
        (
            Some(index) != best.map(|(best, _)| best),
            one.outcome != StepOutcome::Accepted,
            std::cmp::Reverse(one.rank()),
        )
    });
    let mut sorted: Vec<Option<Judged>> = judged.into_iter().map(Some).collect();
    let judged: Vec<Judged> = sequence
        .into_iter()
        .filter_map(|index| sorted[index].take())
        .collect();
    let best = best.map(|_| 0);
    (judged, best)
}

/// The Parts a pick of `judged` brings: those its name holds among `job_parts`. Else why
/// it brings none. A pick for `asked` settles an Unsure name as the reading among them, and
/// reads a season pack for `asked`, as Decide reads one for a Job. Extras name no episode, so
/// a pick says they are those of `asked` in their season, or all of it when `asked` is empty.
fn pick_parts(
    subject: &Subject,
    judged: &Judged,
    asked: &[PartId],
    job_parts: &[PartId],
) -> Result<Vec<PartId>, String> {
    let parsed =
        bowerbird_profiles::parser::for_kind(subject.title.kind).parse_release(&judged.release);
    if parsed.extras {
        let (title, orders) = (&subject.title, &subject.inputs.orders);
        let parts: Vec<PartId> = named(title, &subject.parts, orders, &judged.release.name)
            .map_err(|error| error.message)?
            .0
            .into_iter()
            .filter(|part| asked.is_empty() || asked.contains(part))
            .filter(|part| job_parts.contains(part))
            .collect();
        return if parts.is_empty() {
            Err(HOLDS_NONE_ASKED.to_owned())
        } else {
            Ok(parts)
        };
    }
    let orders = Orders::new(&subject.inputs.orders, &subject.parts);
    let published_at = judged.release.published_at.as_deref();
    let named = decide::named(&parsed, published_at, &subject.parts, &orders, asked);
    let parts: Vec<PartId> = decide::held(
        &parsed,
        &named,
        job_parts,
        Some(asked),
        &subject.parts,
        &subject.inputs.holders,
        &subject.inputs.uncounted,
        &subject.inputs.left_out,
    )
    .map_err(|(_, reason)| reason)?
    .held
    .into_iter()
    .filter(|part| job_parts.contains(part))
    .collect();
    if parts.is_empty() {
        return Err(HOLDS_NONE_ASKED.to_owned());
    }
    Ok(parts)
}

/// Whether a pick, `by_person` or by an agent, may take one of `releases` for `asked`.
fn any_pickable(
    engine: &Engine,
    subject: &Subject,
    profile: &CompiledProfile,
    asked: &[PartId],
    releases: Vec<Release>,
    by_person: bool,
) -> bool {
    let job_parts = subject.job_parts(asked);
    let by = engine.ranked_by(&subject.title);
    let (judged, _) = judge(subject, profile, &by, asked, &job_parts, releases);
    judged
        .iter()
        .any(|one| pickable(one, subject, asked, &job_parts, by_person))
}

/// Whether a pick for `asked` may take `one`: it brings one of `job_parts` and nothing rules
/// it out.
fn pickable(
    one: &Judged,
    subject: &Subject,
    asked: &[PartId],
    job_parts: &[PartId],
    by_person: bool,
) -> bool {
    pick_parts(subject, one, asked, job_parts)
        .is_ok_and(|parts| not_pickable(one, subject, &parts, by_person).is_none())
}

/// The `job_parts` Best is judged for: a better release of an episode the Want leaves out
/// must not read Best. None when a running Job holds every covered Part asked: no Best.
fn own_parts(job_parts: &[PartId], asked: &[PartId], covered: &[PartId]) -> Option<Vec<PartId>> {
    if covered.is_empty() {
        return Some(job_parts.to_vec());
    }
    let own: Vec<PartId> = (job_parts.iter())
        .filter(|part| covered.contains(part) || !asked.contains(part))
        .cloned()
        .collect();
    own.iter().any(|part| asked.contains(part)).then_some(own)
}

/// Whether its name gives a season and no single episodes.
fn is_pack(subject: &Subject, release: &Release) -> bool {
    let parsed = bowerbird_profiles::parser::for_kind(subject.title.kind).parse_release(release);
    if parsed.extras {
        return !parsed.seasons.is_empty();
    }
    let orders = Orders::new(&subject.inputs.orders, &subject.parts);
    let published_at = release.published_at.as_deref();
    let named = decide::named(&parsed, published_at, &subject.parts, &orders, &[]);
    matches!(named, Named::Pack { .. })
}

/// Whether its name gives a Part a running Job holds.
fn holds_running(subject: &Subject, judged: &Judged, asked: &[PartId]) -> bool {
    if subject.elsewhere.is_empty() {
        return false;
    }
    let parsed =
        bowerbird_profiles::parser::for_kind(subject.title.kind).parse_release(&judged.release);
    let orders = Orders::new(&subject.inputs.orders, &subject.parts);
    let published_at = judged.release.published_at.as_deref();
    let named: Vec<&Part> =
        match decide::named(&parsed, published_at, &subject.parts, &orders, asked) {
            Named::Parts(parts) => parts,
            Named::Unsure(readings) => readings.iter().filter_map(Reading::part).collect(),
            Named::Pack { .. } | Named::NoPart => Vec::new(),
        };
    (named.into_iter()).any(|part| subject.elsewhere.contains(&part.id))
}

/// The copy of `name` a pick takes for `asked`, best ranked first, and the Parts it brings.
fn chosen(
    engine: &Engine,
    subject: &Subject,
    profile: &CompiledProfile,
    asked: &[PartId],
    copies: Vec<Release>,
    name: &str,
    by_person: bool,
) -> Result<(Judged, Vec<PartId>), OperationError> {
    let orders = &subject.inputs.orders;
    if let Ok((named, _)) = named(&subject.title, &subject.parts, orders, name)
        && subject.running(&named)
    {
        return Err(OperationError::new(
            ErrorKind::Conflict,
            format!("{name} cannot be picked: {DOWNLOAD_RUNNING}"),
        ));
    }
    let job_parts = subject.job_parts(asked);
    // A copy from a Tracker now off or not used for the Title is left out.
    let by = engine.ranked_by(&subject.title);
    let (judged, _) = judge(subject, profile, &by, asked, &job_parts, copies);
    if judged.is_empty() {
        return Err(OperationError::new(
            ErrorKind::NotFound,
            format!("no tracker lists {name} for {} now", subject.title.name),
        ));
    }
    let mut why_not = None;
    for one in judged {
        let parts = pick_parts(subject, &one, asked, &job_parts);
        let held = parts.as_deref().unwrap_or_default();
        match (not_pickable(&one, subject, held, by_person), parts) {
            (Some(why), _) => {
                why_not.get_or_insert(format!("{why}: {}", one.reason));
            }
            (None, Err(why)) => {
                why_not.get_or_insert(why);
            }
            (None, Ok(parts)) => return Ok((one, parts)),
        }
    }
    Err(OperationError::new(
        ErrorKind::Conflict,
        format!("{name} cannot be picked: {}", why_not.unwrap_or_default()),
    ))
}

/// The Release's score as its comparison gives it, so a row never shows two (4.54).
fn listed_score(judged: &Judged) -> i64 {
    (judged
        .against()
        .and_then(|compared| compared.release.score.as_ref()))
    .map_or(judged.score.total, |score| score.total)
}

/// What `release_explain` serves of Decide's `judged`: against a held file, the one it does
/// not better when that refuses it, else the first it betters.
fn decided(judged: Judged) -> Decided {
    Decided {
        quality: judged.quality,
        measured: judged.measured,
        upgrade: judged.against().cloned(),
        // With no Rule read, Decide ruled it out before them.
        turned_down: (judged.ruled_out)
            .filter(|_| judged.decision.is_none())
            .map(|by| (by, judged.reason)),
    }
}

/// A stored Title as a list or a pick judges against it, each file the one held at `held_at`,
/// RFC 3339, when given.
pub(crate) fn stored(
    c: &rusqlite::Connection,
    title_id: &TitleId,
    held_at: Option<&str>,
) -> Result<Subject, StoreError> {
    let title = want::title(c, title_id)?;
    let parts = want::parts(c, title_id)?;
    let mut inputs = decide_inputs_at(c, &parts, held_at)?;
    if title.removed {
        // Its episodes are out because it is, not left out by anybody.
        inputs.left_out.clear();
    }
    for part_id in job::shadow_parts(c, &title.id)? {
        inputs.holders.remove(&part_id);
    }
    // A Job that has not chosen gives its Parts to a pick (`job::start_picked`).
    let elsewhere = (inputs.holders.iter())
        .filter(|(_, holder)| **holder == Holder::Chosen)
        .map(|(part_id, _)| part_id.clone())
        .collect();
    let downloading = job::downloading(c, &title.id)?;
    Ok(Subject {
        title,
        parts,
        inputs,
        elsewhere,
        downloading,
        saved: true,
    })
}

/// `release_explain`'s reader of a stored Title: each Release judged by Decide as a pick by
/// its name ([`chosen`]) judges it.
pub fn decide_of(
    store: Store,
    settings: Live<EngineSettings>,
    storage: Live<crate::StorageSettings>,
    matching: Live<MatchingSettings>,
    indexers: Arc<Indexers>,
    profiles: Profiles,
) -> DecideOf {
    Arc::new(move |title_id, profile_id, offered| {
        let (store, settings) = (store.clone(), settings.get());
        let allow_unchecked_files = storage.get().allow_unchecked_files;
        let names = matching.get().names();
        let (indexers, profiles) = (Arc::clone(&indexers), profiles.clone());
        Box::pin(async move {
            let profile = profiles.compiled(&profile_id)?;
            let subject = store.call(move |c| stored(c, &title_id, None)).await?;
            let order = decide::tracker_order(indexers.as_ref(), &subject.title);
            let at = DecideSettings {
                languages: Languages::new(&settings.languages, &subject.title),
                allow_unchecked_files,
                names,
            };
            // Parses and judges every Release: CPU work.
            let judging = move || explained(subject, &profile, &order, at, offered);
            bowerbird_core::blocking(judging).await
        })
    })
}

/// [`decide_of`]'s judging of `offered`.
fn explained(
    mut subject: Subject,
    profile: &CompiledProfile,
    order: &TrackerOrder,
    read: DecideSettings,
    offered: Vec<Release>,
) -> Vec<Decided> {
    let parser = bowerbird_profiles::parser::for_kind(subject.title.kind);
    // A running Download does not change what Decide makes of a Release: the Parts it holds
    // are judged as the Job's own.
    subject.elsewhere.clear();
    let stored = subject.parts.clone();
    let mut decided = Vec::with_capacity(offered.len());
    for release in offered {
        let orders = &subject.inputs.orders;
        let asked = named(&subject.title, &stored, orders, &release.name)
            .map(|(named, _)| named)
            .unwrap_or_default();
        subject.parts.clone_from(&stored);
        subject.unskip_asked(&asked);
        let job_parts = subject.job_parts(&asked);
        let orders = Orders::new(&subject.inputs.orders, &subject.parts);
        let wanted = subject.wanted(&read, &orders, Some(&asked), &job_parts);
        let judged =
            decide::judge_offered(parser, profile, &wanted, order, release, ListedBy::Nobody);
        decided.push(self::decided(judged));
    }
    decided
}

impl Engine {
    /// What Decide ranks `title`'s Releases by now.
    pub(crate) fn ranked_by(&self, title: &Title) -> RankedBy {
        let indexers = self.inner.plugins.indexers.as_ref();
        RankedBy {
            order: decide::tracker_order(indexers, title),
            read: DecideSettings {
                languages: self.languages(title),
                allow_unchecked_files: self.allow_unchecked_files(),
                names: self.name_checks(),
            },
            used: decide::used(indexers, title),
        }
    }

    /// [`decide_of`] over this Engine's store, settings, Trackers and Profiles.
    pub fn decide_of(&self) -> DecideOf {
        decide_of(
            self.inner.store.clone(),
            self.inner.settings.clone(),
            self.inner.storage.clone(),
            self.inner.matching.clone(),
            Arc::clone(&self.inner.plugins.indexers),
            self.inner.plugins.profiles.clone(),
        )
    }

    /// [`TitleListReleasesInput`]: searches every Tracker once and keeps the answers for a pick.
    pub(crate) async fn title_list_releases(
        &self,
        caller: &Caller,
        input: TitleListReleasesInput,
    ) -> Result<TitleListReleasesOutput, OperationError> {
        // BEHAVIORS.md 1.2: Choose asks no Tracker for a Want not matched.
        if let Some(title_id) = input.title_id.clone() {
            let id = title_id.clone();
            if (self.inner.store)
                .call(move |c| want::is_not_matched(c, &id))
                .await?
            {
                return Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!("the want of {title_id} is not matched"),
                )
                .with_hint("title_update's match_ids matches it"));
            }
        }
        self.list_releases(Some(caller), input, None).await
    }

    /// `title_list_releases` for a stored Title, each Part judged against the file it held at
    /// `at`, Unix seconds: none where it held none then. A Title with no Profile is
    /// refused, as no caller's New Want Profile stands in.
    pub async fn list_releases_held_at(
        &self,
        input: TitleListReleasesInput,
        at: i64,
    ) -> Result<TitleListReleasesOutput, OperationError> {
        self.list_releases(None, input, Some(date::timestamp(at)))
            .await
    }

    async fn list_releases(
        &self,
        caller: Option<&Caller>,
        input: TitleListReleasesInput,
        held_at: Option<String>,
    ) -> Result<TitleListReleasesOutput, OperationError> {
        let by_person = caller.is_some_and(Caller::is_person);
        let (mut subject, asked, covered, out, profile_id) = match (input.title_id, input.kind) {
            (Some(title_id), None) => {
                let mut subject = self.stored_at(title_id, held_at).await?;
                let asked = asked(&subject.title, &subject.parts, input.season, input.episode)?;
                // Before unskipping: a Part read missing for the pick is not out by that.
                let out = any_out(&subject, &asked);
                let covered = subject.covered(&asked);
                subject.unskip_asked(&asked);
                let profile_id = self.profile_of(&subject.title, caller).await?;
                (subject, asked, covered, out, profile_id)
            }
            (None, Some(kind)) => {
                let profile_id = input.profile_id.clone().ok_or_else(|| {
                    OperationError::new(ErrorKind::InvalidInput, "give profile_id")
                })?;
                let (season, episode) = (input.season, input.episode);
                let mut subject = self
                    .unsaved(
                        kind,
                        &input.ids,
                        (&input.tags, &input.tags_removed),
                        |part| {
                            (season.is_none() || part.season == season)
                                && (episode.is_none() || part.number == episode)
                        },
                    )
                    .await?;
                let asked = asked(&subject.title, &subject.parts, season, episode)?;
                let out = any_out(&subject, &asked);
                // `unsaved` reads a Title Bowerbird has from the store, skipped Parts too.
                let covered = subject.covered(&asked);
                subject.unskip_asked(&asked);
                (subject, asked, covered, out, profile_id)
            }
            _ => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "give title_id, or kind and ids",
                ));
            }
        };
        // BEHAVIORS.md 2.10: Lock stops Bowerbird's own upgrades, and here a person asks.
        if caller.is_some() {
            subject.title.locked = false;
        }
        let profile = self.inner.plugins.profiles.compiled(&profile_id)?;
        if !out {
            return Ok(TitleListReleasesOutput {
                asking: Vec::new(),
                releases: Vec::new(),
                unsearched: Vec::new(),
                terms: Vec::new(),
                out: false,
                running_release: None,
                hit_and_run: None,
                held_file: None,
                why: None,
            });
        }
        let replaced = subject.free_for_pick(&asked, None)?;
        let running_release = replaced.as_ref().map(|one| one.release_name.clone());
        if subject.running(&asked) {
            return Err(OperationError::new(ErrorKind::Conflict, DOWNLOAD_RUNNING));
        }
        // One Part of a running pack is taken from it, and the rest goes on.
        let hit_and_run = match &replaced {
            Some(one) if one.stops_for(&asked) => {
                let (lines, job_id) = (self.hit_and_runs(), one.job_id.clone());
                (self.inner.store)
                    .call(move |c| lines.of(c, &job_id))
                    .await?
            }
            _ => None,
        };
        let job_parts = subject.job_parts(&asked);
        let at_part = (input.season, input.episode);
        let of = ListOf::of(&subject);
        // Judged again, under another Profile say, the list asks no Tracker twice.
        let mut lists = self.inner.pick_lists.lock().await;
        // An open search answers before the kept list it searches again for.
        let kept = if input.progress && lists.is_open(&of, at_part) {
            None
        } else {
            lists.answers(&of, at_part)
        };
        // A failed search is no answer: a person who asks anew has that Tracker asked anew.
        let again: BTreeSet<IndexerId> = match &kept {
            Some(kept) if !input.follow => {
                let trackers = self.searched_trackers(&subject.title);
                (kept.unsearched.iter())
                    .filter(|id| trackers.contains(*id))
                    .cloned()
                    .collect()
            }
            _ => BTreeSet::new(),
        };
        let (answers, asking) = match kept {
            Some(kept) if again.is_empty() => (Some(kept), None),
            Some(kept) => (None, Some((kept.of_answered(), again))),
            None => (None, None),
        };
        let (answers, still_asked) = if answers.is_none() && input.progress {
            let so_far = match lists.so_far(&of, at_part)? {
                Some(so_far) => so_far,
                None => {
                    self.check_searchable(&subject.title)?;
                    let so_far = match &asking {
                        Some((kept, again)) => SoFar {
                            asking: again.clone(),
                            answers: kept.clone(),
                        },
                        None => SoFar {
                            asking: self.searched_trackers(&subject.title),
                            answers: Answers::none(),
                        },
                    };
                    let list = lists.open(of.clone(), at_part, so_far.clone());
                    self.search_open(list, subject.clone(), asked.clone(), asking.clone());
                    so_far
                }
            };
            (Some(so_far.answers), so_far.asking)
        } else {
            (answers, BTreeSet::new())
        };
        drop(lists);
        let Answers {
            releases,
            unsearched,
            terms,
            ..
        } = match answers {
            Some(answers) => answers,
            None => {
                let answers = self.ask_trackers(&subject, &asked, None, asking).await?;
                self.inner.pick_lists.lock().await.keep(Kept {
                    of,
                    at_part: Some(at_part),
                    answers: answers.clone(),
                });
                answers
            }
        };
        let held_from = self.held_from(&subject, &asked).await?;
        let by = self.ranked_by(&subject.title);
        // CPU work: a list can hold thousands.
        let judging = blocking(move || {
            // Best is judged for the Want's own Parts: a season list for a one-episode Want
            // marks no other episode Best. Pickable is judged for every Part asked (4.8).
            let own = own_parts(&job_parts, &asked, &covered);
            let best_for = own.as_deref().unwrap_or(&job_parts);
            let narrowed = own.as_ref().is_some_and(|own| *own != job_parts);
            // As Decide judges the Want: a pack holding an episode it leaves out is not Best (4.4).
            if narrowed {
                subject.reskip_uncovered(&asked, &covered);
            }
            let (judged, best) = judge(&subject, &profile, &by, &asked, best_for, releases.clone());
            subject.unskip_asked(&asked);
            let best = best.filter(|_| own.is_some());
            let why = best.map(|best| {
                let (decided_by, acceptable, _) = decide::decided(&judged, best);
                ChosenWhy {
                    decided_by: decided_by.into(),
                    acceptable,
                }
            });
            let whole =
                narrowed.then(|| judge(&subject, &profile, &by, &asked, &job_parts, releases).0);
            let mut rows: Vec<ListedRelease> = Vec::new();
            for (index, one) in judged.iter().enumerate() {
                if rows
                    .iter()
                    .any(|row| row.name.eq_ignore_ascii_case(&one.release.name))
                {
                    continue;
                }
                let verdict = (whole.iter().flatten())
                    .find(|other| {
                        other.release.name == one.release.name
                            && other.release.indexer_id == one.release.indexer_id
                    })
                    .unwrap_or(one);
                let parts = pick_parts(&subject, verdict, &asked, &job_parts);
                let pickable = parts
                    .as_ref()
                    .is_ok_and(|parts| not_pickable(verdict, &subject, parts, by_person).is_none());
                let refusal = (parts.as_ref().ok())
                    .filter(|_| by_person)
                    .and_then(|parts| unread_refusal(verdict, &subject, parts));
                let parts_out = parts.is_err() || verdict.ruled_out == Some(RuledOut::Parts);
                let wanted = covered.is_empty()
                    || parts.is_ok_and(|parts| {
                        (parts.iter()).any(|part| covered.contains(part) || !asked.contains(part))
                    });
                let replaced = (replaced.as_ref())
                    .is_some_and(|held| held.release_name.eq_ignore_ascii_case(&one.release.name));
                let pickable = pickable && !replaced;
                let running =
                    replaced || (!pickable && parts_out && holds_running(&subject, one, &asked));
                let (ruled_out, reason, rule) = if running {
                    (Some(RUNNING.to_owned()), None, None)
                } else if let Some(refusal) = refusal {
                    let words = RuledOut::Refused.short(None).to_owned();
                    let reason = format!("refused before: {}", refusal.reason);
                    (Some(words), Some(reason), None)
                } else if pickable && !wanted && !is_whole_refused(verdict) {
                    (Some("Not wanted".to_owned()), None, None)
                } else {
                    // Pickable for every Part asked, it still says why the Want passes it over.
                    let shown = if verdict.ruled_out.is_none()
                        && one.ruled_out == Some(RuledOut::LeftOut)
                    {
                        one
                    } else {
                        verdict
                    };
                    let words = ruled_out_words(shown, &subject);
                    let reason = words.is_some().then(|| shown.reason.clone());
                    (words, reason, ruling_rule(shown).map(str::to_owned))
                };
                rows.push(ListedRelease {
                    name: one.release.name.clone(),
                    pack: is_pack(&subject, &one.release),
                    indexer_id: one.release.indexer_id.clone(),
                    quality: one.quality,
                    size: one.release.bytes.map(Size::measured),
                    per_hour: (verdict.measured.bytes_per_hour())
                        .filter(|_| !verdict.measured.running.assumed)
                        .map(|bytes| profile.per_hour(verdict.level(), bytes)),
                    seeders: one.release.seeders,
                    score: listed_score(verdict),
                    best: best == Some(index),
                    ruled_out,
                    rule,
                    reason,
                    pickable,
                    held: one.held_file()
                        || (held_from.iter())
                            .any(|name| name.eq_ignore_ascii_case(&one.release.name)),
                    compared: verdict.compared.clone(),
                    level_name: verdict.fit.map(|fit| profile.level_name(fit.level)),
                    facts: verdict.facts(&profile),
                });
            }
            (rows, why, subject, asked, (profile, by))
        });
        let (rows, why, subject, asked, judged_by) = judging.await?;
        let held_file = if subject.saved {
            (self.held(&subject.title, asked, judged_by).await?).map(|(row, _)| row)
        } else {
            None
        };
        Ok(TitleListReleasesOutput {
            asking: still_asked.into_iter().collect(),
            releases: rows,
            unsearched,
            terms,
            out: true,
            running_release,
            hit_and_run,
            held_file,
            why,
        })
    }

    /// Takes the Release named for the Title, from the newest list still good, else from
    /// one more search: the Title's Want is asked for its Parts (`want::ask_pick`), its Job
    /// starts at Fetch, and its Parts are marked picked. `caller` judges a Title with no
    /// Profile under their New Want Profile. Answers the Job and the episodes the ask
    /// widened the Want by.
    pub(crate) async fn pick(
        &self,
        title_id: TitleId,
        name: String,
        caller: &Caller,
    ) -> Result<(Job, Vec<PartNumber>), OperationError> {
        let (id, named) = (title_id.clone(), name.clone());
        // Before a Tracker is asked.
        (self.inner.store)
            .read(move |c| refuse_marked(c, &id, &named))
            .await?;
        let chosen = self.choose_pick(&title_id, name, caller).await?;
        self.take_pick(title_id, chosen, caller).await
    }

    /// The running Download a pick of `name` stops, with its Parts: one it takes every Part
    /// from. Asks no Tracker.
    pub(crate) async fn stopped_by_pick(
        &self,
        title_id: &TitleId,
        name: &str,
    ) -> Result<Option<(job::RunningDownload, Vec<Part>)>, OperationError> {
        let mut subject = self.stored(title_id.clone()).await?;
        let orders = &subject.inputs.orders;
        let (asked, _) = named(&subject.title, &subject.parts, orders, name)?;
        Ok(match subject.free_for_pick(&asked, Some(name))? {
            Some(one) if one.stops_for(&asked) => {
                let parts = subject.of(&one.part_ids);
                Some((one, parts))
            }
            _ => None,
        })
    }

    /// What [`Engine::pick`] checks before it writes: the Release, and why it may be taken.
    pub(crate) async fn choose_pick(
        &self,
        title_id: &TitleId,
        name: String,
        caller: &Caller,
    ) -> Result<ChosenPick, OperationError> {
        self.check_placeable(title_id).await?;
        let mut subject = self.stored(title_id.clone()).await?;
        if subject.title.removed {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("{} is removed from the library", subject.title.name),
            ));
        }
        // As the list judged it.
        subject.title.locked = false;
        let of = ListOf::of(&subject);
        let kept = self.inner.pick_lists.lock().await.copies(&of, &name);
        let (copies, at_part) = kept.unzip();
        let (asked, search) = subject.asked_by_pick(&name, at_part.flatten())?;
        // Before `chosen`: `job_parts` leaves Skipped Parts out.
        subject.unskip_asked(&asked);
        let copies = match copies {
            Some(copies) => copies,
            None => self.search_copies(&subject, &search, &name).await?.0,
        };
        let profile_id = self.profile_of(&subject.title, Some(caller)).await?;
        let profile = self.inner.plugins.profiles.compiled(&profile_id)?;
        let replacing = subject.free_for_pick(&asked, Some(&name))?;
        let by_person = caller.is_person();
        let (chosen, parts) = chosen(self, &subject, &profile, &asked, copies, &name, by_person)?;
        let mut steps = vec![judged_step(&chosen, &profile)];
        let reason = match ruled_out_words(&chosen, &subject) {
            Some(words) => format!("picked, overruling: {words}"),
            None => "picked".to_owned(),
        };
        let mut step = NewStepResult::new(Stage::Decide, "pick", StepOutcome::Ok, reason);
        step.release_name = Some(chosen.release.name.clone());
        steps.push(step);
        Ok(ChosenPick {
            release: chosen.release,
            picked: subject.of(&parts),
            replacing,
            steps,
        })
    }

    pub(crate) async fn take_pick(
        &self,
        title_id: TitleId,
        chosen: ChosenPick,
        caller: &Caller,
    ) -> Result<(Job, Vec<PartNumber>), OperationError> {
        let ChosenPick {
            release,
            picked,
            replacing,
            steps,
        } = chosen;
        let parts: Vec<PartId> = picked.iter().map(|part| part.id.clone()).collect();
        let by = caller.to_string();
        let unplaceable_of = self.unplaceable_of();
        let (job, widened, logged) = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                // A pick settles which same-named Title a Release is for, once.
                if let Some(other) =
                    job::other_title_running(&transaction, &title_id, &release.name)?
                {
                    let other = want::title(&transaction, &other)?;
                    let other = bowerbird_core::title::name_and_year(&other.name, other.year);
                    return Err(StoreError::Conflict(format!("{other} is downloading it")));
                }
                let (widened, mut logged) = want::ask_pick(&transaction, &title_id, &picked, &by)?;
                let chosen = || {
                    let read = ReleaseValues::new(&release, parts.len());
                    automation::fire(&transaction, Trigger::TitleMatched, &title_id, Some(read))
                };
                // A Shadow choice gives its Parts up in `start_picked`, as a Job still
                // searching does.
                if let Some(replacing) = &replacing {
                    let moving = want::moving(&transaction, &unplaceable_of, &title_id)?;
                    if moving.iter().any(|job| job.job_id == replacing.job_id) {
                        return Err(StoreError::Conflict(want::MOVING.into()));
                    }
                    let in_pick = |part: &PartId| parts.contains(part);
                    if replacing.stops_for(&parts) {
                        let pick = job::PickOver {
                            release: release.clone(),
                            parts: parts.clone(),
                        };
                        let job = job::ask_pick_over(&transaction, replacing, pick, &steps, by)?;
                        logged.extend(chosen()?);
                        transaction.commit()?;
                        return Ok((job, widened, logged));
                    }
                    let taken: Vec<PartId> = (replacing.part_ids.iter())
                        .filter(|part| in_pick(part))
                        .cloned()
                        .collect();
                    job::give_to_pick(&transaction, replacing, &taken, &release)?;
                }
                let (job, started) =
                    job::start_picked(&transaction, &title_id, &parts, &release, &steps, &by)?;
                logged.push(started);
                logged.extend(chosen()?);
                transaction.commit()?;
                Ok((job, widened, logged))
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        self.started([&job.id]);
        Ok((job, widened))
    }

    /// What title_create's `release_name` needs: a check before the Want is written, and the
    /// pick once it is, matched at once.
    pub fn pick_of(&self) -> want::PickOf {
        let (listing, taking, classifying) = (self.clone(), self.clone(), self.clone());
        want::PickOf {
            listed: Arc::new(move |check| {
                let engine = listing.clone();
                Box::pin(async move { engine.listed(check).await })
            }),
            take: Arc::new(move |want_id, name, caller| {
                let engine = taking.clone();
                Box::pin(async move {
                    engine.match_now(&want_id).await?;
                    let title_id = engine.matched_title(want_id).await?;
                    engine.pick(title_id, name, &caller).await.map(|_| ())
                })
            }),
            described: Arc::new(move |kind, ids| {
                let engine = classifying.clone();
                Box::pin(async move {
                    match engine.described(kind, &ids).await {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            tracing::warn!(%error, "could not read what gives a title its tags");
                            None
                        }
                    }
                })
            }),
        }
    }

    async fn described(
        &self,
        kind: Kind,
        ids: &ExternalIds,
    ) -> Result<want::Described, OperationError> {
        let Some(library) = self.inner.library_config.library() else {
            return Ok(None);
        };
        let mode = self.inner.mode;
        let any = move |c: &mut rusqlite::Connection| {
            media_path_storage::any_read_only(c, &library, mode)
        };
        if ids.is_empty() || !self.inner.store.call(any).await? {
            return Ok(None);
        }
        let source = self.inner.plugins.metadata_source.as_ref();
        Ok(Some(Box::new(source.lookup(kind, ids).await?)))
    }

    /// Refuses a name no Tracker lists now for the Title while others a pick may take are
    /// listed, or one a pick may not take under the Profile it would be added with: a list
    /// still good answers, else one more search. With nothing out or nothing to pick, Best
    /// release.
    async fn listed(&self, check: want::PickCheck) -> Result<want::PickAnswer, OperationError> {
        let want::PickCheck {
            kind,
            ids,
            profile_id,
            tags,
            tags_removed,
            name,
            scope,
            by_person,
        } = check;
        if ids.is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "release_name needs the title's ids",
            ));
        }
        let parsed = bowerbird_profiles::parser::for_kind(kind).parse(&name);
        let mut subject = self
            .unsaved(kind, &ids, (&tags, &tags_removed), |part| {
                (parsed.seasons.is_empty()
                    || part.season.is_some_and(|s| parsed.seasons.contains(&s)))
                    && (parsed.numbers.is_empty()
                        || part.number.is_some_and(|n| parsed.numbers.contains(&n)))
            })
            .await?;
        let by_ids = ListOf {
            kind,
            ids,
            title_id: None,
        };
        let kept = self.inner.pick_lists.lock().await.copies(&by_ids, &name);
        let (copies, at_part) = kept.unzip();
        let (asked, search) = subject.asked_by_pick(&name, at_part.flatten())?;
        if !any_out(&subject, &asked) {
            return Ok(want::PickAnswer::BestRelease);
        }
        // Judged as `pick` judges it: the pick reopens what the Want leaves out.
        subject.unskip_asked(&asked);
        if let Some(scope) = scope {
            let wanted: Vec<PartId> = (subject.parts.iter())
                .filter(|part| scope.includes(part, Announced::Before))
                .map(|part| part.id.clone())
                .collect();
            subject.unskip_asked(&wanted);
        }
        let profile = self.inner.plugins.profiles.compiled(&profile_id)?;
        let copies = match copies {
            Some(copies) => copies,
            None => {
                let (copies, releases) = self.search_copies(&subject, &search, &name).await?;
                // A wrong name never becomes another Release; nothing to pick is Best.
                if copies.is_empty()
                    && !any_pickable(self, &subject, &profile, &asked, releases, by_person)
                {
                    return Ok(want::PickAnswer::BestRelease);
                }
                copies
            }
        };
        chosen(self, &subject, &profile, &asked, copies, &name, by_person)
            .map(|_| want::PickAnswer::Take)
    }

    /// One more search, by `search`'s numbers, kept for the next pick: the copies
    /// named `name`, and every Release found.
    async fn search_copies(
        &self,
        subject: &Subject,
        search: &[PartId],
        name: &str,
    ) -> Result<(Vec<Release>, Vec<Release>), OperationError> {
        let answers = self.ask_trackers(subject, search, None, None).await?;
        let releases = answers.releases.clone();
        let copies = (releases.iter())
            .filter(|release| release.name.eq_ignore_ascii_case(name))
            .cloned()
            .collect();
        self.inner.pick_lists.lock().await.keep(Kept {
            of: ListOf::of(subject),
            at_part: None,
            answers,
        });
        Ok((copies, releases))
    }

    /// Matches the Want by its ids now, if it is not yet: a pick needs its Parts.
    async fn match_now(&self, want_id: &WantId) -> Result<(), OperationError> {
        let id = want_id.clone();
        let current = self.inner.store.call(move |c| want::get(c, &id)).await?;
        if current.matched {
            return Ok(());
        }
        let source = self.inner.plugins.metadata_source.as_ref();
        let metadata = source
            .lookup(current.title.kind, &current.title.ids)
            .await?;
        let (store, title_id) = (&self.inner.store, &current.title.id);
        let metadata = bowerbird_metadata::completed(source, store, title_id, metadata).await?;
        let matched = bowerbird_metadata::with_namesakes(source, metadata).await?;
        let (bus, id) = (self.inner.bus.clone(), want_id.clone());
        let adopt_kept_of = media_file::adopt_kept_of(self.inner.library_config.clone());
        let now = date::now_seconds();
        let today = date::date(now.div_euclid(86_400));
        let written = self
            .inner
            .store
            .call(move |c| {
                want::match_title(
                    c,
                    &bus,
                    &id,
                    &matched.metadata,
                    matched.namesakes,
                    &today,
                    now,
                    &adopt_kept_of,
                    None,
                )
            })
            .await;
        match written {
            Ok(_) => Ok(()),
            // The worker, woken by the new Want, matched it first: as good.
            Err(StoreError::Conflict(reason)) => {
                let id = want_id.clone();
                let now = self.inner.store.call(move |c| want::get(c, &id)).await?;
                if now.matched {
                    Ok(())
                } else {
                    Err(StoreError::Conflict(reason).into())
                }
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The Releases the held files of the Parts asked for came from, where known.
    pub(crate) async fn held_from(
        &self,
        subject: &Subject,
        asked: &[PartId],
    ) -> Result<Vec<String>, OperationError> {
        if !subject.saved {
            return Ok(Vec::new());
        }
        let asked = asked.to_vec();
        Ok(self
            .inner
            .store
            .call(move |c| {
                let mut names = Vec::new();
                for part_id in &asked {
                    for file in media_file::live(c, part_id)? {
                        names.extend(file.from_release().map(str::to_owned));
                    }
                }
                Ok(names)
            })
            .await?)
    }

    /// The Profile a list or pick judges by: the Title's, else for a Title with none, such as
    /// one set Locked, the caller's New Want Profile. The Title keeps none.
    pub(crate) async fn profile_of(
        &self,
        title: &Title,
        caller: Option<&Caller>,
    ) -> Result<ProfileId, OperationError> {
        if let Some(profile_id) = &title.profile_id {
            return Ok(profile_id.clone());
        }
        let Some(caller) = caller.cloned() else {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("{} has no profile", title.name),
            ));
        };
        let profiles = self.inner.plugins.profiles.clone();
        Ok(self
            .inner
            .store
            .call(move |c| want::new_want_profile(c, &profiles, &caller))
            .await?)
    }

    /// A stored Title, its Parts and what Decide reads of them.
    async fn stored(&self, title_id: TitleId) -> Result<Subject, OperationError> {
        self.stored_at(title_id, None).await
    }

    /// [`Self::stored`], each file the one held at `held_at` when given.
    async fn stored_at(
        &self,
        title_id: TitleId,
        held_at: Option<String>,
    ) -> Result<Subject, OperationError> {
        let read = move |c: &mut rusqlite::Connection| stored(c, &title_id, held_at.as_deref());
        Ok(self.inner.store.call(read).await?)
    }

    /// A film or show not added yet, as the metadata source has it, never stored: the
    /// Parts `asked` takes missing, the rest skipped. One Bowerbird has is read instead.
    async fn unsaved(
        &self,
        kind: Kind,
        ids: &ExternalIds,
        (tags, tags_removed): (&[Tag], &[Tag]),
        asked: impl Fn(&PartMetadata) -> bool,
    ) -> Result<Subject, OperationError> {
        let known_ids = ids.clone();
        let (known, steps) = self
            .inner
            .store
            .call(move |c| {
                let known = want::title_of_ids(c, kind, &known_ids)?;
                Ok((known, automation::add_steps(c)?))
            })
            .await?;
        if let Some(title_id) = known {
            return self.stored(title_id).await;
        }
        let source = self.inner.plugins.metadata_source.as_ref();
        let metadata = source.lookup(kind, ids).await?;
        let (metadata, mut all_tags) = blocking(move || {
            let seasons = want::season_years(&metadata);
            let mut known = Known::from(&metadata);
            known.seasons = &seasons;
            let tags = steps.tags(&metadata.name, &known);
            (metadata, tags)
        })
        .await?;
        all_tags.retain(|tag| !tags_removed.contains(tag));
        for tag in tags {
            if !all_tags.contains(tag) {
                all_tags.push(tag.clone());
            }
        }
        let title = Title {
            id: TitleId::generate(),
            kind: metadata.kind,
            name: metadata.name.clone(),
            year: metadata.year,
            ids: metadata.ids.clone(),
            poster: None,
            aliases: metadata.aliases.clone(),
            profile_id: None,
            locked: false,
            removed: false,
            needs_pick: false,
            tags: all_tags,
            show_type: metadata.facts.show_type,
            status: metadata.status,
            namesakes: None,
            genre: metadata.facts.genre(),
            rating: metadata.facts.rating,
            original_language: metadata.facts.own_language(),
            premiere_year: None,
            language_names: metadata.language_names.clone(),
        };
        let mut running = HashMap::new();
        let mut parts = Vec::new();
        for part in &metadata.parts {
            let id = PartId::generate();
            if let Some(minutes) = part.running_minutes {
                running.insert(id.clone(), minutes);
            }
            parts.push(Part {
                id,
                title_id: title.id.clone(),
                state: if asked(part) {
                    PartState::Missing
                } else {
                    PartState::Skipped
                },
                season: part.season,
                number: part.number,
                name: part.name.clone(),
                release_dates: part.release_dates.clone(),
                absolute: part.absolute,
                tvdb_id: part.tvdb_id,
            });
        }
        let same_named = {
            let title = title.clone();
            (self.inner.store)
                .call(move |c| want::same_named(c, &title))
                .await?
        };
        let inputs = DecideInputs {
            file_lists: crate::same_file::FileLists::new(),
            in_client: Vec::new(),
            on_disk: HashMap::new(),
            incomplete: HashMap::new(),
            sharing: HashMap::new(),
            refused: HashMap::new(),
            running,
            holders: HashMap::new(),
            uncounted: HashSet::new(),
            left_out: HashMap::new(),
            held_from: Vec::new(),
            same_named,
            orders: metadata.orders.clone(),
        };
        Ok(Subject {
            title,
            parts,
            inputs,
            elsewhere: HashSet::new(),
            downloading: Vec::new(),
            saved: false,
        })
    }

    /// A Tuner search, asked as `title_list_releases` asks: a film whole, a show by its
    /// newest season with an episode out; none when nothing is out. The Trackers whose search
    /// failed, and each search.
    pub(crate) async fn tuner_answers(
        &self,
        title_id: TitleId,
    ) -> Result<(Vec<IndexerId>, Vec<SearchTerms>), OperationError> {
        let mut subject = self.stored(title_id).await?;
        let season = if subject.title.kind.is_show() {
            let newest = (subject.parts.iter())
                .filter(|part| any_out(&subject, std::slice::from_ref(&part.id)))
                .filter_map(|part| part.season)
                .max();
            if newest.is_none() {
                return Ok((Vec::new(), Vec::new()));
            }
            newest
        } else {
            None
        };
        let asked = asked(&subject.title, &subject.parts, season, None)?;
        if !any_out(&subject, &asked) {
            return Ok((Vec::new(), Vec::new()));
        }
        subject.unskip_asked(&asked);
        let answers = self.ask_trackers(&subject, &asked, None, None).await?;
        Ok((answers.unsearched, answers.terms))
    }

    /// Asks the Trackers for the open `list` in a task of its own, so it outlives the ask.
    fn search_open(
        &self,
        list: u64,
        subject: Subject,
        asked: Vec<PartId>,
        again: Option<(Answers, BTreeSet<IndexerId>)>,
    ) {
        let engine = self.clone();
        tokio::spawn(async move {
            // Run apart so a panic still ends the list; else the page spins until a restart.
            let search = engine.clone();
            let answers = tokio::spawn(async move {
                (search.ask_trackers(&subject, &asked, Some(list), again)).await
            })
            .await
            .unwrap_or_else(|panicked| {
                Err(OperationError::new(
                    ErrorKind::Internal,
                    panicked.to_string(),
                ))
            });
            engine.inner.pick_lists.lock().await.end(list, answers);
            engine.inner.bus.nudge(Nudge::ReleaseList);
        });
    }

    /// One Tracker's answer to the open `list`: its search's steps, and its Releases unless it failed.
    pub(crate) async fn tracker_answered(
        &self,
        list: u64,
        id: &IndexerId,
        (steps, releases): (&[NewStepResult], Option<Vec<Release>>),
    ) {
        (self.inner.pick_lists.lock().await).answered(list, id, asked_terms(steps), releases);
        self.inner.bus.nudge(Nudge::ReleaseList);
    }

    /// Refuses a Title no Tracker is searched for.
    fn check_searchable(&self, title: &Title) -> Result<(), OperationError> {
        let indexers = (self.inner.plugins.indexers)();
        if indexers.is_empty() {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                "no tracker to search: add one in Settings",
            ));
        }
        if !indexers.values().any(|indexer| indexer.searched_for(title)) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                "no tracker is searched for this title: widen a tracker's Used for in Settings, or add one whose site has a search",
            ));
        }
        Ok(())
    }

    /// Every Tracker's answer for the Parts `asked`, asked as a Job's search asks (4.14, 4.29); and
    /// the Trackers whose search failed. `list`: the open one that follows it. `again`: what the
    /// others answered before, and the only Trackers asked now.
    async fn ask_trackers(
        &self,
        subject: &Subject,
        asked: &[PartId],
        list: Option<u64>,
        again: Option<(Answers, BTreeSet<IndexerId>)>,
    ) -> Result<Answers, OperationError> {
        self.check_searchable(&subject.title)?;
        let held = subject.of(asked);
        let mut steps = Vec::new();
        let now = bowerbird_core::date::now_seconds();
        let Gathered { found, .. } = self
            .gather(
                &subject.title,
                &held,
                (&subject.parts, Some(&subject.inputs.orders)),
                (&[], None),
                &mut steps,
                now,
                Asker::PickRelease(list, again.as_ref().map(|(_, trackers)| trackers)),
            )
            .await;
        let mut answers = match again {
            Some((kept, _)) => kept,
            None => Answers::none(),
        };
        for one in found {
            match one {
                Ok(release) => answers.releases.push(release),
                Err(indexer_id) => answers.unsearched.push(indexer_id),
            }
        }
        answers.terms.extend(asked_terms(&steps));
        Ok(answers)
    }
}
