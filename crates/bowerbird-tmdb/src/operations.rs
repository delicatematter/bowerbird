use bowerbird_core::id::WantId;
use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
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
        .register(WantMatch {
            tmdb: tmdb.clone(),
            store: store.clone(),
            bus: bus.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleSearchInput {
    /// Only "film" so far.
    pub kind: Kind,
    pub name: String,
    #[serde(default)]
    pub year: Option<u16>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSearchOutput {
    /// Best match first. Only the cinema date is filled in; want_match fetches the rest.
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
pub struct WantMatchInput {
    pub want_id: WantId,
    /// The film to match, from title_search. Without it the Want's own name and year
    /// are searched, and only a result with the same name (case and punctuation aside) is taken.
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
        let current = self
            .store
            .call(move |connection| want::get(connection, want_id))
            .await?;
        // Checked again when stored; this saves the fetch.
        if current.state != WantState::Pending {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("want {want_id} is {}, not pending", current.state),
            ));
        }
        let tmdb_id = match input.tmdb_id {
            Some(id) => id,
            None => self.best_match(&current).await?,
        };
        let ids = ExternalIds {
            tmdb_id: Some(tmdb_id),
            imdb_id: None,
        };
        let metadata = self.tmdb.lookup(&ids).await?;
        let today = bowerbird_core::date::today();
        let bus = self.bus.clone();
        Ok(self
            .store
            .call(move |connection| {
                let want = want::match_title(connection, &bus, want_id, &metadata, &today)?;
                let parts = want::parts(connection, want.title.id)?;
                Ok(WantMatchOutput { want, parts })
            })
            .await?)
    }
}

impl WantMatch {
    /// A wrong film is worse than asking, so a search hit counts only with the same name
    /// as `want::comparable` sees it; TMDB's order (by popularity) breaks ties.
    async fn best_match(&self, want: &Want) -> Result<u64, OperationError> {
        let query = TitleQuery {
            kind: want.title.kind,
            name: want.title.name.clone(),
            year: want.title.year,
        };
        let found = self.tmdb.search(&query).await?;
        let name = want::comparable(&want.title.name);
        let exact = found
            .iter()
            .find(|title| want::comparable(&title.name) == name)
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
            format!("no film named {:?}", want.title.name),
        );
        Err(if seen.is_empty() {
            error.with_hint("check the name and year, or pass tmdb_id")
        } else {
            error.with_hint(format!("pass tmdb_id; TMDB suggests {}", seen.join(", ")))
        })
    }
}
