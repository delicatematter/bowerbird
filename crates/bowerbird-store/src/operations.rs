use bowerbird_core::id::{LibraryId, ProfileId, WantId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Kind, Operation, OperationError, Part, PartChange, Registry,
    RegistryError, Scope, Want, WantState, date,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::want;

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
) -> Result<(), RegistryError> {
    registry
        .register(WantAdd {
            store: store.clone(),
            bus: bus.clone(),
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
}

impl Operation for WantAdd {
    const NAME: &'static str = "want_add";
    const DESCRIPTION: &'static str =
        "Add a Want for a Title. It stays pending until a metadata source matches the Title.";
    type Input = WantAddInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantAddInput) -> Result<Want, OperationError> {
        if input.name.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        let new = want::NewWant {
            kind: input.kind,
            name: input.name,
            year: input.year,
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
                let want = want::get(connection, input.want_id)?;
                let parts = want::parts(connection, want.title.id)?;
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
                want::rescope(connection, &bus, input.want_id, input.scope, &today, commit)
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
