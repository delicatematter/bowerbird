use bowerbird_core::id::{PartId, TitleId, WantId};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, Operation, OperationError, Part, Registry,
    RegistryError, Want, WantState,
};
use bowerbird_store::{Store, want};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tmdb::Tmdb;

pub fn register(
    registry: &mut Registry,
    tmdb: &Tmdb,
    store: &Store,
    bus: &EventBus,
) -> Result<(), RegistryError> {
    registry
        .register(TitleSearch { tmdb: tmdb.clone() })?
        .register(TitleLookup { tmdb: tmdb.clone() })?
        .register(WantMatch {
            tmdb: tmdb.clone(),
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(TitleRefresh {
            tmdb: tmdb.clone(),
            store: store.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleSearchInput {
    /// `film`, or a show: `series`, `daily_show`, `anime`.
    pub kind: Kind,
    pub name: String,
    #[serde(default)]
    pub year: Option<u16>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSearchOutput {
    /// Best match first. Parts are not filled in: a film has only its cinema date, a
    /// show none; want_match fetches the rest.
    pub titles: Vec<TitleMetadata>,
}

pub struct TitleSearch {
    tmdb: Tmdb,
}

impl Operation for TitleSearch {
    const NAME: &'static str = "title_search";
    const DESCRIPTION: &'static str = "Search the metadata source for Titles by name and year, e.g. to pick a tmdb_id for want_match.";
    const READ_ONLY: bool = true;
    type Input = TitleSearchInput;
    type Output = TitleSearchOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleSearchInput,
    ) -> Result<TitleSearchOutput, OperationError> {
        let query = TitleQuery {
            kind: input.kind,
            name: input.name,
            year: input.year,
        };
        let titles = self.tmdb.search(&query).await?;
        Ok(TitleSearchOutput { titles })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleLookupInput {
    pub kind: Kind,
    /// From title_search.
    pub tmdb_id: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleLookupOutput {
    pub title: TitleMetadata,
}

pub struct TitleLookup {
    tmdb: Tmdb,
}

impl Operation for TitleLookup {
    const NAME: &'static str = "title_lookup";
    const DESCRIPTION: &'static str = "Fetch one Title from the metadata source with its Parts \
        and their release dates, storing nothing.";
    const READ_ONLY: bool = true;
    type Input = TitleLookupInput;
    type Output = TitleLookupOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleLookupInput,
    ) -> Result<TitleLookupOutput, OperationError> {
        let ids = ExternalIds {
            tmdb_id: Some(input.tmdb_id),
            ..ExternalIds::default()
        };
        let title = self.tmdb.lookup(input.kind, &ids).await?;
        Ok(TitleLookupOutput { title })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantMatchInput {
    pub want_id: WantId,
    /// The Title to match, from title_search. Without it the Title's own ids are looked
    /// up, as the worker does; failing those its name and year are searched, and only a
    /// result with the same name (case and punctuation aside) is taken.
    #[serde(default)]
    pub tmdb_id: Option<u64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantMatchOutput {
    pub want: Want,
    pub parts: Vec<Part>,
}

pub struct WantMatch {
    tmdb: Tmdb,
    store: Store,
    bus: EventBus,
}

impl Operation for WantMatch {
    const NAME: &'static str = "want_match";
    const DESCRIPTION: &'static str = "Match a pending Want to a Title from the metadata source: fills in the Title's ids and adds its Parts with their release dates.";
    type Input = WantMatchInput;
    type Output = WantMatchOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantMatchInput,
    ) -> Result<WantMatchOutput, OperationError> {
        let want_id = input.want_id;
        let id = want_id.clone();
        let current = self
            .store
            .call(move |connection| want::get(connection, &id))
            .await?;
        // Checked again when stored; this saves the fetch.
        if current.state != WantState::Pending {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("want {want_id} is {}, not pending", current.state),
            ));
        }
        let known = &current.title.ids;
        let tmdb = |id| ExternalIds {
            tmdb_id: Some(id),
            ..ExternalIds::default()
        };
        let ids = match input.tmdb_id {
            Some(id) => tmdb(id),
            None if known.tmdb_id.is_some()
                || known.imdb_id.is_some()
                || known.tvdb_id.is_some() =>
            {
                known.clone()
            }
            None => tmdb(self.best_match(&current).await?),
        };
        let metadata = self.tmdb.lookup(current.title.kind, &ids).await?;
        let today = bowerbird_core::date::today();
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| {
                let want = want::match_title(connection, &bus, &want_id, &metadata, &today)?;
                let parts = want::parts(connection, &want.title.id)?;
                Ok(WantMatchOutput { want, parts })
            })
            .await?)
    }
}

impl WantMatch {
    /// A wrong film is worse than asking, so a search hit counts only with the same name
    /// as `comparable` sees it; TMDB's order (by popularity) breaks ties.
    async fn best_match(&self, want: &Want) -> Result<u64, OperationError> {
        let query = TitleQuery {
            kind: want.title.kind,
            name: want.title.name.clone(),
            year: want.title.year,
        };
        let found = self.tmdb.search(&query).await?;
        let name = comparable(&want.title.name);
        let exact = found
            .iter()
            .find(|title| comparable(&title.name) == name)
            .and_then(|title| title.ids.tmdb_id);
        if let Some(id) = exact {
            return Ok(id);
        }
        let mut seen = Vec::new();
        for title in found.iter().take(5) {
            let year = title.year.map(|y| format!(" ({y})")).unwrap_or_default();
            let id = title.ids.tmdb_id.unwrap_or_default();
            seen.push(format!("{}{year}: {id}", title.name));
        }
        let error = OperationError::new(
            ErrorKind::NotFound,
            format!("no {} named {:?}", want.title.kind, want.title.name),
        );
        Err(if seen.is_empty() {
            error.with_hint("check the name and year, or pass tmdb_id")
        } else {
            error.with_hint(format!("pass tmdb_id; TMDB suggests {}", seen.join(", ")))
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleRefreshInput {
    /// Refresh this Want's Title. Without it, every matched show whose Want is not
    /// cancelled.
    #[serde(default)]
    pub want_id: Option<WantId>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct TitleRefreshOutput {
    pub refreshed: Vec<RefreshedTitle>,
    /// One show the source cannot answer for does not stop the rest.
    pub failed: Vec<RefreshFailure>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefreshedTitle {
    pub title_id: TitleId,
    pub added: Vec<PartId>,
    /// Parts whose release dates changed; their states did not.
    pub redated: Vec<PartId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefreshFailure {
    pub title_id: TitleId,
    pub error: String,
}

pub struct TitleRefresh {
    tmdb: Tmdb,
    store: Store,
}

impl Operation for TitleRefresh {
    const NAME: &'static str = "title_refresh";
    const DESCRIPTION: &'static str = "Fetch matched Titles again from the metadata source: adds newly announced episodes as Parts (skipped unless the Want's Scope takes future ones) and updates changed release dates, leaving existing Parts' states alone.";
    type Input = TitleRefreshInput;
    type Output = TitleRefreshOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleRefreshInput,
    ) -> Result<TitleRefreshOutput, OperationError> {
        refresh(&self.tmdb, &self.store, input.want_id).await
    }
}

/// What `title_refresh` runs; the engine calls it on a timer with no Want.
pub async fn refresh(
    source: &dyn MetadataSource,
    store: &Store,
    want_id: Option<WantId>,
) -> Result<TitleRefreshOutput, OperationError> {
    let wants = match &want_id {
        Some(id) => {
            let want = store
                .call({
                    let id = id.clone();
                    move |connection| want::get(connection, &id)
                })
                .await?;
            if want.state == WantState::Pending {
                return Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!("want {id} is pending"),
                )
                .with_hint("want_match it first"));
            }
            vec![want]
        }
        None => {
            store
                .call(|connection| want::matched_shows(connection))
                .await?
        }
    };
    let today = bowerbird_core::date::today();
    let mut output = TitleRefreshOutput::default();
    for want in wants {
        let (id, title_id) = (want.id, want.title.id);
        let metadata = match source.lookup(want.title.kind, &want.title.ids).await {
            Ok(metadata) => metadata,
            Err(error) if want_id.is_some() => return Err(error),
            Err(error) => {
                output.failed.push(RefreshFailure {
                    title_id,
                    error: error.to_string(),
                });
                continue;
            }
        };
        let today = today.clone();
        let refreshed = store
            .call(move |connection| want::refresh_title(connection, &id, &metadata, &today))
            .await?;
        output.refreshed.push(RefreshedTitle {
            title_id,
            added: refreshed.added,
            redated: refreshed.redated,
        });
    }
    Ok(output)
}
