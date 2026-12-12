//! Registers the library operations; `title_list`, `title_get`, the Tag operations and
//! `placement_explain` live here.

use std::sync::Arc;

use bowerbird_core::id::{RootId, TitleId};
use bowerbird_core::plugin::{ContainerReader, DownloadProgress};
use bowerbird_core::{
    CallContext, ErrorKind, Event, EventBus, Kind, Limit, Offset, Operation, OperationError, Page,
    Registry, RegistryError, Resolution, Tag, TagOrigin, Title, Want, Warning, WarningKind,
    WouldTake,
};
use bowerbird_store::tag::{self, TitleTag};
use bowerbird_store::want::{self, TitleFilter, TitleSummary};
use bowerbird_store::warning;
use bowerbird_store::{PartGroup, Store, by_season, event_log};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::library_scan::{LibraryScan, LibraryUnmatched, no_library};
use crate::media_file::{self, MediaFile};
use crate::placement_script::{PlacementScript, RootChoice};
use crate::root_storage::RootList;
use crate::unmatched::{LibraryAdopt, LibraryIgnore};

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    placement: &PlacementScript,
    reader: Arc<dyn ContainerReader>,
    shadow: bool,
) -> Result<(), RegistryError> {
    registry
        .register(LibraryScan::new(
            store.clone(),
            bus.clone(),
            placement.clone(),
            reader,
        ))?
        .register(RootList {
            store: store.clone(),
            placement: placement.clone(),
        })?
        .register(LibraryUnmatched {
            store: store.clone(),
        })?
        .register(LibraryAdopt {
            store: store.clone(),
            bus: bus.clone(),
            placement: placement.clone(),
        })?
        .register(LibraryIgnore {
            store: store.clone(),
            bus: bus.clone(),
            placement: placement.clone(),
        })?
        .register(TitleList {
            store: store.clone(),
        })?
        .register(TitleGet {
            store: store.clone(),
            shadow,
        })?
        .register(TagList {
            store: store.clone(),
        })?
        .register(TagAdd(SetTag {
            store: store.clone(),
            bus: bus.clone(),
        }))?
        .register(TagRemove(SetTag {
            store: store.clone(),
            bus: bus.clone(),
        }))?
        .register(PlacementExplain {
            store: store.clone(),
            placement: placement.clone(),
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
    /// true: only the Library, Titles with a file on disk; false: only those with none, as
    /// a Want nothing has arrived for yet; null: both. Default true.
    #[serde(default = "held_default")]
    pub held: Option<bool>,
    /// Only Titles with every one of these Tags.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Only Titles with a file on disk in this Root.
    #[serde(default)]
    pub root_id: Option<RootId>,
    /// Only Titles whose every file on disk is at least this resolution; a file whose
    /// resolution is unknown is below every one.
    #[serde(default)]
    pub min_resolution: Option<Resolution>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

fn held_default() -> Option<bool> {
    Some(true)
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListOutput {
    #[serde(flatten)]
    pub page: Page<TitleSummary>,
}

pub struct TitleList {
    pub(crate) store: Store,
}

impl Operation for TitleList {
    const NAME: &'static str = "title_list";
    const DESCRIPTION: &'static str = "List the Library's Titles, those with a file on disk, by name, a leading \"The\", \"A\" or \"An\" \
        aside, or only those whose name contains `name`; `held: false` lists the Titles with \
        nothing on disk instead (Wants nothing has arrived for), `held: null` both. `kinds`, \
        `tags`, `root_id` and `min_resolution` narrow it further, all together. Each comes \
        with how many of their Parts are out, how many of those are available, how \
        many are not out yet, and the progress of their running Downloads. Titles adopted by \
        library_scan are here without a Want.";
    const READ_ONLY: bool = true;
    type Input = TitleListInput;
    type Output = TitleListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListInput,
    ) -> Result<TitleListOutput, OperationError> {
        let filter = TitleFilter {
            kinds: input.kinds,
            name: input.name.filter(|name| !name.trim().is_empty()),
            held: input.held,
            tags: input.tags,
            root_id: input.root_id,
            min_resolution: input.min_resolution,
            offset: input.offset.get(),
            limit: input.limit.get(),
        };
        let page = self
            .store
            .call(move |connection| want::titles(connection, &filter))
            .await?;
        Ok(TitleListOutput {
            page: Page::new(page.titles, page.total, input.offset),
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
    /// `engine.shadow`: while on, a Want that is not `live` only records what it would take.
    pub shadow: bool,
    pub title: Title,
    /// Every Part by season, `skipped` ones too. A film's one group has no season.
    pub seasons: Vec<PartGroup>,
    /// Live media files only, by Part.
    pub media_files: Vec<MediaFile>,
    /// Its open Want: what is still missing or on its way.
    pub want: Option<Want>,
    /// Its running Downloads, one each, with the Parts they are for.
    pub downloads: Vec<DownloadProgress>,
    /// What shadowed Jobs chose for its Parts, upgrades of files on disk too, one entry per
    /// decision, newest first. `want.would_take` holds the same for a Want's Parts.
    pub would_take: Vec<WouldTake>,
    /// Its open `file_gone` Warnings: the Parts whose file went, until someone answers.
    pub file_gone: Vec<Warning>,
}

pub struct TitleGet {
    pub(crate) store: Store,
    pub(crate) shadow: bool,
}

impl Operation for TitleGet {
    const NAME: &'static str = "title_get";
    const DESCRIPTION: &'static str = "Get one Title with its Parts by season, their media \
        files, its open Want, `file_gone` Warnings and the progress of its running Downloads. \
        While `shadow` is on, `would_take` says what shadowed Jobs chose for its Parts, upgrades included.";
    const READ_ONLY: bool = true;
    type Input = TitleGetInput;
    type Output = TitleGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleGetInput,
    ) -> Result<TitleGetOutput, OperationError> {
        let id = input.title_id;
        let shadow = self.shadow;
        Ok(self
            .store
            .call(move |connection| {
                Ok(TitleGetOutput {
                    shadow,
                    title: want::title(connection, &id)?,
                    seasons: by_season(want::parts(connection, &id)?),
                    media_files: media_file::live_of_title(connection, &id)?,
                    want: want::of_title(connection, &id)?,
                    downloads: want::downloads(connection, std::slice::from_ref(&id))?
                        .remove(&id)
                        .unwrap_or_default(),
                    would_take: want::would_take_of(connection, &id)?,
                    file_gone: warning::open_about(
                        connection,
                        &warning::Subject::Title(id.clone()),
                        WarningKind::FileGone,
                    )?,
                })
            })
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TagListInput {
    pub title_id: TitleId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TagListOutput {
    /// By Tag, removed ones too: `origin` says which came from the Classifier and which a
    /// person added or removed.
    pub tags: Vec<TitleTag>,
}

pub struct TagList {
    store: Store,
}

impl Operation for TagList {
    const NAME: &'static str = "tag_list";
    const DESCRIPTION: &'static str = "List a Title's Tags with where each came from: the \
        Classifier, or a person or agent who added or removed it.";
    const READ_ONLY: bool = true;
    type Input = TagListInput;
    type Output = TagListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TagListInput,
    ) -> Result<TagListOutput, OperationError> {
        let tags = self
            .store
            .call(move |connection| tag::list(connection, &input.title_id))
            .await?;
        Ok(TagListOutput { tags })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TagInput {
    pub title_id: TitleId,
    /// Lowercased, words joined with `-`: `Stand Up` is `stand-up`.
    pub tag: Tag,
}

struct SetTag {
    store: Store,
    bus: EventBus,
}

impl SetTag {
    /// Logs `tag_added` or `tag_removed` only when the Title's visible Tags changed.
    async fn set(
        &self,
        context: CallContext,
        input: TagInput,
        origin: TagOrigin,
    ) -> Result<Title, OperationError> {
        let (title, logged) = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let changed = tag::set(&transaction, &input.title_id, &input.tag, origin)?;
                let title = want::title(&transaction, &input.title_id)?;
                let logged = if changed {
                    let by = context.caller.to_string();
                    let (title, tag) = (title.clone(), input.tag);
                    let event = match origin {
                        TagOrigin::Removed => Event::TagRemoved { by, title, tag },
                        TagOrigin::Added | TagOrigin::Classifier => {
                            Event::TagAdded { by, title, tag }
                        }
                    };
                    Some(event_log::append(&transaction, &event)?)
                } else {
                    None
                };
                transaction.commit()?;
                Ok((title, logged))
            })
            .await?;
        if let Some(logged) = logged {
            self.bus.publish(logged);
        }
        Ok(title)
    }
}

pub struct TagAdd(SetTag);

impl Operation for TagAdd {
    const NAME: &'static str = "tag_add";
    const DESCRIPTION: &'static str = "Add a Tag to a Title. It stays through every refresh, \
        and the Placement script sees it from the next placement on; files already placed do \
        not move.";
    type Input = TagInput;
    type Output = Title;

    async fn call(&self, context: CallContext, input: TagInput) -> Result<Title, OperationError> {
        self.0.set(context, input, TagOrigin::Added).await
    }
}

pub struct TagRemove(SetTag);

impl Operation for TagRemove {
    const NAME: &'static str = "tag_remove";
    const DESCRIPTION: &'static str = "Remove a Tag from a Title. The Classifier does not \
        bring it back on refresh; tag_add undoes it.";
    type Input = TagInput;
    type Output = Title;

    async fn call(&self, context: CallContext, input: TagInput) -> Result<Title, OperationError> {
        self.0.set(context, input, TagOrigin::Removed).await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementExplainInput {
    pub title_id: TitleId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlacementExplainOutput {
    /// With the Tags the Placement script sees.
    pub title: Title,
    pub choice: RootChoice,
}

pub struct PlacementExplain {
    store: Store,
    placement: PlacementScript,
}

impl Operation for PlacementExplain {
    const NAME: &'static str = "placement_explain";
    const DESCRIPTION: &'static str = "Say which Root a Title's files go to and why: the Root \
        its files are already in, else what the Placement script makes of its Tags, else the \
        default Root. Changes nothing.";
    const READ_ONLY: bool = true;
    type Input = PlacementExplainInput;
    type Output = PlacementExplainOutput;

    async fn call(
        &self,
        _: CallContext,
        input: PlacementExplainInput,
    ) -> Result<PlacementExplainOutput, OperationError> {
        let (title, current) = self
            .store
            .call(move |connection| {
                let title = want::title(connection, &input.title_id)?;
                let current = media_file::root_of_title(connection, &title.id)?;
                Ok((title, current))
            })
            .await?;
        let placement = self.placement.clone();
        let (title, choice) = tokio::task::spawn_blocking(move || {
            let choice = placement.choose(&title, current.as_ref());
            (title, choice)
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let choice = choice.ok_or_else(no_library)?;
        Ok(PlacementExplainOutput { title, choice })
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{PartId, ProfileId, RootId};
    use bowerbird_core::{Caller, Quality, Revision, Scope};
    use bowerbird_store::want::NewWant;

    use super::*;
    use crate::media_file::{LibraryPath, NewMediaFile};

    #[tokio::test]
    async fn title_get_groups_by_season_with_live_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_store::testing::store(&dir);
        let title_id = store
            .call(|connection| {
                let want = want::add(
                    connection,
                    &EventBus::default(),
                    NewWant {
                        kind: Kind::Show,
                        name: "Severance".into(),
                        year: Some(2022),
                        ids: Default::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("hd"),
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
                    root_id: RootId::new("shows"),
                    path: LibraryPath::new(path),
                    bytes: 100,
                    quality: Quality::default(),
                    revision: Revision::default(),
                    unchecked: None,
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
        let got = TitleGet {
            store,
            shadow: true,
        }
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
        assert!(got.want.is_some());
    }
}
