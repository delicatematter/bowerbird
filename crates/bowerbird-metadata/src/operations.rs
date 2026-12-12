use std::sync::Arc;

use bowerbird_core::id::{PartId, TitleId, WantId};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::tag::classify;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, ExternalIds, Kind, Nudge, Operation, OperationError, Part,
    Registry, RegistryError, Tag, Title, Want,
};
use bowerbird_library::{PlacementScript, RootChoice};
use bowerbird_store::{Store, StoreError, want};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pick::{Pick, pick};

pub fn register(
    registry: &mut Registry,
    source: &Arc<dyn MetadataSource>,
    store: &Store,
    bus: &EventBus,
    placement: &PlacementScript,
) -> Result<(), RegistryError> {
    registry
        .register(TitleSearch {
            source: Arc::clone(source),
            store: store.clone(),
        })?
        .register(TitleLookup {
            source: Arc::clone(source),
            store: store.clone(),
            placement: placement.clone(),
        })?
        .register(WantMatch {
            source: Arc::clone(source),
            store: store.clone(),
            bus: bus.clone(),
        })?
        .register(TitleRefresh {
            source: Arc::clone(source),
            store: store.clone(),
            bus: bus.clone(),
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
    /// Best match first.
    pub titles: Vec<Found>,
}

/// A metadata source's Title, and whether Bowerbird already has it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Found {
    /// Parts are not filled in: a film has only its cinema date, a show none.
    pub title: TitleMetadata,
    /// Set when it is in the Library or wanted; want_add would change that Title.
    pub known: Option<Known>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Known {
    pub title_id: TitleId,
    /// Its Want, while anything of it is still missing.
    pub want_id: Option<WantId>,
}

pub struct TitleSearch {
    source: Arc<dyn MetadataSource>,
    store: Store,
}

impl Operation for TitleSearch {
    const NAME: &'static str = "title_search";
    const DESCRIPTION: &'static str = "Search the metadata source for films or shows by name, \
        and year if known. Same-named results differ in year, original_name and overview. \
        Pass the chosen one's ids.tmdb_id to title_lookup (its Tags and where it would be \
        placed) and to want_add. `known` means it is already in the Library or wanted.";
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
        let found = self.source.search(&query).await?;
        let titles = self
            .store
            .call(move |connection| {
                found
                    .into_iter()
                    .map(|title| {
                        let known = known(connection, &title)?;
                        Ok(Found { title, known })
                    })
                    .collect::<Result<Vec<_>, StoreError>>()
            })
            .await?;
        Ok(TitleSearchOutput { titles })
    }
}

fn known(connection: &Connection, title: &TitleMetadata) -> Result<Option<Known>, StoreError> {
    let Some(tmdb_id) = title.ids.tmdb_id else {
        return Ok(None);
    };
    let known = want::by_tmdb_id(connection, title.kind, tmdb_id)?;
    Ok(known.map(|(title_id, want_id)| Known { title_id, want_id }))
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
    /// What the Classifier makes of it.
    pub tags: Vec<Tag>,
    /// Where the Placement script would put it. Absent without a Library.
    pub placement: Option<RootChoice>,
    pub known: Option<Known>,
}

pub struct TitleLookup {
    source: Arc<dyn MetadataSource>,
    store: Store,
    placement: PlacementScript,
}

impl Operation for TitleLookup {
    const NAME: &'static str = "title_lookup";
    const DESCRIPTION: &'static str = "Fetch one film or show from the metadata source, \
        storing nothing: its episodes and release dates, the Tags the Classifier gives it, \
        and the Root the Placement script would put it in. The preview before want_add.";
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
        let title = self.source.lookup(input.kind, &ids).await?;
        let tags: Vec<Tag> = classify(title.kind, title.year, &title.facts)
            .into_iter()
            .collect();
        // Never stored: the script reads only Kind, name, year and Tags.
        let unsaved = Title {
            id: TitleId::generate(),
            kind: title.kind,
            name: title.name.clone(),
            year: title.year,
            ids: title.ids.clone(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            follow: false,
            removed: false,
            tags: tags.clone(),
        };
        let script = self.placement.clone();
        let placement = tokio::task::spawn_blocking(move || script.choose(&unsaved, None))
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let metadata = title.clone();
        let known = self
            .store
            .call(move |connection| known(connection, &metadata))
            .await?;
        Ok(TitleLookupOutput {
            title,
            tags,
            placement,
            known,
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
    /// leave the Want needing a pick.
    #[serde(default)]
    pub tmdb_id: Option<u64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantMatchOutput {
    pub want: Want,
    pub parts: Vec<Part>,
}

pub struct WantMatch {
    source: Arc<dyn MetadataSource>,
    store: Store,
    bus: EventBus,
}

impl Operation for WantMatch {
    const NAME: &'static str = "want_match";
    const DESCRIPTION: &'static str = "Match an unmatched Want to a Title from the metadata source: fills in the Title's ids and adds its Parts with their release dates.";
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
        if current.matched {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("want {want_id} is already matched"),
            ));
        }
        let known = &current.title.ids;
        let ids = match input.tmdb_id {
            Some(id) => ExternalIds {
                tmdb_id: Some(id),
                ..ExternalIds::default()
            },
            None if known.tmdb_id.is_some()
                || known.imdb_id.is_some()
                || known.tvdb_id.is_some() =>
            {
                known.clone()
            }
            None => self.search_one(&current).await?,
        };
        let metadata = self.source.lookup(current.title.kind, &ids).await?;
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
    /// The worker's rule, [`pick`]. Several fitting results mark the Want as needing a pick
    /// before the error, so the worker stops retrying it too.
    async fn search_one(&self, want: &Want) -> Result<ExternalIds, OperationError> {
        let query = TitleQuery {
            kind: want.title.kind,
            name: want.title.name.clone(),
            year: want.title.year,
        };
        let found = self.source.search(&query).await?;
        let error = match pick(&want.title, &found) {
            Pick::One(ids) => return Ok(ids),
            Pick::Several { count, .. } => {
                let (bus, id) = (self.bus.clone(), want.id.clone());
                self.store
                    .call(move |connection| want::mark_needs_pick(connection, &bus, &id))
                    .await?;
                OperationError::new(
                    ErrorKind::Conflict,
                    format!(
                        "{count} of the {} named {:?} fit; pick one",
                        want.title.kind, want.title.name
                    ),
                )
            }
            Pick::Nothing(_) => OperationError::new(
                ErrorKind::NotFound,
                format!("no {} named {:?}", want.title.kind, want.title.name),
            ),
        };
        let mut seen = Vec::new();
        for title in found.iter().take(5) {
            let year = title.year.map(|y| format!(" ({y})")).unwrap_or_default();
            let id = title.ids.tmdb_id.unwrap_or_default();
            seen.push(format!("{}{year}: {id}", title.name));
        }
        Err(if seen.is_empty() {
            error.with_hint("check the name and year, or pass tmdb_id")
        } else {
            error.with_hint(format!(
                "pass tmdb_id; the source suggests {}",
                seen.join(", ")
            ))
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleRefreshInput {
    /// Refresh this matched Title. Without it, every matched show that is followed or has
    /// a Want.
    #[serde(default)]
    pub title_id: Option<TitleId>,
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
    /// The Want a followed show got for its new episodes.
    pub wanted: Option<WantId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefreshFailure {
    pub title_id: TitleId,
    pub error: String,
}

pub struct TitleRefresh {
    source: Arc<dyn MetadataSource>,
    store: Store,
    bus: EventBus,
}

impl Operation for TitleRefresh {
    const NAME: &'static str = "title_refresh";
    const DESCRIPTION: &'static str = "Fetch matched Titles again from the metadata source: adds newly announced episodes as Parts (skipped unless the Want's Scope takes future ones, or without a Want the show is followed, which gives them a Want) and updates changed release dates, leaving existing Parts' states alone.";
    type Input = TitleRefreshInput;
    type Output = TitleRefreshOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleRefreshInput,
    ) -> Result<TitleRefreshOutput, OperationError> {
        refresh(self.source.as_ref(), &self.store, &self.bus, input.title_id).await
    }
}

/// What `title_refresh` runs.
pub async fn refresh(
    source: &dyn MetadataSource,
    store: &Store,
    bus: &EventBus,
    asked: Option<TitleId>,
) -> Result<TitleRefreshOutput, OperationError> {
    let titles: Vec<Title> = match &asked {
        Some(id) => {
            let title = store
                .call({
                    let id = id.clone();
                    move |connection| want::title(connection, &id)
                })
                .await?;
            if title.ids == ExternalIds::default() {
                return Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!("title {id} is not matched"),
                )
                .with_hint("want_match its Want first"));
            }
            vec![title]
        }
        None => {
            store
                .call(|connection| want::followed_shows(connection))
                .await?
        }
    };
    let today = bowerbird_core::date::today();
    let mut output = TitleRefreshOutput::default();
    for title in titles {
        let title_id = title.id;
        let metadata = match source.lookup(title.kind, &title.ids).await {
            Ok(metadata) => metadata,
            Err(error) if asked.is_some() => return Err(error),
            Err(error) => {
                output.failed.push(RefreshFailure {
                    title_id,
                    error: error.to_string(),
                });
                continue;
            }
        };
        let refreshed = {
            let (today, bus, id) = (today.clone(), bus.clone(), title_id.clone());
            store
                .call(move |connection| {
                    want::refresh_title(connection, &bus, &id, &metadata, &today)
                })
                .await?
        };
        bus.nudge(Nudge::Title {
            title_id: title_id.clone(),
        });
        output.refreshed.push(RefreshedTitle {
            title_id,
            added: refreshed.added,
            redated: refreshed.redated,
            wanted: refreshed.wanted,
        });
    }
    Ok(output)
}
