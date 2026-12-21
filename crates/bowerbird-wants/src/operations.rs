use std::collections::{BTreeMap, HashMap, HashSet};

use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId, WantId, WarningId};
use bowerbird_core::part;
use bowerbird_core::plugin::ReleaseDates;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, KindReceiver, Library, Limit, NoInput,
    NotSearched, Nudge, Offset, Operation, OperationError, Page, Part, PartActivity, PartChange,
    PartState, Registry, RegistryError, Scope, Span, Tag, Want, WantDetail, WantState, Warning,
    WarningDetail, date,
};
use bowerbird_rules::{LanguagesOf, ProfileSummary, Profiles};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::want::PartCounts;
use crate::{want, warning};
use bowerbird_core::store::{Store, StoreError};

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
    served: &want::Served,
    order_of: &want::TrackerOrderOf,
    languages_of: &LanguagesOf,
    ask_again_of: &want::AskAgainOf,
    match_at_of: &want::MatchAtOf,
    search_at_of: &want::SearchAtOf,
    adopt_kept_of: &want::AdoptKeptOf,
    pick_of: &want::PickOf,
    remove_refused_of: &bowerbird_core::RemoveRefusedOf<ProfileId>,
) -> Result<(), RegistryError> {
    registry
        .register(WantAdd {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
            libraries: libraries.clone(),
            served: served.clone(),
            ask_again_of: ask_again_of.clone(),
            match_at_of: match_at_of.clone(),
            adopt_kept_of: adopt_kept_of.clone(),
            pick_of: pick_of.clone(),
        })?
        .register(ProfileList {
            store: store.clone(),
            profiles: profiles.clone(),
            remove_refused_of: remove_refused_of.clone(),
        })?
        .register(NewWantProfileSet {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
        })?
        .register(WantList {
            store: store.clone(),
            served: served.clone(),
            profiles: profiles.clone(),
            order_of: order_of.clone(),
            languages_of: languages_of.clone(),
            match_at_of: match_at_of.clone(),
            search_at_of: search_at_of.clone(),
        })?
        .register(WantGet {
            store: store.clone(),
            served: served.clone(),
            profiles: profiles.clone(),
            order_of: order_of.clone(),
            languages_of: languages_of.clone(),
            match_at_of: match_at_of.clone(),
            search_at_of: search_at_of.clone(),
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
            served: served.clone(),
        })?
        .register(WarningGet {
            store: store.clone(),
            served: served.clone(),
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
    /// Which Parts to get. Default: all, and Parts announced later too. A Title's Want widens
    /// to it; with none named it keeps its own unless canceled. A film takes only "all". One
    /// that asks for nothing is refused.
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Default: the caller's New Want Profile, which profile_list names; a Want keeps
    /// its own. Naming one sets this Want's Profile only.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// The Media path its files go to: any Media path, usually one of title_lookup's `media_paths`.
    /// Default: the first Media path with a placement rule the Title matches. Files already in a
    /// Media path stay there.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Tags to add, as tag_add would, refused alike over 40 characters; none the Title has
    /// is removed. A show tagged `daily` is searched by air date, one tagged `anime` by its
    /// absolute number too.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Pick Release: the Release to take, by its name as release_list lists it, in place
    /// of the one Bowerbird would choose. Needs `ids`. Its Job takes it even when the
    /// Profile rules it out, and its file is kept as your choice. Absent, or nothing to
    /// pick: Best Release.
    #[serde(default)]
    pub release_name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantAddOutput {
    #[serde(flatten)]
    pub want: Want,
    /// The Title had this Want already: the call widened it and changed only what it named
    /// that differed.
    pub existed: bool,
    /// For a Want it had, what changed as its Events say it, e.g. `profile hd → 4k-web
    /// · searching`; null when nothing did, and then nothing is logged.
    pub change: Option<String>,
    /// Why no Job will search for it, as want_get says.
    pub not_searched: Option<NotSearched>,
    /// RFC 3339, UTC: when the worker's match is due, while it is not matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_at: Option<String>,
    /// With `release_name`: true when that Release is taken, false when there was nothing
    /// to pick and Bowerbird chooses (Best Release).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<bool>,
}

pub struct WantAdd {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
    libraries: KindReceiver<Library>,
    served: want::Served,
    ask_again_of: want::AskAgainOf,
    match_at_of: want::MatchAtOf,
    adopt_kept_of: want::AdoptKeptOf,
    pick_of: want::PickOf,
}

impl Operation for WantAdd {
    const NAME: &'static str = "want_add";
    const DESCRIPTION: &'static str = "Ask for a Title. A Title has one Want for life: it \
        reads done once everything it asks for is in the Library and its Scope cannot grow, \
        and stays. A Title already known (adopted, removed, or wanted before) is reused; one \
        with a Want answers that Want with `existed` true: `scope` widens it to the union of \
        the two, reopening a done or canceled one, and `profile_id` changes its Profile as \
        want_set does. Nothing is added while its Media path is read-only. It answers at once: \
        a Title not matched yet gets its year, ids and Parts when the worker matches it, one \
        Want a minute (`match_at`); want_match matches one now. With release_name (Pick \
        release) it is matched at once and takes that Release as want_search does; with \
        nothing to pick it is added on Best Release, `picked: false`. A name no Tracker lists \
        while others are, one a pick may not take, or one for a Part the Title lacks, is \
        refused before anything is written.";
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
        if let Some(scope) = &input.scope {
            check_asks_something(scope)?;
        }
        if let Some(profile_id) = &input.profile_id {
            check_profile(&self.profiles, profile_id)?;
        }
        Tag::check_added(&input.tags)?;
        let pick = input.release_name.clone();
        if pick.as_ref().is_some_and(|name| name.trim().is_empty()) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "release_name is empty: Pick Release needs the Release to take",
            ));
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
        let named = self
            .store
            .call(move |connection| want::want_of_named(connection, kind, &name, year, &ids))
            .await?;
        let asked_pick = pick.is_some();
        let pick = match pick {
            Some(name) => {
                // A Title with no Profile, as one set Locked, takes the caller's New
                // Want Profile in `again`: check the pick under it.
                let held = match (&input.profile_id, &named) {
                    (Some(profile_id), _) => Some(profile_id.clone()),
                    (None, Some(want_id)) => {
                        let id = want_id.clone();
                        self.store
                            .call(move |c| want::get(c, &id))
                            .await?
                            .title
                            .profile_id
                    }
                    (None, None) => None,
                };
                let profile_id = match held {
                    Some(profile_id) => profile_id,
                    None => self.new_want_profile(&context).await?,
                };
                let check = want::PickCheck {
                    kind: input.kind,
                    ids: input.ids.clone(),
                    profile_id,
                    tags: input.tags.clone(),
                    name: name.clone(),
                };
                match (self.pick_of.listed)(check).await? {
                    want::PickAnswer::Take => Some(name),
                    want::PickAnswer::BestRelease => None,
                }
            }
            None => None,
        };
        let took = asked_pick.then_some(pick.is_some());
        let fresh = named.is_none();
        let mut output = match named {
            Some(want_id) => self.again(&context, want_id, input).await?,
            None => self.add(&context, input).await?,
        };
        if let Some(name) = pick
            && let Err(error) =
                (self.pick_of.take)(output.want.id.clone(), name, context.caller.clone()).await
        {
            // Checked above, so rare. A Want left open would get Best Release, which the
            // person did not ask for; a Title keeps its one Want, so cancel rather than delete.
            if fresh {
                let (bus, id, by) = (
                    self.bus.clone(),
                    output.want.id.clone(),
                    context.caller.to_string(),
                );
                self.store
                    .call(move |c| want::cancel(c, &bus, &id, &by))
                    .await?;
            }
            return Err(error);
        }
        let (served, id) = (self.served.clone(), output.want.id.clone());
        let stated = self
            .store
            .call(move |connection| {
                let mut detail = WantDetail::from(want::get(connection, &id)?);
                want::with_state(connection, &served, std::slice::from_mut(&mut detail))?;
                Ok(detail)
            })
            .await;
        // Written and published already, as above: a failed read keeps the stored word.
        match stated {
            Ok(detail) => {
                output.want = detail.want;
                output.not_searched = detail.not_searched;
            }
            Err(error) => tracing::warn!(%error, "could not read the Want's state"),
        }
        if !output.want.matched {
            match (self.match_at_of)().await {
                Ok(mut due) => output.match_at = due.remove(&output.want.id),
                Err(error) => tracing::warn!(%error, "could not read when the match is due"),
            }
        }
        output.picked = took;
        Ok(output)
    }
}

