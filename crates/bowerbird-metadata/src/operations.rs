use std::sync::Arc;

use bowerbird_cache::{CacheError, Caches};
use bowerbird_core::id::{PartId, TitleId, WantId};
use bowerbird_core::part::{is_out, out_day};
use bowerbird_core::plugin::{
    MetadataSource, ReleaseDates, TitleMetadata, TitleQuery, past_the_cache,
};
use bowerbird_core::tag::{classify, suggested};
use bowerbird_core::{
    CallContext, ErrorKind, Event, EventBus, ExternalIds, Kind, Mode, Nudge, Operation,
    OperationError, Part, RefreshFailure, Registry, RegistryError, Scope, Tag, Title, Want,
    WantState,
};
use bowerbird_library::media_file;
use bowerbird_library::media_path_storage::{self, MediaPathOffer};
use bowerbird_library::{LibraryConfig, MediaPathChoice, TitleMediaPaths, media_path_choice};
use bowerbird_store::{Store, StoreError, event_log};
use bowerbird_wants::want;
use bowerbird_wants::want::Served;
use futures::future;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::adopted::find_for_adopted;
use crate::attempt::leave_adopted_unmatched;
use crate::by_id::{self, SearchedId};
use crate::by_name;
use crate::local::{Query, SearchedCache, found_of, local, rank_answer, remember, searched_cache};
use crate::pick::{Matched, find_for_want, with_namesakes};

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error(transparent)]
    Cache(#[from] CacheError),
}

