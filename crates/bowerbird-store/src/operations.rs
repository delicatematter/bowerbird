use std::collections::BTreeMap;

use bowerbird_core::id::{LibraryId, ProfileId, WantId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, KindReceiver, Library, Operation,
    OperationError, Part, PartChange, Registry, RegistryError, Scope, Want, WantState, date,
};
use bowerbird_rules::Profiles;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::store::{Store, StoreError};
use crate::want;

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
        .register(WantPause(SetStored::new(store, bus)))?
        .register(WantResume(SetStored::new(store, bus)))?
        .register(WantCancel(SetStored::new(store, bus)))?;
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
        if let Err(error) = self.profiles.get(&input.profile_id) {
            if error.kind != ErrorKind::NotFound {
                return Err(error);
            }
            return Err(OperationError {
                kind: ErrorKind::InvalidInput,
                message: format!("profile_id: {}", error.message),
                ..error
            });
        }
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
    const DESCRIPTION: &'static str = "Add a Want for a Title. It stays pending until a \
        metadata source matches the Title. A film already known, such as one a Library scan \
        adopted, is reused.";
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantListInput {
    /// Only Wants in this state.
    #[serde(default)]
    pub state: Option<WantState>,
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
    const DESCRIPTION: &'static str = "List Wants, oldest first.";
    const READ_ONLY: bool = true;
    type Input = WantListInput;
    type Output = WantListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantListInput,
    ) -> Result<WantListOutput, OperationError> {
        let mut wants = self.store.call(|connection| want::list(connection)).await?;
        // Not a WHERE clause: a NULL stored state is derived from the Parts, in Rust.
        if let Some(state) = input.state {
            wants.retain(|want| want.state == state);
        }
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
    const DESCRIPTION: &'static str = "Get one Want with the Parts of its Title.";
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
        Use plan to see which Parts would move.";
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
            applied: commit == want::Commit::Apply,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantStateInput {
    pub want_id: WantId,
}

/// What want_pause, want_resume and want_cancel share.
struct SetStored {
    store: Store,
    bus: EventBus,
}

impl SetStored {
    fn new(store: &Store, bus: &EventBus) -> Self {
        Self {
            store: store.clone(),
            bus: bus.clone(),
        }
    }

    async fn call(
        &self,
        id: WantId,
        set: fn(&mut rusqlite::Connection, &EventBus, &WantId) -> Result<Want, StoreError>,
    ) -> Result<Want, OperationError> {
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| set(connection, &bus, &id))
            .await?)
    }
}

pub struct WantPause(SetStored);

impl Operation for WantPause {
    const NAME: &'static str = "want_pause";
    const DESCRIPTION: &'static str = "Pause a matched Want: no Job starts for it, and a \
        running Job waits where it is (its download keeps going in the client). want_resume \
        lets it go on. Another Want for the same Title can't start a Job for a Part this \
        Want's waiting Job holds.";
    type Input = WantStateInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantStateInput) -> Result<Want, OperationError> {
        self.0.call(input.want_id, want::pause).await
    }
}

pub struct WantResume(SetStored);

impl Operation for WantResume {
    const NAME: &'static str = "want_resume";
    const DESCRIPTION: &'static str =
        "Let a paused Want go on; its Jobs carry on where they stopped.";
    type Input = WantStateInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantStateInput) -> Result<Want, OperationError> {
        self.0.call(input.want_id, want::resume).await
    }
}

pub struct WantCancel(SetStored);

impl Operation for WantCancel {
    const NAME: &'static str = "want_cancel";
    const DESCRIPTION: &'static str = "Withdraw a Want for good. No Job starts for it, a \
        running Job stops at its next step, and files already in the Library stay. To want \
        the Title again, add a new Want.";
    type Input = WantStateInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantStateInput) -> Result<Want, OperationError> {
        self.0.call(input.want_id, want::cancel).await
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