impl WantAdd {
    /// Answered when `with_state` fails: a read-only Media path refuses the call, so only
    /// `no_tracker` and `not_matched` are left to say.
    fn not_searched(&self, want: &Want) -> Option<NotSearched> {
        NotSearched::of((self.served.has_indexer)(&want.title), want.matched, None)
    }

    async fn new_want_profile(&self, context: &CallContext) -> Result<ProfileId, StoreError> {
        let (profiles, caller) = (self.profiles.clone(), context.caller.clone());
        self.store
            .call(move |connection| want::new_want_profile(connection, &profiles, &caller))
            .await
    }

    async fn add(
        &self,
        context: &CallContext,
        input: WantAddInput,
    ) -> Result<WantAddOutput, OperationError> {
        let profile_id = match input.profile_id {
            Some(profile_id) => profile_id,
            None => self.new_want_profile(context).await?,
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
        let (unplaceable_of, adopt_kept_of, profiles) = (
            self.served.unplaceable_of.clone(),
            self.adopt_kept_of.clone(),
            self.profiles.clone(),
        );
        let want = self
            .store
            .call(move |connection| {
                recheck_profile(&profiles, &new.profile_id)?;
                want::add_picked(
                    connection,
                    &bus,
                    new,
                    &picked,
                    &unplaceable_of,
                    &adopt_kept_of,
                    &by,
                )
            })
            .await?;
        Ok(WantAddOutput {
            not_searched: self.not_searched(&want),
            want,
            existed: false,
            change: None,
            match_at: None,
            picked: None,
        })
    }

    /// The Title's Want, widened to the Scope named and changed only where the call names
    /// something else. A canceled one with no Scope named takes the default.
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
        let (bus, unplaceable_of, adopt_kept_of, id, asker) = (
            self.bus.clone(),
            self.served.unplaceable_of.clone(),
            self.adopt_kept_of.clone(),
            want_id.clone(),
            by.clone(),
        );
        // Done is read past a running upgrade's working word, as `fulfill` reads it.
        let (mut want, change, was_done) = self
            .store
            .call(move |connection| {
                let (want, change) = want::ask_again(
                    connection,
                    &bus,
                    &id,
                    &again,
                    &unplaceable_of,
                    &adopt_kept_of,
                    &asker,
                )?;
                let done = want::reads_done(connection, &want)?;
                Ok((want, change, done))
            })
            .await?;
        let mut said: Vec<String> = change.into_iter().collect();
        // `ask_again` leaves a canceled Want canceled until `widen`.
        let was_canceled = want.state == WantState::Canceled;
        let asked = match input.scope {
            None if want.scope.is_empty() => Some(Scope::default()),
            asked => asked,
        };
        if let Some(asked) = asked {
            let (bus, id, asker) = (self.bus.clone(), want_id.clone(), by.clone());
            let widened = self
                .store
                .call(move |connection| {
                    want::widen(connection, &bus, &id, &asked, &date::today(), &asker)
                })
                .await?;
            said.extend(widened.change());
            want = widened.want;
        }
        let new_profile = match input.profile_id {
            Some(to) => Some(to).filter(|to| want.title.profile_id.as_ref() != Some(to)),
            // A canceled Want's Title may since have been set Locked.
            None if want.title.profile_id.is_none() => Some(self.new_want_profile(context).await?),
            None => None,
        };
        // Asking is the sign it is wanted now: a reopened Want's held files its Profile wants
        // better are searched at once (#1365), as a new Profile's are. So are those of a
        // canceled one that what it holds makes done at once (#2437), as for a held film given
        // a Profile (BEHAVIORS 2.11); its missing Parts are `asked` and searched anyway.
        let search_held = (was_done || was_canceled) && want.state != WantState::Canceled && {
            let read = want.clone();
            let done = self
                .store
                .call(move |connection| want::reads_done(connection, &read))
                .await?;
            if was_canceled { done } else { !done }
        };
        // A Scope with nothing missing fulfills the Want: its Title takes the Profile all the same.
        if new_profile.is_some() || search_held {
            let (set, change) = (self.ask_again_of)(want.id.clone(), new_profile, by).await?;
            said.extend(change);
            want = set;
        }
        Ok(WantAddOutput {
            not_searched: self.not_searched(&want),
            want,
            existed: true,
            change: (!said.is_empty()).then(|| said.join(" · ")),
            match_at: None,
            picked: None,
        })
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileListOutput {
    /// By id.
    pub profiles: Vec<ProfileSummary>,
    /// The caller's New Want Profile: what want_add uses when given none.
    pub new_want_profile_id: ProfileId,
    /// Titles (not removed) per Profile; a Profile no Title has is absent.
    pub titles: BTreeMap<ProfileId, u32>,
    /// What settings_save would refuse removing a Config Profile for; one it takes is absent.
    pub remove_refused: BTreeMap<ProfileId, Vec<String>>,
}

pub struct ProfileList {
    store: Store,
    profiles: Profiles,
    remove_refused_of: bowerbird_core::RemoveRefusedOf<ProfileId>,
}

impl Operation for ProfileList {
    const NAME: &'static str = "profile_list";
    const DESCRIPTION: &'static str = "Every Profile a Want can use, built-in and from Config, \
        with its Levels (best first) as written and what each comes to for a two-hour film, \
        and its choose_after and tolerance. A Config Profile replaces a built-in \
        one of the same id. new_want_profile_id is the caller's New Want Profile: the one \
        new_want_profile_set last named, while it exists, else 4k-web; titles \
        counts the Titles (not removed) that have it.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ProfileListOutput;

    async fn call(
        &self,
        context: CallContext,
        _: NoInput,
    ) -> Result<ProfileListOutput, OperationError> {
        let profiles = self.profiles.clone();
        let summaries = ProfileSummary::all(&self.profiles);
        let (new_want_profile_id, titles) = self
            .store
            .call(move |connection| {
                Ok((
                    want::new_want_profile(connection, &profiles, &context.caller)?,
                    want::titles_by_profile(connection)?,
                ))
            })
            .await?;
        let files = (summaries.iter())
            .filter(|profile| profile.origin != bowerbird_core::config::ItemOrigin::Builtin)
            .map(|profile| profile.id.clone())
            .collect();
        let remove_refused = (self.remove_refused_of)(files).await?;
        Ok(ProfileListOutput {
            profiles: summaries,
            new_want_profile_id,
            titles,
            remove_refused,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewWantProfileSetInput {
    pub profile_id: ProfileId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NewWantProfileSetOutput {
    /// The caller's New Want Profile now.
    pub new_want_profile_id: ProfileId,
    /// E.g. `New Want Profile 4k-web → 1080p`; null when it already was.
    pub change: Option<String>,
}

pub struct NewWantProfileSet {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for NewWantProfileSet {
    const NAME: &'static str = "new_want_profile_set";
    const DESCRIPTION: &'static str = "Make a Profile the caller's New Want Profile: the one \
        want_add uses when given none, which the web UI calls Default. Other users keep theirs. \
        Nothing else changes it.";
    type Input = NewWantProfileSetInput;
    type Output = NewWantProfileSetOutput;

    async fn call(
        &self,
        context: CallContext,
        input: NewWantProfileSetInput,
    ) -> Result<NewWantProfileSetOutput, OperationError> {
        self.profiles.get(&input.profile_id)?;
        let profiles = self.profiles.clone();
        let profile_id = input.profile_id.clone();
        let change = self
            .store
            .call(move |connection| {
                let was = want::new_want_profile(connection, &profiles, &context.caller)?;
                if was == profile_id {
                    return Ok(None);
                }
                let user = context.caller.user_id();
                bowerbird_auth::new_want_profile::set(connection, user, &profile_id)?;
                Ok(Some(format!("New Want Profile {was} → {profile_id}")))
            })
            .await?;
        if change.is_some() {
            self.bus.nudge(Nudge::NewWantProfile);
        }
        Ok(NewWantProfileSetOutput {
            new_want_profile_id: input.profile_id,
            change,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantListInput {
    /// Only Wants whose Title's name contains this, case and punctuation aside.
    #[serde(default)]
    pub name: Option<String>,
    /// Only Wants in these states. Default: the open ones, neither fulfilled (`done_at` on a
    /// matched Want, an `off_target` one too) nor canceled.
    #[serde(default)]
    pub states: Option<Vec<WantState>>,
    /// Orders the whole list before paging; ties go by `state`.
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
    pub page: Page<ListedWant>,
    /// Every Want whose name contains `name`, whatever `states` keeps: one row per state
    /// some Want is in, in `state` order.
    pub by_state: Vec<want::StateCount>,
    /// How many of the Wants `by_state` counts are open, whatever `states` is.
    pub open: u32,
}

/// A Want as `want_list` lists it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedWant {
    #[serde(flatten)]
    pub want: WantDetail,
    /// Its Title as `title_list` counts it, so a page draws it as the Library does.
    pub summary: want::TitleSummary,
}

pub struct WantList {
    store: Store,
    served: want::Served,
    profiles: Profiles,
    order_of: want::TrackerOrderOf,
    languages_of: LanguagesOf,
    match_at_of: want::MatchAtOf,
    search_at_of: want::SearchAtOf,
}

impl Operation for WantList {
    const NAME: &'static str = "want_list";
    const DESCRIPTION: &'static str = "List Wants, needing a person first; `states` keeps \
        only those states, by default the open ones (not fulfilled, off_target too, and not \
        canceled), and `name` those whose name contains it. `by_state` counts every Want of that name by state. \
        `needs_pick`: pass the chosen tmdb_id to want_match. Each says why its last search \
        took nothing, the best Release it saw, and when the worker matches or searches it \
        next.";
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
        let served = self.served.clone();
        let order_of = self.order_of.clone();
        let profiles = self.profiles.clone();
        let languages = (self.languages_of)();
        let due = want::Due::of(&self.match_at_of, &self.search_at_of).await?;
        let listed = self
            .store
            .call(move |connection| {
                let mut listed = want::list(
                    connection,
                    name.as_deref(),
                    input.states.as_deref(),
                    input.sort,
                    &served,
                    &due,
                    offset.get(),
                    limit,
                )?;
                want::with_detail(
                    connection,
                    &profiles,
                    &order_of,
                    &languages,
                    &mut listed.wants,
                )?;
                let summaries = want::want_summaries(connection, &listed.wants)?;
                Ok((listed, summaries))
            })
            .await?;
        let (listed, summaries) = listed;
        let items = listed
            .wants
            .into_iter()
            .zip(summaries)
            .map(|(want, summary)| ListedWant { want, summary })
            .collect();
        Ok(WantListOutput {
            page: Page::new(items, listed.total, offset),
            by_state: listed.by_state,
            open: listed.open,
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
    /// Why its Parts that read Needs help do, one entry per cause.
    pub needs_help: Vec<want::NeedsHelp>,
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
    /// Out today (`part::is_out`): a held Part is, whatever its dates.
    pub out: bool,
    /// From the metadata source; absent when it gives none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running: Option<Span>,
    /// Searching, its Job choosing among Releases: its Want counts it `choosing`.
    pub choosing: bool,
    /// Its Release taken, its Download not started: its Want counts it `queued`.
    pub queued: bool,
    /// Its Release is a Shadow choice: its Want counts it `shadowed`.
    pub shadowed: bool,
    /// Missing, and its last search found only Unsure Releases for it (`want::unsure`).
    pub unsure: bool,
    /// Its Want counts it `stopped`.
    pub stopped: bool,
}

/// `parts` must be sorted by season, as `want::parts` returns them; `running` is
/// `want::running_minutes`, `activity` `want::activity`, `unsure` `want::unsure`.
/// Without `skipped`, Skipped Parts are left out, though `out` still reads them.
pub fn by_season(
    parts: Vec<Part>,
    skipped: bool,
    running: &HashMap<PartId, u32>,
    activity: &HashMap<PartId, PartActivity>,
    unsure: &HashSet<PartId>,
    film_year: Option<u16>,
    today: &str,
) -> Vec<PartGroup> {
    let outs: Vec<(bool, Option<String>)> = (parts.iter())
        .map(|part| {
            let out = part::is_out(part, &parts, film_year, Some(part.state), today);
            (out, part::out_day(part, &parts, film_year).map(date::date))
        })
        .collect();
    let mut groups: Vec<PartGroup> = Vec::new();
    for (mut part, (out, out_date)) in parts.into_iter().zip(outs) {
        if !skipped && part.state == PartState::Skipped {
            continue;
        }
        let adds = activity.get(&part.id);
        // Served as its Want counts it (`PartActivity::state`).
        if adds.is_some_and(|a| a.state == PartState::Downloading) {
            part.state = PartState::Downloading;
        }
        let dated = DatedPart {
            out_date,
            out,
            running: running.get(&part.id).map(|minutes| Span::minutes(*minutes)),
            choosing: adds.is_some_and(|a| a.choosing),
            queued: adds.is_some_and(|a| a.queued),
            shadowed: adds.is_some_and(|a| a.shadowed),
            unsure: unsure.contains(&part.id) && part.state == PartState::Missing,
            stopped: adds.is_some_and(|a| a.stopped) && part.state == PartState::Missing,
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
        let shadowed = (group.parts.iter())
            .filter(|dated| dated.shadowed)
            .map(|dated| dated.part.id.clone())
            .collect();
        group.counts = PartCounts::of(
            group.parts.iter().map(|dated| &dated.part),
            &shadowed,
            film_year,
            today,
        );
    }
    groups
}

pub struct WantGet {
    store: Store,
    served: want::Served,
    profiles: Profiles,
    order_of: want::TrackerOrderOf,
    languages_of: LanguagesOf,
    match_at_of: want::MatchAtOf,
    search_at_of: want::SearchAtOf,
}

impl Operation for WantGet {
    const NAME: &'static str = "want_get";
    const DESCRIPTION: &'static str = "Get one Want: its Title, Profile, Scope and \
        progress, with the Parts in its Scope (`skipped: true` adds the rest). `needs_pick`: \
        its name fits several Titles; match_attempt_list has them, want_match with a tmdb_id \
        picks one. `missed` says why the last search of a missing film or episode took \
        nothing, `needs_help` why each Part that reads Needs help does. A Want deleted when \
        fulfilled or canceled, before Wants stayed, answers as its last want_fulfilled or \
        want_canceled left it, with no `seasons`.";
    const READ_ONLY: bool = true;
    type Input = WantGetInput;
    type Output = WantGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantGetInput,
    ) -> Result<WantGetOutput, OperationError> {
        let served = self.served.clone();
        let order_of = self.order_of.clone();
        let profiles = self.profiles.clone();
        let languages = (self.languages_of)();
        let mut output = self
            .store
            .call(move |connection| {
                let mut want = match want::get(connection, &input.want_id) {
                    Err(StoreError::NotFound(_)) => {
                        return Ok(WantGetOutput {
                            want: WantDetail::from(want::last_logged(connection, &input.want_id)?),
                            seasons: Vec::new(),
                            needs_help: Vec::new(),
                        });
                    }
                    got => WantDetail::from(got?),
                };
                want::with_state(connection, &served, std::slice::from_mut(&mut want))?;
                want::with_detail(
                    connection,
                    &profiles,
                    &order_of,
                    &languages,
                    std::slice::from_mut(&mut want),
                )?;
                want::with_out_date(connection, std::slice::from_mut(&mut want))?;
                let title = &want.want.title;
                let film_year = ReleaseDates::film_year(title.kind, title.year);
                let title_id = &want.want.title.id;
                let parts = want::parts(connection, title_id)?;
                let running = want::running_minutes(connection, title_id)?;
                let activity = want::activity(connection, title_id)?;
                let unsure = want::unsure(&want.missed);
                let needs_help = want::needs_help(connection, title_id, &parts, &activity)?;
                Ok(WantGetOutput {
                    want,
                    needs_help,
                    seasons: by_season(
                        parts,
                        input.skipped,
                        &running,
                        &activity,
                        &unsure,
                        film_year,
                        &date::today(),
                    ),
                })
            })
            .await?;
        want::Due::of(&self.match_at_of, &self.search_at_of)
            .await?
            .fill(std::slice::from_mut(&mut output.want));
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
    /// Nothing in the new Scope is missing and it cannot grow, so the Want is done.
    pub fulfilled: bool,
    /// False for a plan.
    pub applied: bool,
    /// The Parts moved, e.g. `3 parts skipped · 1 back`, or `scope changed` when none did; null
    /// for the Scope it has. On a plan, what saving would log.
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
        A Scope with nothing missing that cannot grow fulfills the Want. Use plan to see which \
        Parts would move. The Scope it has already, moving no Part, changes nothing: `change` \
        null. A Scope that asks for nothing is refused: want_cancel withdraws a Want.";
    type Input = WantRescopeInput;
    type Output = WantRescopeOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WantRescopeInput,
    ) -> Result<WantRescopeOutput, OperationError> {
        check_asks_something(&input.scope)?;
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
        Ok(WantRescopeOutput {
            change: rescoped.change(),
            want: rescoped.want,
            unskipped: rescoped.unskipped,
            skipped: rescoped.skipped,
            fulfilled: rescoped.fulfilled,
            applied: commit == want::Commit::Apply,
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
    const DESCRIPTION: &'static str = "Withdraw a Want: its Scope becomes empty and it reads \
        canceled, and a show's new episodes are no longer taken. A running Job, an upgrade's \
        included, stops at the worker's next round, which it wakes. Then an \
        unfinished Download leaves the client with its files, a finished one follows its \
        Tracker's seeding rule, and until then it reads `stopping`. Files already in the \
        Library stay. want_add for the Title widens it again. Returns the Want canceled; one canceled already logs nothing.";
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
    /// Only those about this Want or its Title.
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
    served: want::Served,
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
        let served = self.served.clone();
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
                let wants = title_wants(connection, &served, &warnings)?;
                let warnings = warnings
                    .into_iter()
                    .map(|warning| detail(warning, &wants))
                    .collect();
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
    /// From warning_list. Omit for every open Warning.
    #[serde(default)]
    pub warning_id: Option<WarningId>,
    /// Restore: a dismissed Warning shows again.
    #[serde(default)]
    pub undo: bool,
}

pub struct WarningGet {
    store: Store,
    served: want::Served,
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
        let served = self.served.clone();
        Ok(self
            .store
            .call(move |connection| {
                let warning = warning::get(connection, &input.warning_id)?;
                let wants = title_wants(connection, &served, std::slice::from_ref(&warning))?;
                Ok(detail(warning, &wants))
            })
            .await?)
    }
}

/// The Want of each FileGone Warning's Title, served as want_list serves it; one
/// [`want::with_state`] for them all.
fn title_wants(
    connection: &Connection,
    served: &want::Served,
    warnings: &[Warning],
) -> Result<HashMap<TitleId, WantDetail>, StoreError> {
    let title_ids: HashSet<TitleId> = warnings
        .iter()
        .filter(|warning| warning.kind.links_title_want())
        .filter_map(|warning| warning.title.as_ref().map(|title| title.id.clone()))
        .collect();
    let title_ids: Vec<TitleId> = title_ids.into_iter().collect();
    want::wants_of_titles(connection, served, &title_ids)
}

fn detail(warning: Warning, title_wants: &HashMap<TitleId, WantDetail>) -> WarningDetail {
    let title_want = match &warning.title {
        Some(title) if warning.kind.links_title_want() => {
            title_wants.get(&title.id).map(|detail| detail.want.clone())
        }
        _ => None,
    };
    WarningDetail {
        warning,
        title_want,
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WarningDismissOutput {
    /// Those that changed.
    pub warnings: Vec<Warning>,
    /// `3 dismissed` or `1 restored`; null when none changed: nothing is logged.
    pub change: Option<String>,
}

pub struct WarningDismiss {
    store: Store,
    bus: EventBus,
}

impl Operation for WarningDismiss {
    const NAME: &'static str = "warning_dismiss";
    const DESCRIPTION: &'static str = "Dismiss a Warning, or without warning_id every open one: it \
        leaves the Warnings count and warning_list's `dismissed: false`, but stays open and can \
        still be answered. Records who and when. Raising it again (its condition back, or another \
        of its kind about the same Title or Media path) clears this. With undo: true, restore \
        dismissed ones instead. One already as asked stays as it was.";
    type Input = WarningDismissInput;
    type Output = WarningDismissOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WarningDismissInput,
    ) -> Result<WarningDismissOutput, OperationError> {
        let WarningDismissInput { warning_id, undo } = input;
        let bus = self.bus.clone();
        let by = context.caller.to_string();
        let warnings = self
            .store
            .call(move |connection| {
                warning::dismiss(connection, &bus, warning_id.as_ref(), undo, &by)
            })
            .await?;
        let word = if undo { "restored" } else { "dismissed" };
        Ok(WarningDismissOutput {
            change: (!warnings.is_empty()).then(|| format!("{} {word}", warnings.len())),
            warnings,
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

/// [`check_profile`] inside the store call that puts the Profile on a Title. A save removes a
/// Profile in its own store call, refusing one a Title has (#2219), so no save can slip in
/// between this and the write (#2293). `conflict`: the Profile was there when the call began.
pub fn recheck_profile(profiles: &Profiles, profile_id: &ProfileId) -> Result<(), StoreError> {
    check_profile(profiles, profile_id).map_err(|error| StoreError::Conflict(error.message))
}

/// An empty Scope is a cancel, and only want_cancel withdraws a Want.
fn check_asks_something(scope: &Scope) -> Result<(), OperationError> {
    if scope.is_empty() {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "scope asks for nothing; want_cancel withdraws a Want",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{Caller, PartState, WarningKind};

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
                            release_id: None,
                            release_name: None,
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
            served: testing::served(),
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
        let got = WarningGet {
            store,
            served: testing::served(),
        }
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

    /// #2293: a save that removes a Profile after want_add's check and before its write
    /// leaves no Title on it. The save is held on the store's connection, as a real one runs.
    #[tokio::test]
    async fn want_add_lands_on_no_profile_removed_after_its_check() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let kept = ProfileId::new("kept");
        let profile = bowerbird_rules::builtin_profiles()
            .into_values()
            .next()
            .unwrap();
        let (config, profiles) = tokio::sync::watch::channel(std::sync::Arc::new(BTreeMap::from(
            [(kept.clone(), profile)],
        )));
        let (_libraries, libraries) =
            tokio::sync::watch::channel(std::sync::Arc::new(BTreeMap::new()));
        let add = WantAdd {
            store: store.clone(),
            bus: EventBus::default(),
            profiles: Profiles::new(profiles),
            libraries,
            served: testing::served(),
            ask_again_of: testing::no_ask_again(),
            match_at_of: testing::no_match_at(),
            adopt_kept_of: want::adopts_nothing(),
            pick_of: testing::no_picks(),
        };
        let (held, holding) = tokio::sync::oneshot::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let save = tokio::spawn(store.call(move |_| {
            held.send(()).unwrap();
            wait.recv().unwrap();
            config.send_replace(std::sync::Arc::new(BTreeMap::new()));
            Ok(())
        }));
        holding.await.unwrap();

        let input = WantAddInput {
            kind: Kind::Film,
            name: "Cedar Hollow".into(),
            year: Some(2011),
            ids: ExternalIds::default(),
            scope: None,
            profile_id: Some(kept),
            media_path_id: None,
            tags: Vec::new(),
            release_name: None,
        };
        let mut asked = std::pin::pin!(add.call(context(), input));
        // One poll runs the check, then waits on the connection the save holds.
        let polled =
            std::future::poll_fn(|cx| std::task::Poll::Ready(asked.as_mut().poll(cx).is_pending()));
        assert!(polled.await);
        go.send(()).unwrap();
        save.await.unwrap().unwrap();

        let error = asked.await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
        assert_eq!(error.message, "profile_id: no Profile named kept");
        let titles = store.call(|c| want::titles_by_profile(c)).await.unwrap();
        assert!(titles.is_empty(), "{titles:?}");
    }
}