/// `served` serves `known`'s Want state as `want_list` does.
#[allow(clippy::too_many_arguments, reason = "one per service it reads")]
pub fn register(
    registry: &mut Registry,
    source: &Arc<dyn MetadataSource>,
    store: &Store,
    bus: &EventBus,
    library_config: &LibraryConfig,
    caches: &Caches,
    served: &Served,
    mode: Mode,
) -> Result<(), RegisterError> {
    let searched = searched_cache(caches)?;
    registry
        .register(TitleSearch {
            source: Arc::clone(source),
            store: store.clone(),
            searched,
            served: served.clone(),
        })?
        .register(TitleLookup {
            source: Arc::clone(source),
            store: store.clone(),
            library_config: library_config.clone(),
            served: served.clone(),
            mode,
        })?
        .register(WantMatch {
            source: Arc::clone(source),
            store: store.clone(),
            bus: bus.clone(),
            library_config: library_config.clone(),
        })?
        .register(TitleRefresh {
            source: Arc::clone(source),
            store: store.clone(),
            bus: bus.clone(),
            every_show: Arc::default(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleSearchInput {
    /// `film` or `show`; left out, both, ranked together.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// The Title's name, or part of it. Or one id, answered with that Title alone: `tt…`,
    /// `tmdb:…` (a film), `tvdb:…`, or an IMDb, TMDB or TheTVDB link.
    pub name: String,
    /// The year it came out, to narrow the matches.
    #[serde(default)]
    pub year: Option<u16>,
    /// Only what Bowerbird already knows, without asking the metadata source: its Titles,
    /// held, wanted or neither, and the source's answers to recent searches. Ranked by
    /// the whole name, then its start, then the start of a later word; at one fit, its
    /// Titles first, then the better known.
    #[serde(default)]
    pub local: bool,
    /// For matching a file to a film: each of the first 8 results that is a film whose
    /// source's search leaves out its running time costs one lookup for it.
    #[serde(default)]
    pub running: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSearchOutput {
    /// Best match first: the name's fit, then the asked year, then a Title Bowerbird has,
    /// then the better known (the source's vote count; none counts as zero). Results that
    /// do not fit the name are left out when any does. The same question gets the same
    /// order.
    pub titles: Vec<Found>,
}

/// A metadata source's Title, and whether Bowerbird already has it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Found {
    /// A show's Parts are not filled in. A film found by name has only its cinema date, one
    /// found by id or looked up for `running` its whole Part. From a
    /// `local` search, a Title's own fields: no overview or original name.
    pub title: TitleMetadata,
    /// Set when it is a Title Bowerbird has; want_add would change that Title.
    pub known: Option<Known>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Known {
    pub title_id: TitleId,
    /// Its Want, while anything of it is still missing.
    pub want_id: Option<WantId>,
    /// In the Library: a file of it is on disk.
    pub held: bool,
    /// Not held, and a file of it went from disk (Gone).
    pub gone: bool,
    /// Taken out of the Library; want_add brings it back with its kept files.
    pub removed: bool,
    /// Files of a removed Title a scan found on disk.
    pub kept: u32,
    /// Its Want's `state`, by [`WantState::of_title`].
    pub want_state: Option<WantState>,
    /// A canceled Want's `ask_again`, as want_get serves it.
    pub ask_again: Option<Scope>,
}

/// Fills `want_state` for the Titles with a Want, as `want_list` serves it.
pub(crate) fn with_states(
    connection: &Connection,
    served: &Served,
    found: &mut [Found],
) -> Result<(), StoreError> {
    let ids: Vec<TitleId> = found
        .iter()
        .filter_map(|found| found.known.as_ref())
        .filter(|known| known.want_id.is_some())
        .map(|known| known.title_id.clone())
        .collect();
    let mut wants = want::wants_of_titles(connection, served, &ids)?;
    for known in found.iter_mut().filter_map(|found| found.known.as_mut()) {
        if let Some(detail) = wants.remove(&known.title_id) {
            known.want_state = detail.want.state.of_title(known.held);
            // A held Title reads as never requested (1.29), so it offers no Ask again.
            known.ask_again = known.want_state.and(detail.ask_again);
        }
    }
    Ok(())
}

/// Local answers are a short list under the search field.
const LOCAL_LIMIT: usize = 8;

/// The results a `running` search looks up, in the order served (#2339).
const RUNNING_LIMIT: usize = 8;

pub struct TitleSearch {
    source: Arc<dyn MetadataSource>,
    store: Store,
    searched: SearchedCache,
    served: Served,
}

impl Operation for TitleSearch {
    const NAME: &'static str = "title_search";
    const DESCRIPTION: &'static str = "Search the metadata source for films or shows by `name` \
        and `year` if known. Same-named results differ in year, original_name and overview. \
        Pass the chosen one's ids (tmdb_id, or tvdb_id for a show the source knows only by \
        it) to title_lookup and to want_add. `known` is set when it is a Title Bowerbird \
        has, and its `held` when it is in the Library. `local: true` asks only what Bowerbird already \
        knows, at once: its Titles and recent search answers.";
    const READ_ONLY: bool = true;
    type Input = TitleSearchInput;
    type Output = TitleSearchOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleSearchInput,
    ) -> Result<TitleSearchOutput, OperationError> {
        if let Some(typed) = by_id::searched_id(&input.name) {
            let titles = self.by_id(typed, input.kind, input.local).await?;
            return Ok(TitleSearchOutput { titles });
        }
        if input.local {
            let searched = self.searched.clone();
            let served = self.served.clone();
            let titles = self
                .store
                .call(move |connection| {
                    let titles = want::known_titles(connection)?;
                    let query = Query {
                        kind: input.kind,
                        name: &input.name,
                        year: input.year,
                        limit: LOCAL_LIMIT,
                    };
                    let mut found = local(titles, &searched, &query);
                    with_states(connection, &served, &mut found)?;
                    Ok(found)
                })
                .await?;
            return Ok(TitleSearchOutput { titles });
        }
        let kinds = match input.kind {
            Some(kind) => vec![kind],
            None => vec![Kind::Film, Kind::Show],
        };
        let answers = future::join_all(kinds.into_iter().map(|kind| {
            let query = TitleQuery {
                kind,
                name: input.name.clone(),
                year: input.year,
            };
            let source = &self.source;
            async move { by_name::search(source.as_ref(), &query).await }
        }))
        .await;
        // One Kind's failure still shows the other's answer.
        let mut found = Vec::new();
        let mut failed = None;
        let mut answered = false;
        for answer in answers {
            match answer {
                Ok(titles) => {
                    answered = true;
                    found.extend(titles);
                }
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        if let (false, Some(error)) = (answered, failed) {
            return Err(error);
        }
        let served = self.served.clone();
        let (name, year) = (input.name, input.year);
        let mut titles = self
            .store
            .call(move |connection| {
                let found = found
                    .into_iter()
                    .map(|title| {
                        let known = known(connection, &title)?;
                        Ok(Found { title, known })
                    })
                    .collect::<Result<Vec<_>, StoreError>>()?;
                let mut found = rank_answer(found, &name, year);
                with_states(connection, &served, &mut found)?;
                Ok(found)
            })
            .await?;
        if input.running {
            self.with_running(&mut titles).await;
        }
        remember(&self.searched, &titles);
        Ok(TitleSearchOutput { titles })
    }
}

impl TitleSearch {
    /// Gives each of the first [`RUNNING_LIMIT`] films its looked-up Part, when the source's
    /// search does not answer it whole. A failed lookup leaves that film as searched.
    async fn with_running(&self, found: &mut [Found]) {
        if self.source.searches_whole(Kind::Film) {
            return;
        }
        let lookups = (found.iter_mut().take(RUNNING_LIMIT))
            .filter(|found| found.title.kind == Kind::Film)
            .map(|found| async move {
                if let Ok(whole) = self.source.lookup(Kind::Film, &found.title.ids).await {
                    found.title.parts = whole.parts;
                }
            });
        future::join_all(lookups).await;
    }

    /// The one Title with `typed`'s id: a stored one with no call, else one lookup per Kind
    /// it may be, until one finds it. Not found anywhere is an empty answer. A slug costs one
    /// call first for its id: no Title stores it.
    async fn by_id(
        &self,
        typed: SearchedId,
        asked: Option<Kind>,
        local: bool,
    ) -> Result<Vec<Found>, OperationError> {
        let kinds = typed.kinds(asked);
        let mut ids = typed.ids;
        if let Some(slug) = typed.slug {
            if local || kinds.is_empty() {
                return Ok(Vec::new());
            }
            match self.source.tvdb_id_by_slug(&slug).await {
                Ok(tvdb_id) => ids.tvdb_id = Some(tvdb_id),
                Err(error) if error.kind == ErrorKind::NotFound => return Ok(Vec::new()),
                Err(error) => return Err(error),
            }
        }
        let served = self.served.clone();
        let (stored_kinds, stored_ids) = (kinds.clone(), ids.clone());
        let stored = self
            .store
            .call(move |connection| {
                for kind in stored_kinds {
                    if let Some(known) = want::by_ids(connection, kind, &stored_ids)? {
                        let mut found = vec![found_of(known)];
                        with_states(connection, &served, &mut found)?;
                        return Ok(found);
                    }
                }
                Ok(Vec::new())
            })
            .await?;
        if local || !stored.is_empty() {
            return Ok(stored);
        }
        let mut failed = None;
        for kind in kinds {
            let mut title = match self.source.lookup(kind, &ids).await {
                Ok(title) => title,
                Err(error) if error.kind == ErrorKind::NotFound => continue,
                Err(error) => {
                    failed = failed.or(Some(error));
                    continue;
                }
            };
            // As a search answers it: a show's episodes are title_lookup's.
            if title.kind.is_show() {
                title.parts.clear();
                title.orders.clear();
            }
            let served = self.served.clone();
            let found = self
                .store
                .call(move |connection| {
                    let known = known(connection, &title)?;
                    let mut found = vec![Found { title, known }];
                    with_states(connection, &served, &mut found)?;
                    Ok(found)
                })
                .await?;
            remember(&self.searched, &found);
            return Ok(found);
        }
        failed.map_or(Ok(Vec::new()), Err)
    }
}

fn known(connection: &Connection, title: &TitleMetadata) -> Result<Option<Known>, StoreError> {
    let known = want::by_ids(connection, title.kind, &title.ids)?;
    Ok(known.map(|known| Known {
        removed: known.title.removed,
        title_id: known.title.id,
        want_id: known.want_id,
        held: known.held,
        gone: known.gone,
        kept: known.kept,
        want_state: None,
        ask_again: None,
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleLookupInput {
    pub kind: Kind,
    /// From title_search. Pass any one of the three ids; at least one is needed.
    #[serde(default)]
    pub tmdb_id: Option<u64>,
    /// TheTVDB's, which Skyhook knows every show by.
    #[serde(default)]
    pub tvdb_id: Option<u64>,
    /// With the `tt` prefix.
    #[serde(default)]
    pub imdb_id: Option<String>,
    /// The same three ids as one object, as title_search answers them and want_add takes
    /// them; an id also given on its own wins.
    #[serde(default)]
    pub ids: ExternalIds,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleLookupOutput {
    pub title: TitleMetadata,
    /// Its Tags: the stored Title's when Bowerbird has it, else what the Classifier makes of it.
    pub tags: Vec<Tag>,
    /// Where its files would go, the placement rule that chose it, and every Media path with a
    /// rule it matches. Null without a Library, or when no Media path takes it.
    pub media_path_choice: Option<MediaPathChoice>,
    /// The Media paths want_add may be given for it, in the order offered, each read-only
    /// or not. Empty without a Library.
    pub media_paths: Vec<MediaPathOffer>,
    pub known: Option<Known>,
    /// Tags it does not have that the source suggests: `daily` for a talk or news show,
    /// `anime` for a show the source calls anime. Only offered; pass them to want_add's
    /// `tags` or tag_add to take them.
    pub suggested_tags: Vec<Tag>,
    /// One per `title.parts`, in order: out today (`part::is_out`). Pick Release lists only
    /// what is out.
    pub out: Vec<bool>,
    /// One per `title.parts`, in order: the day it is out (`part::out_day`), `YYYY-MM-DD`,
    /// UTC; null with no date known.
    pub out_dates: Vec<Option<String>>,
}

pub struct TitleLookup {
    source: Arc<dyn MetadataSource>,
    store: Store,
    library_config: LibraryConfig,
    served: Served,
    mode: Mode,
}

impl Operation for TitleLookup {
    const NAME: &'static str = "title_lookup";
    const DESCRIPTION: &'static str = "Fetch one film or show from the metadata source, \
        storing nothing: its episodes and release dates, its Tags (the stored Title's when \
        Bowerbird has it, else the Classifier's), \
        the Media path its files would go to and the placement rule that chose it (null when \
        no Media path takes it), those want_add may be given instead, and the \
        Tags the source suggests (`daily`, `anime`). The preview before want_add. Takes \
        title_search's ids flat (`tmdb_id`) or as want_add does (`ids: {tmdb_id}`).";
    const READ_ONLY: bool = true;
    type Input = TitleLookupInput;
    type Output = TitleLookupOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleLookupInput,
    ) -> Result<TitleLookupOutput, OperationError> {
        let ids = picked(
            input.tmdb_id.or(input.ids.tmdb_id),
            input.tvdb_id.or(input.ids.tvdb_id),
            input.imdb_id.or(input.ids.imdb_id),
        )
        .ok_or_else(|| {
            OperationError::new(ErrorKind::InvalidInput, "pass tmdb_id, tvdb_id or imdb_id")
        })?;
        let title = self.source.lookup(input.kind, &ids).await?;
        let classified: Vec<Tag> = classify(title.kind, title.year, &title.facts)
            .into_iter()
            .collect();
        // Never stored: the Media path choice reads only its Tags.
        let unsaved = Title {
            id: TitleId::generate(),
            kind: title.kind,
            name: title.name.clone(),
            year: title.year,
            ids: title.ids.clone(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            removed: false,
            needs_pick: false,
            tags: classified,
            show_type: title.facts.show_type,
            status: title.status,
            namesakes: None,
            genre: title.facts.genre(),
            rating: title.facts.rating,
        };
        let metadata = title.clone();
        let served = self.served.clone();
        let (library_config, mode) = (self.library_config.clone(), self.mode);
        let (known, media_path_choice, media_paths, tags, stored_parts) = self
            .store
            .call(move |connection| {
                let mut found = [Found {
                    known: known(connection, &metadata)?,
                    title: metadata,
                }];
                with_states(connection, &served, &mut found)?;
                let [Found { known, .. }] = found;
                // A Title Bowerbird has goes where its files and its pick say.
                let stored = match &known {
                    Some(known) => Some((
                        want::title(connection, &known.title_id)?,
                        want::media_paths_of_title(connection, &known.title_id)?,
                        want::parts(connection, &known.title_id)?,
                    )),
                    None => None,
                };
                let (title, placed, parts) =
                    stored.unwrap_or((unsaved, TitleMediaPaths::default(), Vec::new()));
                let Some(library) = library_config.library() else {
                    return Ok((known, None, Vec::new(), title.tags, parts));
                };
                let choice = media_path_choice::choose(&library, &title, &placed);
                let offers = media_path_storage::offers_with_state(
                    connection,
                    &library,
                    mode,
                    &title,
                    choice.as_ref(),
                )?;
                Ok((known, choice, offers, title.tags, parts))
            })
            .await?;
        let suggested_tags = suggested(title.kind, &title.facts)
            .into_iter()
            .filter(|tag| !tags.contains(tag))
            .collect();
        let today = bowerbird_core::date::today();
        let state = |season, number| {
            (stored_parts.iter())
                .find(|part| part.season == season && part.number == number)
                .map(|part| part.state)
        };
        let film_year = ReleaseDates::film_year(title.kind, title.year);
        let out = (title.parts.iter())
            .map(|part| {
                let state = state(part.season, part.number);
                is_out(part, &title.parts, film_year, state, &today)
            })
            .collect();
        let out_dates = (title.parts.iter())
            .map(|part| out_day(part, &title.parts, film_year).map(bowerbird_core::date::date))
            .collect();
        Ok(TitleLookupOutput {
            title,
            tags,
            media_path_choice,
            media_paths,
            known,
            suggested_tags,
            out,
            out_dates,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantMatchInput {
    pub want_id: WantId,
    /// The Title to match, from title_search. Without it the Title's own ids are looked
    /// up, as the worker does; failing those its name and year are searched, and only the
    /// one result with that name (case and punctuation aside) and year is taken. Several
    /// leave the Want needing a match.
    #[serde(default)]
    pub tmdb_id: Option<u64>,
    /// Instead of tmdb_id, as the source for shows may know a show only by it.
    #[serde(default)]
    pub tvdb_id: Option<u64>,
    /// Instead of tmdb_id, with the `tt` prefix.
    #[serde(default)]
    pub imdb_id: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantMatchOutput {
    pub want: Want,
    pub parts: Vec<Part>,
    /// `matched`; null when it was matched to that Title already: nothing is logged.
    pub change: Option<String>,
}

pub struct WantMatch {
    source: Arc<dyn MetadataSource>,
    store: Store,
    bus: EventBus,
    library_config: LibraryConfig,
}

impl Operation for WantMatch {
    const NAME: &'static str = "want_match";
    const DESCRIPTION: &'static str = "Match an unmatched Want to a Title from the metadata source: fills in the Title's ids and adds its Parts with their release dates. A Want already matched to the Title its ids name answers with `change` null; ids for another Title are a conflict.";
    type Input = WantMatchInput;
    type Output = WantMatchOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WantMatchInput,
    ) -> Result<WantMatchOutput, OperationError> {
        let by = context.caller.to_string();
        let want_id = input.want_id;
        let id = want_id.clone();
        let current = self
            .store
            .call(move |connection| want::get(connection, &id))
            .await?;
        let asked = picked(input.tmdb_id, input.tvdb_id, input.imdb_id);
        // Checked again when stored; this saves the fetch.
        if current.matched {
            return Ok(self
                .store
                .call(move |connection| matched_already(connection, current, asked.as_ref()))
                .await?);
        }
        let source = self.source.as_ref();
        let matched = match asked.clone() {
            Some(ids) => {
                let metadata = source.lookup(current.title.kind, &ids).await?;
                // Without its place a namesake would take the plain folder of the first.
                with_namesakes(source, metadata)
                    .await
                    .map_err(|error| OperationError {
                        message: format!(
                            "found the pick, but the search for others of its name failed: {}",
                            error.message
                        ),
                        ..error
                    })?
            }
            None => match find_for_want(source, &current.title).await {
                Ok(matched) => matched,
                Err(miss) => {
                    if miss.needs_pick {
                        let (bus, id, by) = (self.bus.clone(), want_id.clone(), by.clone());
                        self.store
                            .call(move |connection| {
                                want::mark_needs_pick(connection, &bus, &id, Some(&by))
                            })
                            .await?;
                    }
                    let title = &current.title;
                    return Err(OperationError::new(
                        miss.kind,
                        format!("{} {:?}: {}", title.kind, title.name, miss.reason),
                    )
                    .with_hint(miss.hint.unwrap_or_else(|| suggest(&miss.candidates))));
                }
            },
        };
        let today = bowerbird_core::date::today();
        let bus = self.bus.clone();
        let adopt_kept_of = media_file::adopt_kept_of(self.library_config.clone());
        Ok(self
            .store
            .call(move |connection| {
                // The add from search wakes the worker, which may have matched it meanwhile.
                let now = want::get(connection, &want_id)?;
                if now.matched {
                    return matched_already(connection, now, asked.as_ref());
                }
                let want = want::match_title(
                    connection,
                    &bus,
                    &want_id,
                    &matched.metadata,
                    matched.namesakes,
                    &today,
                    bowerbird_core::date::now_seconds(),
                    &adopt_kept_of,
                    Some(&by),
                )?;
                let parts = want::parts(connection, &want.title.id)?;
                Ok(WantMatchOutput {
                    want,
                    parts,
                    change: Some("matched".into()),
                })
            })
            .await?)
    }
}

/// A matched Want answers as it stands, unless `asked` names another Title.
fn matched_already(
    connection: &Connection,
    want: Want,
    asked: Option<&ExternalIds>,
) -> Result<WantMatchOutput, StoreError> {
    let ids = &want.title.ids;
    if asked.is_some_and(|asked| asked.conflicts(ids) || !asked.shares_any(ids)) {
        return Err(StoreError::Conflict(format!(
            "want {} is already matched to {}; title_refresh with an id moves it",
            want.id, want.title.name
        )));
    }
    let parts = want::parts(connection, &want.title.id)?;
    Ok(WantMatchOutput {
        want,
        parts,
        change: None,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleRefreshInput {
    /// Refresh this Title, or match it (see `tmdb_id`).
    /// Without it, every matched show whose Want may still grow.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// The entry to match the Title to, from match_attempt_list's candidates or
    /// title_search. Without it a Title a library scan adopted is matched as the worker
    /// does: by its ids, else by the one result with its name and year. On a matched
    /// Title it changes the match: see the description.
    #[serde(default)]
    pub tmdb_id: Option<u64>,
    /// Instead of tmdb_id, as the source for shows may know a show only by it.
    #[serde(default)]
    pub tvdb_id: Option<u64>,
    /// Instead of tmdb_id, with the `tt` prefix.
    #[serde(default)]
    pub imdb_id: Option<String>,
    /// The same three ids as one object, as title_search answers them and want_add takes
    /// them; an id also given on its own wins.
    #[serde(default)]
    pub ids: ExternalIds,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct TitleRefreshOutput {
    /// The Title asked for; empty without `title_id`.
    pub refreshed: Vec<RefreshedTitle>,
    /// Without `title_id`: the shows the refresh started on. It goes on after the answer.
    pub refreshing: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefreshedTitle {
    pub title_id: TitleId,
    pub added: Vec<PartId>,
    /// Parts whose release dates changed; their states did not.
    pub redated: Vec<PartId>,
    /// Parts held on disk the source does not list; their files stay, and a
    /// `parts_unlisted` Warning names them.
    pub unlisted: Vec<PartId>,
}

pub struct TitleRefresh {
    source: Arc<dyn MetadataSource>,
    store: Store,
    bus: EventBus,
    /// Held by the refresh of every show a call started, so a second call starts none.
    every_show: Arc<tokio::sync::Mutex<()>>,
}

impl Operation for TitleRefresh {
    const NAME: &'static str = "title_refresh";
    const DESCRIPTION: &'static str = "Fetch matched Titles again from the metadata \
        source: adds newly announced episodes as Parts (skipped unless the Want's Scope takes \
        them) and updates changed release dates, leaving existing Parts' states alone. By \
        title_id alone it asks the source itself, not its cached answer; an answer the store \
        refuses, such as no episodes for a show that has them, changes nothing and is refused. \
        Without title_id it refreshes every matched show whose Want may still grow and answers \
        at once with how many; a shows_refreshed Event ends it, and a second is refused while \
        it runs. A renamed Title keeps its old name as an alias; its folder keeps the old \
        name. A Title a scan adopted and nothing matched is matched here, with tmdb_id (or \
        tvdb_id or imdb_id) when its name fits several, or joins the Title that already is \
        that entry: the answer's title_id names it. With an id, a matched Title is matched to \
        that entry instead: its name, year and ids follow it, its files stay on the Parts of \
        the same season and number, a held Part the entry lacks gets a parts_unlisted Warning, \
        and its Want, Profile, Media path and folder stay; what searches for the old entry \
        found is dropped and the Want is searched again at once. Refused while a Part is being \
        fetched.";
    type Input = TitleRefreshInput;
    type Output = TitleRefreshOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleRefreshInput,
    ) -> Result<TitleRefreshOutput, OperationError> {
        let picked_ids = picked(
            input.tmdb_id.or(input.ids.tmdb_id),
            input.tvdb_id.or(input.ids.tvdb_id),
            input.imdb_id.or(input.ids.imdb_id),
        );
        if let Some(title_id) = &input.title_id {
            let id = title_id.clone();
            let adopted = self
                .store
                .call(move |connection| want::is_adopted_unmatched(connection, &id))
                .await?;
            if adopted {
                return self
                    .match_adopted(title_id, picked_ids, context.caller.to_string())
                    .await;
            }
            if let Some(ids) = picked_ids {
                return self
                    .rematch(title_id, ids, context.caller.to_string())
                    .await;
            }
        }
        if picked_ids.is_some() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "tmdb_id, tvdb_id or imdb_id picks the match of one Title",
            )
            .with_hint("pass its title_id"));
        }
        match input.title_id {
            Some(title_id) => refresh(self.source.as_ref(), &self.store, &self.bus, title_id).await,
            None => self.refresh_every_show(context.caller.to_string()).await,
        }
    }
}

impl TitleRefresh {
    /// Answers as the refresh starts: one lookup per show outlasts an MCP call (#1537).
    async fn refresh_every_show(&self, by: String) -> Result<TitleRefreshOutput, OperationError> {
        let Ok(held) = Arc::clone(&self.every_show).try_lock_owned() else {
            return Err(
                OperationError::new(ErrorKind::Conflict, "a refresh of every show runs")
                    .with_hint("its shows_refreshed Event says how it went"),
            );
        };
        let shows = self.store.call(|c| want::refreshed_shows(c)).await?;
        let refreshing = u32::try_from(shows.len()).unwrap_or(u32::MAX);
        let (source, store, bus) = (
            Arc::clone(&self.source),
            self.store.clone(),
            self.bus.clone(),
        );
        tokio::spawn(async move {
            refresh_shows(source.as_ref(), &store, &bus, shows, by).await;
            drop(held);
        });
        Ok(TitleRefreshOutput {
            refreshed: Vec::new(),
            refreshing,
        })
    }

    async fn rematch(
        &self,
        title_id: &TitleId,
        ids: ExternalIds,
        by: String,
    ) -> Result<TitleRefreshOutput, OperationError> {
        let id = title_id.clone();
        let title = self
            .store
            .call(move |connection| want::title(connection, &id))
            .await?;
        let found = self.source.lookup(title.kind, &ids).await?;
        let today = bowerbird_core::date::today();
        let (bus, id) = (self.bus.clone(), title_id.clone());
        let refreshed = self
            .store
            .call(move |connection| want::rematch(connection, &bus, &id, &found, &today, Some(&by)))
            .await?;
        self.bus.nudge(Nudge::Title {
            title_id: title_id.clone(),
        });
        Ok(TitleRefreshOutput {
            refreshed: vec![RefreshedTitle {
                title_id: title_id.clone(),
                added: refreshed.added,
                redated: refreshed.redated,
                unlisted: refreshed.unlisted,
            }],
            refreshing: 0,
        })
    }

    /// The worker's rule, unless `tmdb_id` picks. Several fitting results mark the Title as
    /// needing a match before the error, as the worker would.
    async fn match_adopted(
        &self,
        title_id: &TitleId,
        picked_ids: Option<ExternalIds>,
        by: String,
    ) -> Result<TitleRefreshOutput, OperationError> {
        let id = title_id.clone();
        let title = self.store.call(move |c| want::title(c, &id)).await?;
        let source = self.source.as_ref();
        let found = match picked_ids {
            Some(ids) => {
                let metadata = source.lookup(title.kind, &ids).await?;
                let id = title_id.clone();
                if self.store.call(move |c| want::needs_place(c, &id)).await? {
                    with_namesakes(source, metadata).await?
                } else {
                    Matched {
                        metadata,
                        namesakes: None,
                    }
                }
            }
            None => match find_for_adopted(source, &self.store, &title).await? {
                Ok(found) => found,
                Err(unmatched) => {
                    let (bus, id, miss, by) = (
                        self.bus.clone(),
                        title_id.clone(),
                        unmatched.clone(),
                        by.clone(),
                    );
                    self.store
                        .call(move |connection| {
                            let now = bowerbird_core::date::now_seconds();
                            leave_adopted_unmatched(connection, &bus, &id, &miss, now, Some(&by))
                        })
                        .await?;
                    return Err(OperationError::new(
                        unmatched.kind,
                        format!("{} {:?}: {}", title.kind, title.name, unmatched.reason),
                    )
                    .with_hint(
                        unmatched
                            .hint
                            .unwrap_or_else(|| suggest(&unmatched.candidates)),
                    ));
                }
            },
        };
        let today = bowerbird_core::date::today();
        let (bus, id) = (self.bus.clone(), title_id.clone());
        let (matched_id, added) = self
            .store
            .call(move |connection| {
                let before = want::parts(connection, &id)?;
                let Matched {
                    metadata,
                    namesakes,
                } = &found;
                let (matched, joined) = want::match_adopted(
                    connection,
                    &bus,
                    &id,
                    metadata,
                    *namesakes,
                    &today,
                    Some(&by),
                )?;
                if let Some(added) = joined {
                    return Ok((matched.id, added));
                }
                let after = want::parts(connection, &id)?;
                let added = after
                    .into_iter()
                    .filter(|part| !before.iter().any(|known| known.id == part.id))
                    .map(|part| part.id)
                    .collect();
                Ok((matched.id, added))
            })
            .await?;
        Ok(TitleRefreshOutput {
            refreshed: vec![RefreshedTitle {
                title_id: matched_id,
                added,
                redated: Vec::new(),
                unlisted: Vec::new(),
            }],
            refreshing: 0,
        })
    }
}

/// What to pass next, from what the source suggested.
fn suggest(found: &[TitleMetadata]) -> String {
    let mut seen = Vec::new();
    for title in found.iter().take(5) {
        let year = title.year.map(|y| format!(" ({y})")).unwrap_or_default();
        let id = match (title.ids.tmdb_id, title.ids.tvdb_id) {
            (Some(id), _) => format!("tmdb_id {id}"),
            (None, Some(id)) => format!("tvdb_id {id}"),
            (None, None) => continue,
        };
        seen.push(format!("{}{year}: {id}", title.name));
    }
    if seen.is_empty() {
        "check the name and year, or pass tmdb_id, tvdb_id or imdb_id".into()
    } else {
        format!("pass its id; the source suggests {}", seen.join(", "))
    }
}

/// What `title_refresh` runs for one matched Title; its lookup goes past the File cache (#1776).
pub async fn refresh(
    source: &dyn MetadataSource,
    store: &Store,
    bus: &EventBus,
    title_id: TitleId,
) -> Result<TitleRefreshOutput, OperationError> {
    let title = store.call(move |c| want::title(c, &title_id)).await?;
    if title.ids.is_empty() {
        return Err(OperationError::new(
            ErrorKind::Conflict,
            format!("{} is not matched", title.name),
        )
        .with_hint("want_match its Want first"));
    }
    let today = bowerbird_core::date::today();
    let refreshed = past_the_cache(refresh_one(source, store, bus, &title, &today)).await?;
    Ok(TitleRefreshOutput {
        refreshed: vec![refreshed],
        refreshing: 0,
    })
}

async fn refresh_one(
    source: &dyn MetadataSource,
    store: &Store,
    bus: &EventBus,
    title: &Title,
    today: &str,
) -> Result<RefreshedTitle, OperationError> {
    let metadata = source.lookup(title.kind, &title.ids).await?;
    let (today, bus_, id) = (today.to_owned(), bus.clone(), title.id.clone());
    let refreshed = store
        .call(move |c| want::refresh_title(c, &bus_, &id, &metadata, &today))
        .await?;
    bus.nudge(Nudge::Title {
        title_id: title.id.clone(),
    });
    Ok(RefreshedTitle {
        title_id: title.id.clone(),
        added: refreshed.added,
        redated: refreshed.redated,
        unlisted: refreshed.unlisted,
    })
}

/// One show at a time; one that fails does not stop the rest. Ends with `shows_refreshed`.
async fn refresh_shows(
    source: &dyn MetadataSource,
    store: &Store,
    bus: &EventBus,
    shows: Vec<Title>,
    by: String,
) {
    let today = bowerbird_core::date::today();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let (mut refreshed, mut added, mut redated, mut failed) = (0, 0, 0, Vec::new());
    for title in shows {
        match refresh_one(source, store, bus, &title, &today).await {
            Ok(done) => {
                refreshed += 1;
                added += count(done.added.len());
                redated += count(done.redated.len());
            }
            Err(error) => failed.push(RefreshFailure {
                title_id: title.id,
                name: title.name,
                error: error.message,
            }),
        }
    }
    let event = Event::ShowsRefreshed {
        by,
        refreshed,
        added,
        redated,
        failed,
    };
    match store.call(move |c| event_log::append(c, &event)).await {
        Ok(logged) => bus.publish(logged),
        Err(error) => tracing::error!(%error, "logging the end of a refresh of every show"),
    }
}

/// The ids a caller picked a Title by; `None` when it gave none. The IMDb id in the stored
/// form, so `want::by_ids` finds `108778` as `tt0108778`.
fn picked(
    tmdb_id: Option<u64>,
    tvdb_id: Option<u64>,
    imdb_id: Option<String>,
) -> Option<ExternalIds> {
    let ids = ExternalIds {
        tmdb_id,
        imdb_id: imdb_id.as_deref().and_then(bowerbird_core::title::imdb_id),
        tvdb_id,
    };
    (!ids.is_empty()).then_some(ids)
}
