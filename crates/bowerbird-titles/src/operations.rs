use std::collections::{BTreeMap, HashMap, HashSet};

use bowerbird_config::config::ConfigFiles;
use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId, WantId, WarningId};
use bowerbird_core::part;
use bowerbird_core::title::title_name;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, KindReceiver, Library, Limit, NoInput,
    NotSearched, Nudge, Offset, Operation, OperationError, Page, Part, PartActivity, PartState,
    Registry, RegistryError, Scope, Span, Tag, TagOrigin, Title, ToolClass, Want, WantDetail,
    WantState, Warning, WarningDetail, date,
};
use bowerbird_profiles::{LanguagesOf, ProfileSummary, Profiles};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::want::PartCounts;
use crate::{want, warning};
use bowerbird_core::store::{Store, StoreError};

#[allow(
    clippy::too_many_arguments,
    reason = "what other areas give the want operations; main.rs calls it once"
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
    config: &ConfigFiles,
) -> Result<(), RegistryError> {
    registry
        .register(TitleCreate {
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
        .register(TitleListWanted {
            store: store.clone(),
            served: served.clone(),
            profiles: profiles.clone(),
            order_of: order_of.clone(),
            languages_of: languages_of.clone(),
            match_at_of: match_at_of.clone(),
            search_at_of: search_at_of.clone(),
        })?
        .register(WarningList {
            store: store.clone(),
            config: config.clone(),
            served: served.clone(),
        })?
        .register(WarningGet {
            store: store.clone(),
            config: config.clone(),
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
pub struct TitleCreateInput {
    pub kind: Kind,
    /// As you would search for it, e.g. "Dune".
    pub name: String,
    /// Tells remakes apart.
    #[serde(default)]
    pub year: Option<u16>,
    /// When known: trackers search by them. A film already stored with the same id is reused
    /// whatever its name.
    #[serde(default, deserialize_with = "ExternalIds::asked")]
    pub ids: ExternalIds,
    /// Which parts to get. Default: all, and parts announced later too; a title's want
    /// keeps its own unless canceled. A film takes only "all". One that asks for
    /// nothing is refused.
    #[serde(default, deserialize_with = "asked_scope")]
    pub scope: Option<Scope>,
    /// Default: the caller's new want profile; a want keeps its own.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// Usually one of metadata_lookup's `media_paths`. Default: the first with a placement
    /// rule the title matches. Files already in a media path stay there.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Tags to add, each refused over 40 characters. A show tagged `daily` is searched by
    /// air date, one tagged `anime` by its absolute number too.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Tags to take off, those automations add too: its match does not bring them back.
    #[serde(default)]
    pub tags_removed: Vec<Tag>,
    /// The release to take, by its name in title_list_releases. Needs `ids`. Taken even when the
    /// profile rules it out, and its file is kept as your choice. Absent: Best.
    #[serde(default)]
    pub release_name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleCreateOutput {
    #[serde(flatten)]
    pub want: Want,
    /// The title had this want already: the call widened it and changed only what it named
    /// that differed.
    pub existed: bool,
    /// For a want it had, what changed as its events say it, e.g. `profile hd → 2160p-compressed
    /// · searching`; null when nothing did, and then nothing is logged.
    pub change: Option<String>,
    /// Why no job will search for it, as title_read says.
    pub not_searched: Option<NotSearched>,
    /// RFC 3339, UTC: when the worker's match is due, while it is not matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub match_at: Option<String>,
    /// With `release_name`: true when that release is taken, false when there was nothing
    /// to pick and Bowerbird chooses (Best).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<bool>,
}

pub struct TitleCreate {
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

impl Operation for TitleCreate {
    const NAME: &'static str = "title_create";
    const DESCRIPTION: &'static str = "Ask for a title. One already known (adopted, removed, or \
        wanted before) is reused; one with a want answers that want with `existed` true: `scope` \
        widens it, reopening a done or canceled one, and `profile_id` changes its profile as \
        title_update does. Refused while the media path its kind and tags pick is \
        read-only. It answers at once: the worker then looks it up (`match_at`) \
        for its year, ids and parts; title_refresh matches one now. With release_name it is \
        matched at once and takes that release as title_set_pick does; with nothing to pick it \
        is added on Best, `picked: false`. A name no tracker lists while others are, one a pick \
        may not take, or one for a part the title lacks, is refused before anything is written.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = TitleCreateInput;
    type Output = TitleCreateOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleCreateInput,
    ) -> Result<TitleCreateOutput, OperationError> {
        if title_name(&input.name).is_empty() {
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
        if input
            .tags
            .iter()
            .any(|tag| input.tags_removed.contains(tag))
        {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a tag is in both tags and tags_removed",
            ));
        }
        let pick = input.release_name.clone();
        if pick.as_ref().is_some_and(|name| name.trim().is_empty()) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "release_name is empty: Choose needs the release to take",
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
                        "media_path_id: no media path {media_path_id}; known: {}",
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
                let known = match named.clone() {
                    Some(id) => Some(self.store.call(move |c| want::get(c, &id)).await?),
                    None => None,
                };
                let scope = match (&input.scope, &known) {
                    (Some(scope), _) => Some(scope.clone()),
                    // As `again` reopens it.
                    (None, Some(want)) => want.scope.is_empty().then(Scope::default),
                    (None, None) => None,
                };
                // A Title with no Profile, as one set Locked, takes the caller's New
                // Want Profile in `again`: check the pick under it.
                let held = (input.profile_id.clone()).or_else(|| {
                    known.and_then(|want| held_profile(&self.profiles, &want.title).cloned())
                });
                let profile_id = match held {
                    Some(profile_id) => profile_id,
                    None => self.new_want_profile(&context).await?,
                };
                let check = want::PickCheck {
                    kind: input.kind,
                    ids: input.ids.clone(),
                    profile_id,
                    tags: input.tags.clone(),
                    tags_removed: input.tags_removed.clone(),
                    name: name.clone(),
                    scope,
                    by_person: context.caller.is_person(),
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
            // Checked above, so rare. A Want left open would get Best, which the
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
            Err(error) => tracing::warn!(%error, "could not read the want's state"),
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

fn with_origins(added: Vec<Tag>, removed: Vec<Tag>) -> Vec<(Tag, TagOrigin)> {
    let of = |tags: Vec<Tag>, origin| tags.into_iter().map(move |tag| (tag, origin));
    of(added, TagOrigin::Added)
        .chain(of(removed, TagOrigin::Removed))
        .collect()
}

/// The Profile of `title` while it exists: one only removed Titles have can be deleted.
fn held_profile<'a>(profiles: &Profiles, title: &'a Title) -> Option<&'a ProfileId> {
    (title.profile_id.as_ref()).filter(|id| profiles.get(id).is_ok())
}

impl TitleCreate {
    /// Answered when `with_state` fails: a read-only Media path refuses the call, so only
    /// `no_tracker` and `not_matched` are left to say.
    fn not_searched(&self, want: &Want) -> Option<NotSearched> {
        NotSearched::of((self.served.is_searched)(&want.title), want.matched, None)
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
        input: TitleCreateInput,
    ) -> Result<TitleCreateOutput, OperationError> {
        let profile_id = match input.profile_id {
            Some(profile_id) => profile_id,
            None => self.new_want_profile(context).await?,
        };
        let picked = want::Picked {
            media_path_id: input.media_path_id,
            tags: with_origins(input.tags, input.tags_removed),
            described: (self.pick_of.described)(input.kind, input.ids.clone()).await,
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
        Ok(TitleCreateOutput {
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
        input: TitleCreateInput,
    ) -> Result<TitleCreateOutput, OperationError> {
        let by = context.caller.to_string();
        let (named, asked) = (input.profile_id, input.scope);
        let mut again = want::AskAgain {
            kind: input.kind,
            ids: input.ids,
            profile_id: None,
            media_path_id: input.media_path_id,
            tags: with_origins(input.tags, input.tags_removed),
        };
        let (bus, unplaceable_of, adopt_kept_of, profiles, caller) = (
            self.bus.clone(),
            self.served.unplaceable_of.clone(),
            self.adopt_kept_of.clone(),
            self.profiles.clone(),
            context.caller.clone(),
        );
        // One transaction: a refused call changes nothing. Done is read past a running upgrade's
        // working word, as `fulfill` reads it.
        let (mut want, mut said, new_profile, was_canceled, was_done, joined) = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let by = caller.to_string();
                let title = want::get(&transaction, &want_id)?.title;
                let held = held_profile(&profiles, &title);
                let new_profile = match named {
                    Some(to) => Some(to).filter(|to| held != Some(to)),
                    // A canceled Want's Title may since have been set Locked.
                    None if held.is_none() => {
                        Some(want::new_want_profile(&transaction, &profiles, &caller)?)
                    }
                    None => None,
                };
                if let Some(to) = &new_profile {
                    recheck_profile(&profiles, to)?;
                }
                again.profile_id.clone_from(&new_profile);
                let (mut want, change, mut logged) = want::ask_again_in(
                    &transaction,
                    &want_id,
                    &again,
                    &unplaceable_of,
                    &adopt_kept_of,
                    &by,
                )?;
                let mut said: Vec<String> = change.into_iter().collect();
                let was_done = want::reads_done(&transaction, &want)?;
                // `ask_again_in` leaves a canceled Want canceled until `widen_in`.
                let was_canceled = want.state == WantState::Canceled;
                let asked = match asked {
                    None if want.scope.is_empty() => Some(Scope::default()),
                    asked => asked,
                };
                let mut joined = false;
                if let Some(asked) = asked {
                    let today = date::today();
                    let (widened, events) =
                        want::widen_in(&transaction, &want_id, &asked, &today, Some(&by))?;
                    want::ask_look_up(&transaction, &want_id)?;
                    logged.extend(events);
                    said.extend(widened.change());
                    joined = !widened.unskipped.is_empty();
                    want = widened.want;
                }
                transaction.commit()?;
                want::publish(&bus, logged);
                Ok((want, said, new_profile, was_canceled, was_done, joined))
            })
            .await?;
        // Asking is the sign it is wanted now: a reopened Want's held files its Profile wants
        // better are searched at once, as a new Profile's are. So are those of a
        // canceled one that what it holds makes done at once, as for a held film given
        // a Profile (BEHAVIORS 2.11); its missing Parts are `asked` and searched anyway. A season
        // turned on searches that season alone.
        let search_held =
            (was_canceled || (was_done && !joined)) && want.state != WantState::Canceled && {
                let read = want.clone();
                let done = self
                    .store
                    .call(move |connection| want::reads_done(connection, &read))
                    .await?;
                if was_canceled { done } else { !done }
            };
        // A Title back from a removal has its new Profile already, and only the search is left.
        let (new_profile, back_on_new) = match new_profile {
            Some(to) if want.title.profile_id.as_ref() == Some(&to) => (None, want.matched),
            to => (to, false),
        };
        // A Scope with nothing missing fulfills the Want: its Title takes the Profile all the same.
        if new_profile.is_some() || back_on_new || search_held {
            let (set, change) = (self.ask_again_of)(want.id.clone(), new_profile, by).await?;
            said.extend(change);
            want = set;
        }
        Ok(TitleCreateOutput {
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
    /// The caller's new want profile: what title_create uses when given none.
    pub new_want_profile_id: ProfileId,
    /// Titles (not removed) per profile; a profile no title has is absent.
    pub titles: BTreeMap<ProfileId, u32>,
    /// What settings_save would refuse removing a config profile for; one it takes is absent.
    pub remove_refused: BTreeMap<ProfileId, Vec<String>>,
    /// What a new install starts with, to add a profile from. Not in use unless in `profiles`.
    pub shipped: BTreeMap<ProfileId, bowerbird_core::Profile>,
}

pub struct ProfileList {
    store: Store,
    profiles: Profiles,
    remove_refused_of: bowerbird_core::RemoveRefusedOf<ProfileId>,
}

impl Operation for ProfileList {
    const NAME: &'static str = "profile_list";
    const DESCRIPTION: &'static str = "Every profile a want can use, with its levels (best \
        first), what each comes to for a two-hour film, and its tolerance. new_want_profile_id \
        is the caller's new want profile (2160p-compressed until new_want_profile_set names \
        one).";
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
            .read(move |connection| {
                Ok((
                    want::new_want_profile(connection, &profiles, &context.caller)?,
                    want::titles_by_profile(connection)?,
                ))
            })
            .await?;
        let ids = summaries.iter().map(|one| one.id.clone()).collect();
        let remove_refused = (self.remove_refused_of)(ids).await?;
        Ok(ProfileListOutput {
            profiles: summaries,
            new_want_profile_id,
            titles,
            remove_refused,
            shipped: bowerbird_profiles::shipped_profiles(),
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
    /// The caller's new want profile now.
    pub new_want_profile_id: ProfileId,
    /// E.g. `New want profile 2160p-compressed → 1080p-compressed`; null when it already was.
    pub change: Option<String>,
}

pub struct NewWantProfileSet {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for NewWantProfileSet {
    const NAME: &'static str = "new_want_profile_set";
    const DESCRIPTION: &'static str = "Set the caller's new want profile: the one title_create uses \
        when given none, which the web UI calls Default. Other users keep theirs.";
    const CLASS: ToolClass = ToolClass::Settings;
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
                Ok(Some(format!("New want profile {was} → {profile_id}")))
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
pub struct TitleListWantedInput {
    /// Only wants whose title's name contains this, case and punctuation aside.
    #[serde(default)]
    pub name: Option<String>,
    /// Default: the open ones, neither fulfilled (`off_target` too) nor canceled.
    #[serde(default)]
    pub states: Option<Vec<WantState>>,
    /// Only wants with a film or episode out and missing, whatever their state says first.
    #[serde(default)]
    pub missing: bool,
    /// Orders the whole list before paging; ties go by `state`.
    #[serde(default)]
    pub sort: want::WantSort,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListWantedOutput {
    #[serde(flatten)]
    pub page: Page<ListedWant>,
    /// Every want whose name contains `name`, whatever `states` keeps: one row per state
    /// some want is in, in `state` order.
    pub by_state: Vec<want::StateCount>,
    /// How many of the wants `by_state` counts are open, whatever `states` is.
    pub open: u32,
}

/// A want as `title_list_wanted` lists it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedWant {
    #[serde(flatten)]
    pub want: WantDetail,
    /// Its title as `title_list` counts it, so a page draws it as the library does.
    pub summary: want::TitleSummary,
}

pub struct TitleListWanted {
    store: Store,
    served: want::Served,
    profiles: Profiles,
    order_of: want::TrackerOrderOf,
    languages_of: LanguagesOf,
    match_at_of: want::MatchAtOf,
    search_at_of: want::SearchAtOf,
}

impl Operation for TitleListWanted {
    const NAME: &'static str = "title_list_wanted";
    const DESCRIPTION: &'static str = "List wants, needing a person first. `by_state` counts \
        every want `name` fits by state, whatever `states` asks. `needs_pick`: pass the chosen tmdb_id to \
        title_update as match_ids. Each says why its last search took nothing, the best release it saw, and \
        when the worker matches or searches it next.";
    const READ_ONLY: bool = true;
    type Input = TitleListWantedInput;
    type Output = TitleListWantedOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListWantedInput,
    ) -> Result<TitleListWantedOutput, OperationError> {
        let (offset, limit) = (input.offset, input.limit.get());
        let name = input.name.filter(|name| !name.trim().is_empty());
        let served = self.served.clone();
        let order_of = self.order_of.clone();
        let profiles = self.profiles.clone();
        let languages = (self.languages_of)();
        let due = want::Due::of(&self.match_at_of, &self.search_at_of).await?;
        let listed = self
            .store
            .read(move |connection| {
                let mut listed = want::list(
                    connection,
                    name.as_deref(),
                    input.states.as_deref(),
                    input.sort,
                    &served,
                    &due,
                    offset.get(),
                    limit,
                    input.missing,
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
        Ok(TitleListWantedOutput {
            page: Page::new(items, listed.total, offset),
            by_state: listed.by_state,
            open: listed.open,
        })
    }
}

/// One season's parts, counted as `title_list` counts a title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PartGroup {
    pub season: Option<u32>,
    #[serde(flatten)]
    pub counts: PartCounts,
    pub parts: Vec<DatedPart>,
}

/// A part with the day it is out by [`ReleaseDates::out_date`], so no page keeps a date
/// rule of its own.
///
/// [`ReleaseDates::out_date`]: bowerbird_core::plugin::ReleaseDates::out_date
#[derive(Debug, Serialize, JsonSchema)]
pub struct DatedPart {
    #[serde(flatten)]
    pub part: Part,
    /// `YYYY-MM-DD`, UTC; null with no date known.
    pub out_date: Option<String>,
    /// Out today (`part::is_out`): a held part is, whatever its dates.
    pub out: bool,
    /// From the metadata source; absent when it gives none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running: Option<Span>,
    /// Searching, its job choosing among releases: its want counts it `choosing`.
    pub choosing: bool,
    /// Its release taken, its download not started: its want counts it `queued`.
    pub queued: bool,
    /// Missing, and its last search found only unsure releases for it (`want::unsure`).
    pub unsure: bool,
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
        if let Some(adds) = adds.filter(|a| a.shadowed || a.state == PartState::Downloading) {
            part.state = adds.state;
        }
        let dated = DatedPart {
            out_date,
            out,
            running: running.get(&part.id).map(|minutes| Span::minutes(*minutes)),
            choosing: adds.is_some_and(|a| a.choosing),
            queued: adds.is_some_and(|a| a.queued),
            unsure: unsure.contains(&part.id) && part.state == PartState::Missing,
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
        group.counts = PartCounts::of(
            group.parts.iter().map(|dated| &dated.part),
            &HashSet::new(),
            film_year,
            today,
        );
    }
    groups
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningListInput {
    /// Only those about this want or its title.
    #[serde(default)]
    pub want_id: Option<WantId>,
    /// true: only dismissed ones; false: only those not dismissed. Default: both.
    #[serde(default)]
    pub dismissed: Option<bool>,
    /// Instead of oldest first.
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
    config: ConfigFiles,
    served: want::Served,
}

impl Operation for WarningList {
    const NAME: &'static str = "warning_list";
    const DESCRIPTION: &'static str = "Open warnings, oldest first: what a person should decide \
        on, with the answers each takes. A dismissed one is still open. `client_unavailable` \
        says the download client is off, not answering or refused its login (`client`, why in \
        `reason`); `read_only` names a media path found read-only.";
    const READ_ONLY: bool = true;
    type Input = WarningListInput;
    type Output = WarningListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WarningListInput,
    ) -> Result<WarningListOutput, OperationError> {
        let (served, config) = (self.served.clone(), self.config.clone());
        let (warnings, total) = self
            .store
            .read(move |connection| {
                let filter = warning::WarningFilter {
                    want_id: input.want_id.as_ref(),
                    dismissed: input.dismissed,
                    newest_first: input.newest_first,
                };
                let (warnings, total) =
                    warning::list_page(connection, filter, input.offset.get(), input.limit.get())?;
                if let (0, Some(want_id)) = (total, &input.want_id) {
                    want::get(connection, want_id)?;
                }
                let wants = title_wants(connection, &served, &warnings)?;
                let warnings = warnings
                    .into_iter()
                    .map(|warning| detail(warning, &wants, &config))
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
    /// From warning_list. Omit for every open warning.
    #[serde(default)]
    pub warning_id: Option<WarningId>,
    /// Restore dismissed ones instead.
    #[serde(default)]
    pub undo: bool,
}

pub struct WarningGet {
    store: Store,
    config: ConfigFiles,
    served: want::Served,
}

impl Operation for WarningGet {
    const NAME: &'static str = "warning_get";
    const DESCRIPTION: &'static str = "One open warning. Not found once it is answered or closed.";
    const READ_ONLY: bool = true;
    type Input = WarningGetInput;
    type Output = WarningDetail;

    async fn call(
        &self,
        _: CallContext,
        input: WarningGetInput,
    ) -> Result<WarningDetail, OperationError> {
        let (served, config) = (self.served.clone(), self.config.clone());
        Ok(self
            .store
            .read(move |connection| {
                let warning = warning::get(connection, &input.warning_id)?;
                let wants = title_wants(connection, &served, std::slice::from_ref(&warning))?;
                Ok(detail(warning, &wants, &config))
            })
            .await?)
    }
}

/// The Want of each FileGone Warning's Title, served as title_list_wanted serves it; one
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

fn detail(
    warning: Warning,
    title_wants: &HashMap<TitleId, WantDetail>,
    config: &ConfigFiles,
) -> WarningDetail {
    let title_want = match &warning.title {
        Some(title) if warning.kind.links_title_want() => {
            title_wants.get(&title.id).map(|detail| detail.want.clone())
        }
        _ => None,
    };
    let differing = (warning.item.as_ref())
        .and_then(|item| config.differing(&item.kind, &item.id, item.field.as_deref()?));
    let (yours, ours) = (differing.map(|differing| (differing.yours, differing.ours))).unzip();
    WarningDetail {
        warning,
        title_want,
        yours,
        ours,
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
    const DESCRIPTION: &'static str = "Dismiss a warning: it leaves the count, but \
        stays open and can still be answered. Raising it again (its condition back, or another \
        of its kind about the same title or media path) clears this. One already as asked stays \
        as is. An `update_conflict` takes `yours`.";
    const CLASS: ToolClass = ToolClass::Settings;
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
/// Profile in its own store call, refusing one a Title has, so no save can slip in
/// between this and the write. `conflict`: the Profile was there when the call began.
pub fn recheck_profile(profiles: &Profiles, profile_id: &ProfileId) -> Result<(), StoreError> {
    check_profile(profiles, profile_id).map_err(|error| StoreError::Conflict(error.message))
}

/// An empty Scope is a cancel, and only title_cancel withdraws a Want.
/// [`Scope::asked`] for a Scope that may be left out.
fn asked_scope<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Scope>, D::Error> {
    #[derive(Deserialize)]
    struct Asked(#[serde(deserialize_with = "Scope::asked")] Scope);
    Ok(Option::<Asked>::deserialize(deserializer)?.map(|Asked(scope)| scope))
}

fn check_asks_something(scope: &Scope) -> Result<(), OperationError> {
    if scope.is_empty() {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "scope asks for nothing; title_cancel withdraws a want",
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
                            part_ids: vec![part_id],
                            ..warning::NewWarning::new(
                                WarningKind::FileGone,
                                warning::Subject::Title(title_id.clone()),
                                "gone".into(),
                            )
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
            config: bowerbird_config::testing::no_files(),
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
            config: bowerbird_config::testing::no_files(),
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

    /// A save that removes a Profile after title_create's check and before its write
    /// leaves no Title on it. The save is held on the store's connection, as a real one runs.
    #[tokio::test]
    async fn title_create_lands_on_no_profile_removed_after_its_check() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let kept = ProfileId::new("kept");
        let profile = bowerbird_profiles::shipped_profiles()
            .into_values()
            .next()
            .unwrap();
        let (config, profiles) = tokio::sync::watch::channel(std::sync::Arc::new(BTreeMap::from(
            [(kept.clone(), profile)],
        )));
        let (_libraries, libraries) =
            tokio::sync::watch::channel(std::sync::Arc::new(BTreeMap::new()));
        let add = TitleCreate {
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

        let input = TitleCreateInput {
            kind: Kind::Film,
            name: "Cedar Hollow".into(),
            year: Some(2011),
            ids: ExternalIds::default(),
            scope: None,
            profile_id: Some(kept),
            media_path_id: None,
            tags: Vec::new(),
            tags_removed: Vec::new(),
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
        assert_eq!(error.message, "profile_id: no profile named kept");
        let titles = store.call(|c| want::titles_by_profile(c)).await.unwrap();
        assert!(titles.is_empty(), "{titles:?}");
    }
}
