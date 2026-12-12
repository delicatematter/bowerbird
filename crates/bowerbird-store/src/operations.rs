use bowerbird_core::id::{ProfileId, TitleId, WantId, WarningId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, Limit, Offset, Operation, OperationError,
    Page, Part, PartChange, Registry, RegistryError, Scope, Title, Want, Warning, WarningAnswer,
    date,
};
use bowerbird_rules::Profiles;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backup::Backups;
use crate::backup_operations;
use crate::store::Store;
use crate::{want, warning};

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    profiles: &Profiles,
    backups: &Backups,
    view: WantView,
    default_profile: &ProfileId,
) -> Result<(), RegistryError> {
    backup_operations::register(registry, backups)?;
    registry
        .register(WantAdd {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
            default_profile: default_profile.clone(),
        })?
        .register(WantList {
            store: store.clone(),
            view,
        })?
        .register(WantGet {
            store: store.clone(),
            view,
        })?
        .register(WantLive {
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(WantRescope {
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(WantSet {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
        })?
        .register(WantCancel {
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(TitleSet {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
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
        })?
        .register(WarningAnswerOp {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantAddInput {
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
    /// Which Parts to get. Default: all, and Parts announced later too. A film takes
    /// only "all".
    #[serde(default)]
    pub scope: Scope,
    /// Default: the setting `wants.default_profile` (`any` unless changed); profile_list
    /// names it.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
}

pub struct WantAdd {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
    default_profile: ProfileId,
}

impl Operation for WantAdd {
    const NAME: &'static str = "want_add";
    const DESCRIPTION: &'static str = "Ask for a Title. The Want lasts until everything it \
        asks for is in the Library, then goes; the Title keeps its Profile, and a show with \
        future on is followed. A Title already known (adopted by a scan, removed, or wanted \
        before) is reused; one with an open Want has that Want changed instead. Where its \
        files go is the Placement script's choice, not the caller's. It answers at once: \
        a Title not matched yet carries only what was given, and gets its year, ids and \
        Parts with want_matched seconds later.";
    type Input = WantAddInput;
    type Output = Want;

    async fn call(
        &self,
        context: CallContext,
        input: WantAddInput,
    ) -> Result<Want, OperationError> {
        if input.name.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        let profile_id = input
            .profile_id
            .unwrap_or_else(|| self.default_profile.clone());
        check_profile(&self.profiles, &profile_id)?;
        let new = want::NewWant {
            kind: input.kind,
            name: input.name,
            year: input.year,
            ids: input.ids,
            scope: input.scope,
            profile_id,
        };
        let bus = self.bus.clone();
        let caller = context.caller.to_string();
        Ok(self
            .store
            .call(move |connection| {
                let want = want::add(connection, &bus, new)?;
                // The Want is already added and published; failing here would report it as not.
                if let Err(error) = want::set_last_profile(connection, &caller, &want.profile_id) {
                    tracing::warn!(%error, "could not remember the last-used Profile");
                }
                Ok(want)
            })
            .await?)
    }
}

/// What `want_list` and `want_get` need from settings outside this crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct WantView {
    /// `engine.shadow`.
    pub shadow: bool,
    /// `indexers.comb_min_interval_hours`, in seconds.
    pub comb_min_interval_seconds: i64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantListInput {
    /// Only Wants whose Title's name contains this, case aside.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantListOutput {
    /// `engine.shadow`: while on, a Want that is not `live` only records what it would take.
    pub shadow: bool,
    #[serde(flatten)]
    pub page: Page<Want>,
}

pub struct WantList {
    store: Store,
    view: WantView,
}

impl Operation for WantList {
    const NAME: &'static str = "want_list";
    const DESCRIPTION: &'static str = "List the open Wants in `state` order (needs a pick, not matched, needs help, downloading, processing, searching, missing, not out yet), or only those \
        whose name contains `name`: what is still missing or on its way. A fulfilled or \
        cancelled Want is gone; its Title stays in the Library. `needs_pick` marks one whose name fits several Titles: pass the \
        chosen tmdb_id to want_match. While `shadow` is on, a Want that is not `live` is \
        shadowed: its Jobs stop after Decide and `would_take` says what they chose. \
        `missed` says why the last search of a missing film or episode took nothing.";
    const READ_ONLY: bool = true;
    type Input = WantListInput;
    type Output = WantListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantListInput,
    ) -> Result<WantListOutput, OperationError> {
        let view = self.view;
        let (offset, limit) = (input.offset, input.limit.get());
        let name = input.name.filter(|name| !name.trim().is_empty());
        let (wants, total) = self
            .store
            .call(move |connection| {
                let (mut wants, total) =
                    want::list(connection, name.as_deref(), offset.get(), limit)?;
                for want in &mut wants {
                    want::with_search_times(
                        connection,
                        want,
                        view.shadow,
                        view.comb_min_interval_seconds,
                    )?;
                }
                want::with_missed(connection, &mut wants)?;
                want::with_collecting(connection, &mut wants)?;
                Ok((wants, total))
            })
            .await?;
        Ok(WantListOutput {
            shadow: view.shadow,
            page: Page::new(wants, total, offset),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantGetInput {
    pub want_id: WantId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantGetOutput {
    /// `engine.shadow`: while on, a Want that is not `live` only records what it would take.
    pub shadow: bool,
    pub want: Want,
    /// Every Part of the Title by season, `skipped` ones too. A film's one group has no
    /// season.
    pub seasons: Vec<PartGroup>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PartGroup {
    pub season: Option<u32>,
    pub parts: Vec<Part>,
}

/// `parts` must be sorted by season, as `want::parts` returns them.
pub fn by_season(parts: Vec<Part>) -> Vec<PartGroup> {
    let mut groups: Vec<PartGroup> = Vec::new();
    for part in parts {
        match groups.last_mut() {
            Some(group) if group.season == part.season => group.parts.push(part),
            _ => groups.push(PartGroup {
                season: part.season,
                parts: vec![part],
            }),
        }
    }
    groups
}

pub struct WantGet {
    store: Store,
    view: WantView,
}

impl Operation for WantGet {
    const NAME: &'static str = "want_get";
    const DESCRIPTION: &'static str = "Get one open Want: its Title, Profile, Scope and \
        progress, with the Title's Parts. `needs_pick`: its name fits several Titles; \
        match_attempt_list has them, want_match with a tmdb_id picks one. While `shadow` is \
        on, a Want that is not `live` is shadowed: `would_take` says what its Jobs chose. \
        `missed` says why the last search of a missing film or episode took nothing: \
        how many distinct releases, why each group was ruled out, and the best that missed.";
    const READ_ONLY: bool = true;
    type Input = WantGetInput;
    type Output = WantGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantGetInput,
    ) -> Result<WantGetOutput, OperationError> {
        let view = self.view;
        let shadow = view.shadow;
        let output = self
            .store
            .call(move |connection| {
                let mut want = want::get(connection, &input.want_id)?;
                want::with_search_times(
                    connection,
                    &mut want,
                    shadow,
                    view.comb_min_interval_seconds,
                )?;
                want::with_missed(connection, std::slice::from_mut(&mut want))?;
                want::with_collecting(connection, std::slice::from_mut(&mut want))?;
                let parts = want::parts(connection, &want.title.id)?;
                Ok(WantGetOutput {
                    shadow,
                    want,
                    seasons: by_season(parts),
                })
            })
            .await?;
        Ok(output)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantLiveInput {
    pub want_id: WantId,
    /// True: its Jobs grab and place for real while `engine.shadow` is on. False: shadowed
    /// again, from the next Job on.
    pub live: bool,
}

pub struct WantLive {
    store: Store,
    bus: EventBus,
}

impl Operation for WantLive {
    const NAME: &'static str = "want_live";
    const DESCRIPTION: &'static str = "Let one Want go live while shadow mode is on: the \
        worker searches its missing Parts again and grabs, downloads, unpacks, checks and \
        places them for real, while every other Want stays shadowed. Jobs already running \
        keep theirs. Once the Want is fulfilled its Title's upgrades are shadowed again. \
        Means nothing with engine.shadow off.";
    type Input = WantLiveInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantLiveInput) -> Result<Want, OperationError> {
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| want::set_live(connection, &bus, &input.want_id, input.live))
            .await?)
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
        the Want. Use plan to see which Parts would move.";
    type Input = WantRescopeInput;
    type Output = WantRescopeOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantRescopeInput,
    ) -> Result<WantRescopeOutput, OperationError> {
        let bus = self.bus.clone();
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
                )
            })
            .await?;
        Ok(WantRescopeOutput {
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
pub struct WantSetInput {
    pub want_id: WantId,
    /// The Profile to look for; its Title keeps it after the Want is gone.
    pub profile_id: ProfileId,
}

pub struct WantSet {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for WantSet {
    const NAME: &'static str = "want_set";
    const DESCRIPTION: &'static str = "Change a Want's Profile, and with it its Title's. Jobs \
        already running keep theirs.";
    type Input = WantSetInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantSetInput) -> Result<Want, OperationError> {
        check_profile(&self.profiles, &input.profile_id)?;
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| {
                want::set_profile(connection, &bus, &input.want_id, &input.profile_id)
            })
            .await?)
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

    async fn call(&self, _: CallContext, input: WantCancelInput) -> Result<Want, OperationError> {
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| want::cancel(connection, &bus, &input.want_id))
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleSetInput {
    pub title_id: TitleId,
    /// The Profile upgrades and new episodes are looked for with.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// A show only: want newly announced episodes by themselves.
    #[serde(default)]
    pub follow: Option<bool>,
    /// True: no Profile on purpose, so it is never upgraded and no scan gives it the
    /// Library's `adopted_profile`. False clears that. Not with `profile_id`.
    #[serde(default)]
    pub never_upgrade: Option<bool>,
}

pub struct TitleSet {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for TitleSet {
    const NAME: &'static str = "title_set";
    const DESCRIPTION: &'static str = "Change the Profile or the follow choice of a Title in \
        the Library, or set it to never upgrade. A better Profile starts upgrades; a \
        followed show gets a Want for each newly announced episode. Leave out what stays.";
    type Input = TitleSetInput;
    type Output = Title;

    async fn call(&self, _: CallContext, input: TitleSetInput) -> Result<Title, OperationError> {
        if let Some(profile_id) = &input.profile_id {
            check_profile(&self.profiles, profile_id)?;
            if input.never_upgrade == Some(true) {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "never_upgrade means no Profile; give one or the other",
                ));
            }
        }
        let bus = self.bus.clone();
        let change = want::TitleChange {
            profile_id: input.profile_id,
            follow: input.follow,
            never_upgrade: input.never_upgrade,
        };
        Ok(self
            .store
            .call(move |connection| want::set_title(connection, &bus, &input.title_id, &change))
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
    pub page: Page<Warning>,
}

pub struct WarningList {
    store: Store,
}

impl Operation for WarningList {
    const NAME: &'static str = "warning_list";
    const DESCRIPTION: &'static str = "List open Warnings, oldest first: what a person should \
        look at and decide on, with the answers each takes. A dismissed one is still open; \
        `dismissed` filters on it.";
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
                warning::list_page(connection, filter, input.offset.get(), input.limit.get())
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
    type Output = Warning;

    async fn call(
        &self,
        _: CallContext,
        input: WarningGetInput,
    ) -> Result<Warning, OperationError> {
        Ok(self
            .store
            .call(move |connection| warning::get(connection, &input.warning_id))
            .await?)
    }
}

pub struct WarningDismiss {
    store: Store,
    bus: EventBus,
}

impl Operation for WarningDismiss {
    const NAME: &'static str = "warning_dismiss";
    const DESCRIPTION: &'static str = "Dismiss a Warning: it leaves the top of the Library but \
        stays open and can still be answered. Records who and when. Raising it again (its \
        condition back, or another of its kind about the same Title or Root) clears this.";
    type Input = WarningDismissInput;
    type Output = Warning;

    async fn call(
        &self,
        context: CallContext,
        input: WarningDismissInput,
    ) -> Result<Warning, OperationError> {
        let bus = self.bus.clone();
        let by = context.caller.to_string();
        Ok(self
            .store
            .call(move |connection| warning::dismiss(connection, &bus, &input.warning_id, &by))
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningAnswerInput {
    pub warning_id: WarningId,
    /// One of the Warning's `answers`.
    pub answer: WarningAnswer,
    /// For `want` on a Title with no Profile yet, such as one only a scan adopted.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
}

pub struct WarningAnswerOp {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for WarningAnswerOp {
    const NAME: &'static str = "warning_answer";
    const DESCRIPTION: &'static str = "Answer a Warning, which closes it. still_wanted takes \
        keep (asked again after wants.ask_after_days) or cancel (cancels the Want). \
        file_gone takes want (its Parts are wanted again, by the Title's Want or a new one with \
        the Title's Profile or profile_id) or remove (the Title leaves the Library, unless \
        other files of it are on disk; its files are deleted only with \
        engine.delete_removed_files on). videos_beside takes keep, which only closes it.";
    type Input = WarningAnswerInput;
    type Output = Warning;

    async fn call(
        &self,
        _: CallContext,
        input: WarningAnswerInput,
    ) -> Result<Warning, OperationError> {
        if let Some(profile_id) = &input.profile_id {
            check_profile(&self.profiles, profile_id)?;
        }
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| {
                warning::answer(
                    connection,
                    &bus,
                    &input.warning_id,
                    input.answer,
                    input.profile_id,
                )
            })
            .await?)
    }
}

/// A typo would otherwise surface only later, as a failed Job.
fn check_profile(profiles: &Profiles, profile_id: &ProfileId) -> Result<(), OperationError> {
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
