use std::collections::{BTreeMap, HashMap};

use bowerbird_core::id::{MediaPathId, PartId, ProfileId, WantId, WarningId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, KindReceiver, Library, Limit, NoInput,
    NotSearched, Offset, Operation, OperationError, Page, Part, PartActivity, PartChange,
    PartState, Registry, RegistryError, Scope, Tag, Want, WantDetail, Warning, WarningDetail,
    WarningKind, date,
};
use bowerbird_rules::{ProfileSummary, Profiles};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::store::{Store, StoreError};
use crate::want::PartCounts;
use crate::{want, warning};

#[allow(
    clippy::too_many_arguments,
    reason = "what other areas give the Want operations; main.rs calls it once"
)]
pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    profiles: &Profiles,
    libraries: &KindReceiver<Library>,
    read_only_media_path_of: &want::ReadOnlyMediaPathOf,
    priorities_of: &want::IndexerPrioritiesOf,
    has_indexer: &want::HasIndexer,
    new_want_profiles: want::NewWantProfiles,
    set_profile_of: &want::SetProfileOf,
    match_at_of: &want::MatchAtOf,
) -> Result<(), RegistryError> {
    registry
        .register(WantAdd {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
            libraries: libraries.clone(),
            read_only_media_path_of: read_only_media_path_of.clone(),
            has_indexer: has_indexer.clone(),
            new_want_profiles,
            set_profile_of: set_profile_of.clone(),
            match_at_of: match_at_of.clone(),
        })?
        .register(ProfileList {
            store: store.clone(),
            profiles: profiles.clone(),
            new_want_profiles,
        })?
        .register(WantList {
            store: store.clone(),
            read_only_media_path_of: read_only_media_path_of.clone(),
            priorities_of: priorities_of.clone(),
            has_indexer: has_indexer.clone(),
            match_at_of: match_at_of.clone(),
        })?
        .register(WantGet {
            store: store.clone(),
            read_only_media_path_of: read_only_media_path_of.clone(),
            priorities_of: priorities_of.clone(),
            has_indexer: has_indexer.clone(),
            match_at_of: match_at_of.clone(),
        })?
        .register(WantRescope {
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(WantCancel {
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(WarningList {
            store: store.clone(),
        })?
        .register(WarningGet {
            store: store.clone(),
        })?
        .register(WarningDismiss {
            store: store.clone(),
            bus: bus.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantAddInput {
    /// `film` or `show`.
    pub kind: Kind,
    /// The Title's name as you would search for it, e.g. "Dune".
    pub name: String,
    /// Release year; tells remakes apart.
    #[serde(default)]
    pub year: Option<u16>,
    /// TMDB or IMDb ids when known. A film already stored with the same id is reused
    /// whatever its name.
    #[serde(default)]
    pub ids: ExternalIds,
    /// Which Parts to get. Default: all, and Parts announced later too; an open Want keeps
    /// its own. A film takes only "all".
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Default: the caller's New Want Profile, which profile_list names; an open Want keeps
    /// its own. Naming one makes it the New Want Profile of the caller's user, if any.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// The Media path its files go to: any Media path, usually one of title_lookup's `media_paths`. Default: the one
    /// holding its narrowest Tag, else the default Media path. Files already in a Media path keep it
    /// there.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Tags to add, as tag_add would; none the Title has is removed. A show tagged `daily`
    /// is searched by air date, one tagged `anime` by its absolute number too.
    #[serde(default)]
    pub tags: Vec<Tag>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantAddOutput {
    #[serde(flatten)]
    pub want: Want,
    /// The Title had this Want open already: the call changed only what it named that
    /// differed.
    pub existed: bool,
    /// For an open Want, what changed as its Events say it, e.g. `profile hd → 4k-preferred
    /// · searching`; null when nothing did.
    pub change: Option<String>,
    /// Why no Job will search for it, as want_get says.
    pub not_searched: Option<NotSearched>,
    /// RFC 3339, UTC: when the worker's match is due, while it is not matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_at: Option<String>,
}

pub struct WantAdd {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
    libraries: KindReceiver<Library>,
    read_only_media_path_of: want::ReadOnlyMediaPathOf,
    has_indexer: want::HasIndexer,
    new_want_profiles: want::NewWantProfiles,
    set_profile_of: want::SetProfileOf,
    match_at_of: want::MatchAtOf,
}

impl Operation for WantAdd {
    const NAME: &'static str = "want_add";
    const DESCRIPTION: &'static str = "Ask for a Title. The Want lasts until everything it \
        asks for is in the Library, then goes; the Title keeps its Profile, and a show with \
        future on is followed. A Title already known (adopted by a scan, removed, or wanted \
        before) is reused. One with an open Want answers that Want with `existed` true, and \
        changes only what the call names that differs, logged as its own operation would \
        (`profile_id` as want_set, `scope` as want_rescope); `change` says what, null when \
        nothing did, and then nothing is logged. Its files go to the Media path holding its \
        narrowest Tag unless media_path_id names another; nothing is added while that Media \
        path is read-only (a conflict naming it and the next step). A Title holding \
        everything asked for, under another Profile, is a conflict: title_set changes its \
        Profile. It answers at once: a Title not matched yet carries only what was given, and \
        gets its year, ids and Parts with want_matched when the worker matches it, one Want a \
        minute, so Wants added together wait their turn: `match_at` says when its turn is \
        due. want_match matches one now. \
        `not_searched: no_indexer`: no Job will search for it until an Indexer is added.";
    type Input = WantAddInput;
    type Output = WantAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WantAddInput,
    ) -> Result<WantAddOutput, OperationError> {
        if input.name.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        if let Some(profile_id) = &input.profile_id {
            check_profile(&self.profiles, profile_id)?;
        }
        if let Some(media_path_id) = &input.media_path_id {
            let media_paths: Vec<MediaPathId> = Library::of(&self.libraries.borrow())
                .map(|library| library.media_path_ids().cloned().collect())
                .unwrap_or_default();
            if !media_paths.contains(media_path_id) {
                let known: Vec<&str> = media_paths.iter().map(MediaPathId::as_str).collect();
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "media_path_id: no Media path {media_path_id}; known: {}",
                        known.join(", ")
                    ),
                ));
            }
        }
        let (kind, name, year, ids) = (
            input.kind,
            input.name.clone(),
            input.year,
            input.ids.clone(),
        );
        let open = self
            .store
            .call(move |connection| want::open_want_of(connection, kind, &name, year, &ids))
            .await?;
        let picked = input.profile_id.clone();
        let mut output = match open {
            Some(want_id) => self.again(&context, want_id, input).await?,
            None => self.add(&context, input).await?,
        };
        if let Some(profile_id) = picked {
            let (new_want_profiles, user) =
                (self.new_want_profiles, context.caller.user_id().clone());
            // The Want is already written and published; failing here would report it as not.
            let set = self
                .store
                .call(move |connection| (new_want_profiles.set)(connection, &user, &profile_id))
                .await;
            if let Err(error) = set {
                tracing::warn!(%error, "could not set the New Want Profile");
            }
        }
        if !output.want.matched {
            match (self.match_at_of)().await {
                Ok(mut due) => output.match_at = due.remove(&output.want.id),
                Err(error) => tracing::warn!(%error, "could not read when the match is due"),
            }
        }
        Ok(output)
    }
}

impl WantAdd {
    /// A read-only Media path refuses the call, so only `no_indexer` is left to say.
    fn not_searched(&self) -> Option<NotSearched> {
        NotSearched::of((self.has_indexer)(), false)
    }

    async fn add(
        &self,
        context: &CallContext,
        input: WantAddInput,
    ) -> Result<WantAddOutput, OperationError> {
        let profile_id = match input.profile_id {
            Some(profile_id) => profile_id,
            None => {
                let (new_want_profiles, profiles, caller) = (
                    self.new_want_profiles,
                    self.profiles.clone(),
                    context.caller.clone(),
                );
                self.store
                    .call(move |connection| {
                        want::new_want_profile(connection, new_want_profiles, &profiles, &caller)
                    })
                    .await?
            }
        };
        let picked = want::Picked {
            media_path_id: input.media_path_id,
            tags: input.tags,
        };
        let new = want::NewWant {
            kind: input.kind,
            name: input.name,
            year: input.year,
            ids: input.ids,
            scope: input.scope.unwrap_or_default(),
            profile_id,
        };
        let bus = self.bus.clone();
        let by = context.caller.to_string();
        let read_only_media_path_of = self.read_only_media_path_of.clone();
        let want = self
            .store
            .call(move |connection| {
                want::refuse_held_in_full(connection, &new)?;
                want::add_picked(
                    connection,
                    &bus,
                    new,
                    &picked,
                    &read_only_media_path_of,
                    &by,
                )
            })
            .await?;
        Ok(WantAddOutput {
            want,
            existed: false,
            change: None,
            not_searched: self.not_searched(),
            match_at: None,
        })
    }

    /// The Title's open Want, changed only where the call names something else.
    async fn again(
        &self,
        context: &CallContext,
        want_id: WantId,
        input: WantAddInput,
    ) -> Result<WantAddOutput, OperationError> {
        let by = context.caller.to_string();
        let again = want::AskAgain {
            kind: input.kind,
            ids: input.ids,
            media_path_id: input.media_path_id,
            tags: input.tags,
        };
        let (bus, read_only_media_path_of, id, asker) = (
            self.bus.clone(),
            self.read_only_media_path_of.clone(),
            want_id.clone(),
            by.clone(),
        );
        let (mut want, change) = self
            .store
            .call(move |connection| {
                want::ask_again(
                    connection,
                    &bus,
                    &id,
                    &again,
                    &read_only_media_path_of,
                    &asker,
                )
            })
            .await?;
        let mut said: Vec<String> = change.into_iter().collect();
        if let Some(scope) = input.scope.filter(|scope| *scope != want.scope) {
            let (bus, id, asker) = (self.bus.clone(), want_id.clone(), by.clone());
            let rescoped = self
                .store
                .call(move |connection| {
                    want::rescope(
                        connection,
                        &bus,
                        &id,
                        scope,
                        &date::today(),
                        want::Commit::Apply,
                        &asker,
                    )
                })
                .await?;
            said.extend(rescoped.change());
            want = rescoped.want;
        }
        let new_profile = input
            .profile_id
            .filter(|to| want.title.profile_id.as_ref() != Some(to));
        // A Scope with nothing missing fulfils the Want: its Title takes the Profile all the same.
        if let Some(profile_id) = new_profile {
            let (set, change) = (self.set_profile_of)(want.id.clone(), profile_id, by).await?;
            said.extend(change);
            want = set;
        }
        Ok(WantAddOutput {
            want,
            existed: true,
            change: (!said.is_empty()).then(|| said.join(" · ")),
            not_searched: self.not_searched(),
            match_at: None,
        })
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileListOutput {
    /// By id.
    pub profiles: Vec<ProfileSummary>,
    /// The caller's New Want Profile: what want_add uses when given none.
    pub new_want_profile_id: ProfileId,
    /// Each Profile that is some user's New Want Profile, with their names (display name,
    /// else email).
    pub new_want_users: BTreeMap<ProfileId, Vec<String>>,
    /// Titles (not removed) per Profile; a Profile no Title has is absent.
    pub titles: BTreeMap<ProfileId, u32>,
}

pub struct ProfileList {
    store: Store,
    profiles: Profiles,
    new_want_profiles: want::NewWantProfiles,
}

impl Operation for ProfileList {
    const NAME: &'static str = "profile_list";
    const DESCRIPTION: &'static str = "Every Profile a Want can use, built-in and from Config, \
        with its Levels (best first) as written and what each comes to for a two-hour film, \
        and its choose_after_hours and tolerance_percent. A Config Profile replaces a built-in \
        one of the same id. new_want_profile_id is the one the caller's last want_add named \
        while it exists, else 4k-preferred; new_want_users names, for each Profile, the users \
        whose New Want Profile it is; titles counts the Titles (not removed) that have it.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ProfileListOutput;

    async fn call(
        &self,
        context: CallContext,
        _: NoInput,
    ) -> Result<ProfileListOutput, OperationError> {
        let (new_want_profiles, profiles) = (self.new_want_profiles, self.profiles.clone());
        let (new_want_profile_id, new_want_users, titles) = self
            .store
            .call(move |connection| {
                Ok((
                    want::new_want_profile(
                        connection,
                        new_want_profiles,
                        &profiles,
                        &context.caller,
                    )?,
                    want::new_want_users(connection, new_want_profiles, &profiles)?,
                    want::titles_by_profile(connection)?,
                ))
            })
            .await?;
        Ok(ProfileListOutput {
            profiles: ProfileSummary::all(&self.profiles),
            new_want_profile_id,
            new_want_users,
            titles,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantListInput {
    /// Only Wants whose Title's name contains this, case aside.
    #[serde(default)]
    pub name: Option<String>,
    /// `state` (default) or `out` (soonest `out_date` first).
    #[serde(default)]
    pub sort: want::WantSort,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantListOutput {
    #[serde(flatten)]
    pub page: Page<WantDetail>,
}

pub struct WantList {
    store: Store,
    read_only_media_path_of: want::ReadOnlyMediaPathOf,
    priorities_of: want::IndexerPrioritiesOf,
    has_indexer: want::HasIndexer,
    match_at_of: want::MatchAtOf,
}

impl Operation for WantList {
    const NAME: &'static str = "want_list";
    const DESCRIPTION: &'static str = "List the open Wants in `state` order (needs a pick, not matched, needs help, downloading, processing, searching, missing or read-only, not out yet), or only those \
        whose name contains `name`: what is still missing or on its way. A fulfilled or \
        cancelled Want is gone; its Title stays in the Library. `needs_pick` marks one whose name fits several Titles: pass the \
        chosen tmdb_id to want_match. `read_only` marks one whose Media path (`read_only_media_path`) is \
        read-only: no Job starts for it. \
        `missed` says why the last search of a missing film or episode took nothing, in words \
        in its `lead`. `not_searched` says why no Job searches for it: `no_indexer` (none in \
        Config) or `not_placeable` (its Media path is read-only). \
        `out_date` is the day its first film or episode not out yet is out; `sort: out` \
        lists the soonest first. `match_at` is when the worker's match of one not matched is \
        due.";
    const READ_ONLY: bool = true;
    type Input = WantListInput;
    type Output = WantListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantListInput,
    ) -> Result<WantListOutput, OperationError> {
        let (offset, limit) = (input.offset, input.limit.get());
        let name = input.name.filter(|name| !name.trim().is_empty());
        let read_only_media_path_of = self.read_only_media_path_of.clone();
        let priorities = (self.priorities_of)();
        let has_indexer = (self.has_indexer)();
        let (mut wants, total) = self
            .store
            .call(move |connection| {
                let (wants, total) =
                    want::list(connection, name.as_deref(), input.sort, offset.get(), limit)?;
                let mut wants: Vec<WantDetail> = wants.into_iter().map(WantDetail::from).collect();
                for want in &mut wants {
                    want::with_searched_at(connection, want)?;
                }
                want::with_missed(connection, &mut wants)?;
                want::with_collecting(connection, &priorities, &mut wants)?;
                want::with_read_only_media_path(connection, &read_only_media_path_of, &mut wants)?;
                want::with_not_searched(
                    connection,
                    has_indexer,
                    &read_only_media_path_of,
                    &mut wants,
                )?;
                want::with_out_date(connection, &mut wants)?;
                Ok((wants, total))
            })
            .await?;
        want::with_match_at(&self.match_at_of, &mut wants).await?;
        Ok(WantListOutput {
            page: Page::new(wants, total, offset),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantGetInput {
    pub want_id: WantId,
    /// Serve the Parts outside its Scope too, as `skipped`.
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantGetOutput {
    pub want: WantDetail,
    /// The Parts in its Scope by season, or with input `skipped` every Part of the Title.
    /// A film's one group has no season.
    pub seasons: Vec<PartGroup>,
}

/// One season's Parts, counted as `title_list` counts a Title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PartGroup {
    pub season: Option<u32>,
    #[serde(flatten)]
    pub counts: PartCounts,
    pub parts: Vec<DatedPart>,
}

/// A Part with the day it is out by [`ReleaseDates::out_date`], so no page keeps a date
/// rule of its own.
///
/// [`ReleaseDates::out_date`]: bowerbird_core::plugin::ReleaseDates::out_date
#[derive(Debug, Serialize, JsonSchema)]
pub struct DatedPart {
    #[serde(flatten)]
    pub part: Part,
    /// `YYYY-MM-DD`, UTC; null with no date known.
    pub out_date: Option<String>,
    /// Out today.
    pub out: bool,
    /// From the metadata source; absent when it gives none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_minutes: Option<u32>,
    /// Searching, its Job collecting Releases to choose among: its Want counts it `choosing`.
    pub choosing: bool,
    /// Its Release taken, its Download not started: its Want counts it `queued`.
    pub queued: bool,
}

/// `parts` must be sorted by season, as `want::parts` returns them; `running` is
/// `want::running_minutes`, `activity` `want::activity`.
pub fn by_season(
    parts: Vec<Part>,
    running: &HashMap<PartId, u32>,
    activity: &HashMap<PartId, PartActivity>,
    today: &str,
) -> Vec<PartGroup> {
    let mut groups: Vec<PartGroup> = Vec::new();
    for part in parts {
        let adds = activity.get(&part.id);
        let dated = DatedPart {
            out_date: part.release_dates.out_date(),
            out: part.release_dates.is_out(today),
            running_minutes: running.get(&part.id).copied(),
            choosing: adds.is_some_and(|a| a.choosing),
            queued: adds.is_some_and(|a| a.queued),
            part,
        };
        match groups.last_mut() {
            Some(group) if group.season == dated.part.season => group.parts.push(dated),
            _ => groups.push(PartGroup {
                season: dated.part.season,
                counts: PartCounts::default(),
                parts: vec![dated],
            }),
        }
    }
    for group in &mut groups {
        group.counts = PartCounts::of(group.parts.iter().map(|dated| &dated.part), today);
    }
    groups
}

pub struct WantGet {
    store: Store,
    read_only_media_path_of: want::ReadOnlyMediaPathOf,
    priorities_of: want::IndexerPrioritiesOf,
    has_indexer: want::HasIndexer,
    match_at_of: want::MatchAtOf,
}

impl Operation for WantGet {
    const NAME: &'static str = "want_get";
    const DESCRIPTION: &'static str = "Get one open Want: its Title, Profile, Scope and \
        progress, with the Parts in its Scope (`skipped: true` adds the rest), each with its \
        release dates, `out_date` and `running_minutes`; the Want's `out_date` is the soonest of its Parts not out yet. `needs_pick`: its name fits several Titles; \
        match_attempt_list has them, want_match with a tmdb_id picks one. \
        `read_only`: its Media path (`read_only_media_path`) is read-only, so no Job starts for it. \
        `missed` says why the last search of a missing film or episode took nothing: \
        how many distinct releases, why each group was ruled out, and the best that missed; \
        `lead` in a few words, `words` with the closest release and the indexers not searched. \
        `not_searched`: why no Job searches for it, as want_list says. \
        `match_at` is when the worker's match of one not matched is due.";
    const READ_ONLY: bool = true;
    type Input = WantGetInput;
    type Output = WantGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantGetInput,
    ) -> Result<WantGetOutput, OperationError> {
        let read_only_media_path_of = self.read_only_media_path_of.clone();
        let priorities = (self.priorities_of)();
        let has_indexer = (self.has_indexer)();
        let mut output = self
            .store
            .call(move |connection| {
                let mut want = WantDetail::from(want::get(connection, &input.want_id)?);
                want::with_searched_at(connection, &mut want)?;
                want::with_missed(connection, std::slice::from_mut(&mut want))?;
                want::with_collecting(connection, &priorities, std::slice::from_mut(&mut want))?;
                want::with_read_only_media_path(
                    connection,
                    &read_only_media_path_of,
                    std::slice::from_mut(&mut want),
                )?;
                want::with_not_searched(
                    connection,
                    has_indexer,
                    &read_only_media_path_of,
                    std::slice::from_mut(&mut want),
                )?;
                want::with_out_date(connection, std::slice::from_mut(&mut want))?;
                let title_id = &want.want.title.id;
                let mut parts = want::parts(connection, title_id)?;
                if !input.skipped {
                    parts.retain(|part| part.state != PartState::Skipped);
                }
                let running = want::running_minutes(connection, title_id)?;
                let activity = want::activity(connection, title_id)?;
                Ok(WantGetOutput {
                    want,
                    seasons: by_season(parts, &running, &activity, &date::today()),
                })
            })
            .await?;
        want::with_match_at(&self.match_at_of, std::slice::from_mut(&mut output.want)).await?;
        Ok(output)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantRescopeInput {
    pub want_id: WantId,
    pub scope: Scope,
    /// Report what would change, change nothing.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantRescopeOutput {
    pub want: Want,
    /// Parts leaving `skipped`, with the state each takes.
    pub unskipped: Vec<PartChange>,
    /// Parts becoming `skipped`, with the state each had.
    pub skipped: Vec<PartChange>,
    /// Nothing in the new Scope is missing, so the Want is gone.
    pub fulfilled: bool,
    /// False for a plan.
    pub applied: bool,
    /// The Parts moved, e.g. `3 parts skipped · 1 back`, or `scope changed` when none did; null
    /// for a plan and for the Scope it had: nothing is logged.
    pub change: Option<String>,
}

pub struct WantRescope {
    store: Store,
    bus: EventBus,
}

impl Operation for WantRescope {
    const NAME: &'static str = "want_rescope";
    const DESCRIPTION: &'static str = "Change which Parts a Want covers. Parts outside become \
        skipped, Parts back inside take their real state; media files, Jobs and history stay. \
        future also sets whether the show is followed. A Scope with nothing missing fulfils \
        the Want. Use plan to see which Parts would move. The Scope it has already, moving \
        no Part, changes nothing: `change` null.";
    type Input = WantRescopeInput;
    type Output = WantRescopeOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WantRescopeInput,
    ) -> Result<WantRescopeOutput, OperationError> {
        let bus = self.bus.clone();
        let by = context.caller.to_string();
        let today = date::today();
        let commit = if input.plan {
            want::Commit::Plan
        } else {
            want::Commit::Apply
        };
        let rescoped = self
            .store
            .call(move |connection| {
                want::rescope(
                    connection,
                    &bus,
                    &input.want_id,
                    input.scope,
                    &today,
                    commit,
                    &by,
                )
            })
            .await?;
        let applied = commit == want::Commit::Apply;
        let change = rescoped.change().filter(|_| applied);
        Ok(WantRescopeOutput {
            want: rescoped.want,
            unskipped: rescoped.unskipped,
            skipped: rescoped.skipped,
            fulfilled: rescoped.fulfilled,
            applied,
            change,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantCancelInput {
    pub want_id: WantId,
}

pub struct WantCancel {
    store: Store,
    bus: EventBus,
}

impl Operation for WantCancel {
    const NAME: &'static str = "want_cancel";
    const DESCRIPTION: &'static str = "Withdraw a Want: it is gone, a running Job stops at \
        its next step, and a show stops being followed. Files already in the Library stay. \
        Returns the Want as it was.";
    type Input = WantCancelInput;
    type Output = Want;

    async fn call(
        &self,
        context: CallContext,
        input: WantCancelInput,
    ) -> Result<Want, OperationError> {
        let bus = self.bus.clone();
        let by = context.caller.to_string();
        Ok(self
            .store
            .call(move |connection| want::cancel(connection, &bus, &input.want_id, &by))
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningListInput {
    /// Only this Want's Warnings.
    #[serde(default)]
    pub want_id: Option<WantId>,
    /// true: only dismissed ones; false: only those not dismissed. Default: both.
    #[serde(default)]
    pub dismissed: Option<bool>,
    /// Newest first instead of oldest first.
    #[serde(default)]
    pub newest_first: bool,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WarningListOutput {
    #[serde(flatten)]
    pub page: Page<WarningDetail>,
}

pub struct WarningList {
    store: Store,
}

impl Operation for WarningList {
    const NAME: &'static str = "warning_list";
    const DESCRIPTION: &'static str = "List open Warnings, oldest first: what a person should \
        look at and decide on, with the answers each takes. A dismissed one is still open; \
        `dismissed` filters on it. `client_unavailable` says the download client is off, not \
        answering or refused its login (`client`, why in `reason`), and keeps its id across \
        restarts until the client answers; `read_only` names a Media path the Probe found \
        read-only.";
    const READ_ONLY: bool = true;
    type Input = WarningListInput;
    type Output = WarningListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WarningListInput,
    ) -> Result<WarningListOutput, OperationError> {
        let (warnings, total) = self
            .store
            .call(move |connection| {
                let filter = warning::WarningFilter {
                    want_id: input.want_id.as_ref(),
                    dismissed: input.dismissed,
                    newest_first: input.newest_first,
                };
                let (warnings, total) =
                    warning::list_page(connection, filter, input.offset.get(), input.limit.get())?;
                let warnings = warnings
                    .into_iter()
                    .map(|warning| detail(connection, warning))
                    .collect::<Result<_, _>>()?;
                Ok((warnings, total))
            })
            .await?;
        Ok(WarningListOutput {
            page: Page::new(warnings, total, input.offset),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningGetInput {
    /// From warning_list.
    pub warning_id: WarningId,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningDismissInput {
    /// From warning_list.
    pub warning_id: WarningId,
}

pub struct WarningGet {
    store: Store,
}

impl Operation for WarningGet {
    const NAME: &'static str = "warning_get";
    const DESCRIPTION: &'static str = "One open Warning. Not found once it is answered or closed.";
    const READ_ONLY: bool = true;
    type Input = WarningGetInput;
    type Output = WarningDetail;

    async fn call(
        &self,
        _: CallContext,
        input: WarningGetInput,
    ) -> Result<WarningDetail, OperationError> {
        Ok(self
            .store
            .call(move |connection| {
                detail(connection, warning::get(connection, &input.warning_id)?)
            })
            .await?)
    }
}

fn detail(connection: &Connection, warning: Warning) -> Result<WarningDetail, StoreError> {
    let title_want = match &warning.title {
        Some(title) if warning.kind == WarningKind::FileGone => {
            want::of_title(connection, &title.id)?
        }
        _ => None,
    };
    Ok(WarningDetail {
        warning,
        title_want,
    })
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WarningDismissOutput {
    #[serde(flatten)]
    pub warning: Warning,
    /// `dismissed`; null when it was already: nothing is logged.
    pub change: Option<String>,
}

pub struct WarningDismiss {
    store: Store,
    bus: EventBus,
}

impl Operation for WarningDismiss {
    const NAME: &'static str = "warning_dismiss";
    const DESCRIPTION: &'static str = "Dismiss a Warning: it leaves the top of the Library but \
        stays open and can still be answered. Records who and when. Raising it again (its \
        condition back, or another of its kind about the same Title or Media path) clears \
        this. One dismissed already stays as it was: `change` null.";
    type Input = WarningDismissInput;
    type Output = WarningDismissOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WarningDismissInput,
    ) -> Result<WarningDismissOutput, OperationError> {
        let bus = self.bus.clone();
        let by = context.caller.to_string();
        let (warning, changed) = self
            .store
            .call(move |connection| warning::dismiss(connection, &bus, &input.warning_id, &by))
            .await?;
        Ok(WarningDismissOutput {
            warning,
            change: changed.then(|| "dismissed".to_owned()),
        })
    }
}

/// A typo would otherwise surface only later, as a failed Job.
/// `invalid_input` for a Profile that is not configured.
pub fn check_profile(profiles: &Profiles, profile_id: &ProfileId) -> Result<(), OperationError> {
    match profiles.get(profile_id) {
        Ok(_) => Ok(()),
        Err(error) if error.kind == ErrorKind::NotFound => Err(OperationError {
            kind: ErrorKind::InvalidInput,
            message: format!("profile_id: {}", error.message),
            ..error
        }),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{Caller, PartState};

    use super::*;
    use crate::testing;

    fn context() -> CallContext {
        CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        }
    }

    #[tokio::test]
    async fn a_file_gone_warning_carries_its_titles_open_want() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (dune_want, heat) = store
            .call(|connection| {
                let bus = EventBus::default();
                let dune = want::add(
                    connection,
                    &bus,
                    want::NewWant {
                        kind: Kind::Film,
                        name: "Dune".into(),
                        year: Some(2021),
                        ids: ExternalIds::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("hd"),
                    },
                    "local",
                )?;
                let (heat, _) = want::title_for(
                    connection,
                    Kind::Film,
                    "Heat",
                    Some(1995),
                    &ExternalIds::default(),
                )?
                .unwrap();
                for title_id in [&dune.title.id, &heat] {
                    let part_id = want::film_part(connection, title_id)?;
                    want::set_part_state(connection, &part_id, PartState::Skipped)?;
                    warning::raise(
                        connection,
                        &warning::NewWarning {
                            kind: WarningKind::FileGone,
                            subject: warning::Subject::Title(title_id.clone()),
                            want_id: None,
                            part_ids: vec![part_id],
                            paths: Vec::new(),
                            reason: None,
                            client: None,
                            message: "gone".into(),
                        },
                    )?;
                }
                Ok((dune.id, heat))
            })
            .await
            .unwrap();

        let listed = WarningList {
            store: store.clone(),
        }
        .call(
            context(),
            WarningListInput {
                want_id: None,
                dismissed: None,
                newest_first: false,
                offset: Offset::default(),
                limit: Limit::default(),
            },
        )
        .await
        .unwrap()
        .page
        .items;
        let wants: Vec<_> = listed
            .iter()
            .map(|w| {
                let name = w.warning.title.as_ref().map(|t| t.name.as_str());
                (name, w.title_want.as_ref().map(|want| want.id.clone()))
            })
            .collect();
        assert_eq!(
            wants,
            [(Some("Dune"), Some(dune_want)), (Some("Heat"), None)]
        );

        let heat_warning = listed
            .iter()
            .find(|w| w.warning.title.as_ref().is_some_and(|t| t.id == heat))
            .unwrap();
        let got = WarningGet { store }
            .call(
                context(),
                WarningGetInput {
                    warning_id: heat_warning.warning.id.clone(),
                },
            )
            .await
            .unwrap();
        assert_eq!(&got, heat_warning);
    }

    /// It would end fulfilled having searched nothing (#640).
    #[tokio::test]
    async fn a_want_for_a_held_title_under_another_profile_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        store
            .call(|c| {
                let heat = |profile: &str| want::NewWant {
                    kind: Kind::Film,
                    name: "Heat".into(),
                    year: Some(1995),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new(profile),
                };
                let (id, _) =
                    want::title_for(c, Kind::Film, "Heat", Some(1995), &ExternalIds::default())?
                        .unwrap();
                let change = want::TitleChange {
                    profile_id: Some(ProfileId::new("hd")),
                    ..want::TitleChange::default()
                };
                want::set_title_in(c, &id, &change)?;
                let part = want::film_part(c, &id)?;
                want::set_part_state(c, &part, PartState::Available)?;

                assert!(want::refuse_held_in_full(c, &heat("hd")).is_ok(), "same");
                let refused = want::refuse_held_in_full(c, &heat("4k")).unwrap_err();
                assert!(
                    matches!(&refused, StoreError::Conflict(m) if m.contains("title_set")),
                    "{refused}"
                );
                want::set_part_state(c, &part, PartState::Missing)?;
                assert!(want::refuse_held_in_full(c, &heat("4k")).is_ok(), "missing");
                Ok(())
            })
            .await
            .unwrap();
    }
}
