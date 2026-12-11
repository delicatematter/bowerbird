//! Registers the library operations; `title_list` and `title_get` live here.

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::DownloadProgress;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Kind, KindReceiver, Library, Operation, OperationError,
    Registry, RegistryError, Title, Want,
};
use bowerbird_store::want::{self, TitleFilter, TitleSummary};
use bowerbird_store::{PartGroup, Store, by_season};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::library_scan::{LibraryScan, LibraryUnmatched};
use crate::media_file::{self, MediaFile};

const MAX_LIMIT: u32 = 500;

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    libraries: KindReceiver<Library>,
) -> Result<(), RegistryError> {
    registry
        .register(LibraryScan {
            store: store.clone(),
            bus: bus.clone(),
            libraries,
        })?
        .register(LibraryUnmatched {
            store: store.clone(),
        })?
        .register(TitleList {
            store: store.clone(),
        })?
        .register(TitleGet {
            store: store.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleListInput {
    /// Only Titles of these Kinds. Default: every Kind.
    #[serde(default)]
    pub kinds: Vec<Kind>,
    /// Only Titles whose name contains this, case aside.
    #[serde(default)]
    pub name: Option<String>,
    /// Skip this many; with `limit`, pages through the list.
    #[serde(default)]
    pub offset: u32,
    /// At most this many, up to 500. Default 100.
    #[serde(default = "default_limit")]
    pub limit: u32,
}

fn default_limit() -> u32 {
    100
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListOutput {
    /// By name, a leading "The", "A" or "An" aside.
    pub titles: Vec<TitleSummary>,
    /// Titles matching the filter across every page.
    pub total: u32,
    /// Of `total`, those with at least one `available` Part.
    pub available: u32,
}

pub struct TitleList {
    pub(crate) store: Store,
}

impl Operation for TitleList {
    const NAME: &'static str = "title_list";
    const DESCRIPTION: &'static str = "List Titles by name, with how many of their Parts are \
        out and wanted, how many of those are available, how many are not out yet, and the \
        progress of their running Downloads. Titles adopted by library_scan are here without \
        a Want.";
    const READ_ONLY: bool = true;
    type Input = TitleListInput;
    type Output = TitleListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListInput,
    ) -> Result<TitleListOutput, OperationError> {
        if input.limit == 0 || input.limit > MAX_LIMIT {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("limit must be 1 to {MAX_LIMIT}"),
            ));
        }
        let filter = TitleFilter {
            kinds: input.kinds,
            name: input.name.filter(|name| !name.trim().is_empty()),
            offset: input.offset,
            limit: input.limit,
        };
        let page = self
            .store
            .call(move |connection| want::titles(connection, &filter))
            .await?;
        Ok(TitleListOutput {
            titles: page.titles,
            total: page.total,
            available: page.available,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleGetInput {
    pub title_id: TitleId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleGetOutput {
    pub title: Title,
    /// Every Part by season, `skipped` ones too. A film's one group has no season.
    pub seasons: Vec<PartGroup>,
    /// Live media files only, by Part.
    pub media_files: Vec<MediaFile>,
    /// Oldest first; empty for a Title only adopted from disk.
    pub wants: Vec<Want>,
    /// Its running Downloads, one each, with the Parts they are for.
    pub downloads: Vec<DownloadProgress>,
}

pub struct TitleGet {
    pub(crate) store: Store,
}

impl Operation for TitleGet {
    const NAME: &'static str = "title_get";
    const DESCRIPTION: &'static str = "Get one Title with its Parts by season, their media \
        files, the Wants for it and the progress of its running Downloads.";
    const READ_ONLY: bool = true;
    type Input = TitleGetInput;
    type Output = TitleGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleGetInput,
    ) -> Result<TitleGetOutput, OperationError> {
        let id = input.title_id;
        Ok(self
            .store
            .call(move |connection| {
                Ok(TitleGetOutput {
                    title: want::title(connection, &id)?,
                    seasons: by_season(want::parts(connection, &id)?),
                    media_files: media_file::live_of_title(connection, &id)?,
                    wants: want::of_title(connection, &id)?,
                    downloads: want::downloads(connection, std::slice::from_ref(&id))?
                        .remove(&id)
                        .unwrap_or_default(),
                })
            })
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{LibraryId, PartId, ProfileId};
    use bowerbird_core::{Caller, Quality, Revision, Scope};
    use bowerbird_store::StoreSettings;
    use bowerbird_store::want::NewWant;

    use super::*;
    use crate::media_file::{LibraryPath, MIGRATIONS, NewMediaFile};

    #[tokio::test]
    async fn title_get_groups_by_season_with_live_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[MIGRATIONS],
        );
        let title_id = store
            .call(|connection| {
                let want = want::add(
                    connection,
                    &EventBus::default(),
                    NewWant {
                        kind: Kind::Series,
                        name: "Severance".into(),
                        year: Some(2022),
                        ids: Default::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("hd"),
                        library_id: LibraryId::new("shows"),
                    },
                )?;
                let title_id = want.title.id;
                connection.execute(
                    "INSERT INTO part (id, title_id, state, season, number)
                     VALUES (printf('part_%017d', 1), ?1, 'available', 2, 1),
                            (printf('part_%017d', 2), ?1, 'available', 1, 1),
                            (printf('part_%017d', 3), ?1, 'missing', 1, 2)",
                    [&title_id],
                )?;
                let s1e1: PartId = connection.query_row(
                    "SELECT id FROM part WHERE season = 1 AND number = 1",
                    [],
                    |row| row.get(0),
                )?;
                let file = |path: &str| NewMediaFile {
                    part_id: s1e1.clone(),
                    library_id: LibraryId::new("shows"),
                    path: LibraryPath::new(path),
                    bytes: 100,
                    quality: Quality::default(),
                    revision: Revision::default(),
                };
                media_file::record(connection, &file("old.mkv"))?;
                let new = media_file::record(connection, &file("new.mkv"))?;
                media_file::retire(connection, &s1e1, &new)?;
                Ok(title_id)
            })
            .await
            .unwrap();

        let context = CallContext {
            caller: Caller::Local,
        };
        let got = TitleGet { store }
            .call(context, TitleGetInput { title_id })
            .await
            .unwrap();
        let seasons: Vec<(Option<u32>, usize)> = got
            .seasons
            .iter()
            .map(|group| (group.season, group.parts.len()))
            .collect();
        assert_eq!(seasons, vec![(Some(1), 2), (Some(2), 1)]);
        let paths: Vec<&str> = got.media_files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["new.mkv"], "the replaced file is not live");
        assert_eq!(got.wants.len(), 1);
    }
}
