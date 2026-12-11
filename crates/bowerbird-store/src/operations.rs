use std::collections::BTreeMap;

use bowerbird_core::id::{LibraryId, ProfileId, TitleId, WantId, WarningId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, KindReceiver, Library, NoInput, Operation,
    OperationError, Part, PartChange, Registry, RegistryError, Scope, Title, Want, Warning,
    WarningAnswer, date,
};
use bowerbird_rules::Profiles;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::{want, warning};

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    profiles: &Profiles,
    libraries: &KindReceiver<Library>,
) -> Result<(), RegistryError> {
    registry
        .register(WantAdd {
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
            libraries: libraries.clone(),
        })?
        .register(WantList {
            store: store.clone(),
        })?
        .register(WantGet {
            store: store.clone(),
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
        .register(WarningAnswerOp {
            store: store.clone(),
            bus: bus.clone(),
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
    pub profile_id: ProfileId,
    pub library_id: LibraryId,
}

pub struct WantAdd {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
    libraries: KindReceiver<Library>,
}

impl WantAdd {
    /// A typo would otherwise surface only later, as a failed Job.
    fn check_ids(&self, input: &WantAddInput) -> Result<(), OperationError> {
        check_profile(&self.profiles, &input.profile_id)?;
        let libraries = self.libraries.borrow();
        let Some(library) = libraries.get(&input.library_id) else {
            let known: Vec<&str> = libraries.keys().map(LibraryId::as_str).collect();
            let hint = if known.is_empty() {
                "no Library is configured; add one under config/libraries/".to_owned()
            } else {
                format!("known: {}", known.join(", "))
            };
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("library_id: no Library named {}", input.library_id),
            )
            .with_hint(hint));
        };
        holds_kind(&libraries, &input.library_id, library, input.kind)
    }
}

/// Refuses a Kind the Library does not hold, naming the Libraries that do.
fn holds_kind(
    libraries: &BTreeMap<LibraryId, Library>,
    library_id: &LibraryId,
    library: &Library,
    kind: Kind,
) -> Result<(), OperationError> {
    if library.holds(kind) {
        return Ok(());
    }
    let fit: Vec<&str> = libraries
        .iter()
        .filter(|(_, library)| library.holds(kind))
        .map(|(id, _)| id.as_str())
        .collect();
    let hint = if fit.is_empty() {
        format!("no Library holds {kind}; add it to a Library's kinds")
    } else {
        format!("Libraries that hold {kind}: {}", fit.join(", "))
    };
    let kinds: Vec<&str> = library.kinds.iter().map(|kind| kind.as_str()).collect();
    Err(OperationError::new(
        ErrorKind::InvalidInput,
        format!(
            "library_id: Library {library_id} does not hold {kind}; its kinds are {}",
            kinds.join(", ")
        ),
    )
    .with_hint(hint))
}

impl Operation for WantAdd {
    const NAME: &'static str = "want_add";
    const DESCRIPTION: &'static str = "Ask for a Title. The Want lasts until everything it \
        asks for is in the Library, then goes; the Title keeps its Profile, and a show with \
        future on is followed. A Title already known (adopted by a scan, removed, or wanted \
        before) is reused; one with an open Want has that Want changed instead.";
    type Input = WantAddInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantAddInput) -> Result<Want, OperationError> {
        if input.name.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        self.check_ids(&input)?;
        let new = want::NewWant {
            kind: input.kind,
            name: input.name,
            year: input.year,
            ids: input.ids,
            scope: input.scope,
            profile_id: input.profile_id,
            library_id: input.library_id,
        };
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| want::add(connection, &bus, new))
            .await?)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantListOutput {
    pub wants: Vec<Want>,
}

pub struct WantList {
    store: Store,
}

impl Operation for WantList {
    const NAME: &'static str = "want_list";
    const DESCRIPTION: &'static str = "List the open Wants, oldest first: what is still \
        missing or on its way. A fulfilled or cancelled Want is gone; its Title stays in \
        the Library.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = WantListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<WantListOutput, OperationError> {
        let wants = self.store.call(|connection| want::list(connection)).await?;
        Ok(WantListOutput { wants })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantGetInput {
    pub want_id: WantId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantGetOutput {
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
}

impl Operation for WantGet {
    const NAME: &'static str = "want_get";
    const DESCRIPTION: &'static str = "Get one open Want: its Title, Profile, Scope and \
        progress, with the Title's Parts.";
    const READ_ONLY: bool = true;
    type Input = WantGetInput;
    type Output = WantGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantGetInput,
    ) -> Result<WantGetOutput, OperationError> {
        let output = self
            .store
            .call(move |connection| {
                let want = want::get(connection, &input.want_id)?;
                let parts = want::parts(connection, &want.title.id)?;
                Ok(WantGetOutput {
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
}

pub struct TitleSet {
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for TitleSet {
    const NAME: &'static str = "title_set";
    const DESCRIPTION: &'static str = "Change the Profile or the follow choice of a Title in \
        the Library. A better Profile starts upgrades; a followed show gets a Want for each \
        newly announced episode. Leave out what stays.";
    type Input = TitleSetInput;
    type Output = Title;

    async fn call(&self, _: CallContext, input: TitleSetInput) -> Result<Title, OperationError> {
        if let Some(profile_id) = &input.profile_id {
            check_profile(&self.profiles, profile_id)?;
        }
        let bus = self.bus.clone();
        let change = want::TitleChange {
            profile_id: input.profile_id,
            follow: input.follow,
        };
        Ok(self
            .store
            .call(move |connection| want::set_title(connection, &bus, &input.title_id, &change))
            .await?)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WarningListOutput {
    pub warnings: Vec<Warning>,
}

pub struct WarningList {
    store: Store,
}

impl Operation for WarningList {
    const NAME: &'static str = "warning_list";
    const DESCRIPTION: &'static str = "List open Warnings, oldest first: what a person should \
        look at and decide on, with the answers each takes.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = WarningListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<WarningListOutput, OperationError> {
        let warnings = self
            .store
            .call(|connection| warning::list(connection))
            .await?;
        Ok(WarningListOutput { warnings })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningAnswerInput {
    pub warning_id: WarningId,
    /// One of the Warning's `answers`.
    pub answer: WarningAnswer,
}

pub struct WarningAnswerOp {
    store: Store,
    bus: EventBus,
}

impl Operation for WarningAnswerOp {
    const NAME: &'static str = "warning_answer";
    const DESCRIPTION: &'static str = "Answer a Warning, which closes it. still_wanted takes \
        keep (asked again after wants.ask_after_days) or cancel (cancels the Want).";
    type Input = WarningAnswerInput;
    type Output = Warning;

    async fn call(
        &self,
        _: CallContext,
        input: WarningAnswerInput,
    ) -> Result<Warning, OperationError> {
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| {
                warning::answer(connection, &bus, &input.warning_id, input.answer)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn library(kinds: &[Kind]) -> Library {
        Library {
            path: "/media".into(),
            kinds: kinds.to_vec(),
            naming: Default::default(),
            storage: Default::default(),
            max_gone_percent: 10,
        }
    }

    #[test]
    fn a_kind_the_library_lacks_is_refused_naming_one_that_fits() {
        let films = LibraryId::new("films");
        let libraries = BTreeMap::from([
            (films.clone(), library(&[Kind::Film])),
            (LibraryId::new("shows"), library(&[Kind::Series])),
        ]);
        let check = |kind| holds_kind(&libraries, &films, &libraries[&films], kind);
        let refusal = check(Kind::Series).unwrap_err();
        assert_eq!(refusal.kind, ErrorKind::InvalidInput);
        assert!(
            refusal.message.contains("its kinds are film"),
            "{}",
            refusal.message
        );
        assert_eq!(
            refusal.hint.as_deref(),
            Some("Libraries that hold series: shows")
        );
        assert_eq!(
            check(Kind::Anime).unwrap_err().hint.as_deref(),
            Some("no Library holds anime; add it to a Library's kinds")
        );
        assert!(check(Kind::Film).is_ok());
    }
}
