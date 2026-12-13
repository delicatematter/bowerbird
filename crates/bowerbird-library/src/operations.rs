//! Registers the library operations; `title_list`, the Tag operations and
//! `placement_explain` live here.

use std::sync::Arc;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::ContainerReader;
use bowerbird_core::{
    CallContext, Event, EventBus, Kind, Limit, Offset, Operation, OperationError, Page, Registry,
    RegistryError, Resolution, Tag, TagOrigin, Title,
};
use bowerbird_store::tag::{self, TitleTag};
use bowerbird_store::want::{self, ReadOnlyMediaPathOf, TitleFilter, TitleSort, TitleSummary};
use bowerbird_store::{Store, event_log};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::library_scan::{LibraryScan, LibraryUnmatched, no_library};
use crate::media_file;
use crate::media_path_choice::{MediaPathChoice, MediaPathChooser, holds_order};
use crate::media_path_storage::{MediaPathList, read_only_media_path_of};
use crate::unmatched::{LibraryAdopt, LibraryIgnore};

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    placement: &MediaPathChooser,
    reader: Arc<dyn ContainerReader>,
) -> Result<(), RegistryError> {
    registry
        .register(LibraryScan::new(
            store.clone(),
            bus.clone(),
            placement.clone(),
            reader,
        ))?
        .register(MediaPathList {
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
            placement: placement.clone(),
            read_only_media_path_of: read_only_media_path_of(placement.clone()),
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
    /// Only Titles whose first Tag, in the Media path choice's order, is this one: one of
    /// the output's `holds`.
    #[serde(default)]
    pub holds: Option<Tag>,
    /// Only Titles whose every file on disk is at least this resolution; a file whose
    /// resolution is unknown is below every one.
    #[serde(default)]
    pub min_resolution: Option<Resolution>,
    /// Only Titles with a file on disk below this resolution, one whose resolution is
    /// unknown included: the held Titles `min_resolution` leaves out.
    #[serde(default)]
    pub below_resolution: Option<Resolution>,
    /// true: only Titles with a file on disk whose resolution is unknown.
    #[serde(default)]
    pub resolution_unknown: bool,
    /// `name` (default), `year` (newest first), `added` (latest first file first) or
    /// `size` (most bytes on disk first).
    #[serde(default)]
    pub sort: TitleSort,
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
    /// The Tags some listed Title is first under, in the Media path choice's order; what
    /// the input `holds` takes. `film` and `show` first.
    pub holds: Vec<Tag>,
}

pub struct TitleList {
    pub(crate) store: Store,
    pub(crate) placement: MediaPathChooser,
    pub(crate) read_only_media_path_of: ReadOnlyMediaPathOf,
}

impl Operation for TitleList {
    const NAME: &'static str = "title_list";
    const DESCRIPTION: &'static str = "List the Library's Titles, those with a file on disk, in `sort` order (by name by \
        default, a leading \"The\", \"A\" or \"An\" aside), or only those whose name contains `name`; `held: false` lists the Titles with \
        nothing on disk instead (Wants nothing has arrived for), `held: null` both. `kinds`, \
        `tags`, `holds`, `min_resolution`, `below_resolution` and `resolution_unknown` narrow it further, \
        all together. Each comes with how many of their Parts are out, how many of those are \
        available, how many are not out yet, the progress of their running Downloads, the \
        `bytes` of their files on disk, the lowest `resolution` among them and whether a running \
        Job is `upgrading` one of their files. Titles adopted by \
        library_scan are here without a Want. `holds` lists the Tags Titles are first under in the \
        Media path choice's order; the input `holds` lists the Titles under one.";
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
            holds_order: self
                .placement
                .library()
                .map_or_else(|| Tag::broad().to_vec(), |library| holds_order(&library)),
            holds: input.holds,
            min_resolution: input.min_resolution,
            below_resolution: input.below_resolution,
            resolution_unknown: input.resolution_unknown,
            sort: input.sort,
            offset: input.offset.get(),
            limit: input.limit.get(),
        };
        let read_only_media_path_of = self.read_only_media_path_of.clone();
        let (page, mut holds) = self
            .store
            .call(move |connection| {
                let holds = want::holds_claimed(connection, filter.held, &filter.holds_order)?;
                let mut page = want::titles(connection, &filter)?;
                for summary in &mut page.titles {
                    if let Some(state) = summary.want_state
                        && want::read_only_media_path(
                            connection,
                            &read_only_media_path_of,
                            &summary.title,
                            state,
                        )?
                        .is_some()
                    {
                        summary.want_state = Some(state.on_read_only_media_path());
                    }
                }
                Ok((page, holds))
            })
            .await?;
        holds.sort_by_key(|tag| !tag.is_broad());
        Ok(TitleListOutput {
            page: Page::new(page.titles, page.total, input.offset),
            holds,
        })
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
        and a Media path holding it is chosen from the Title's next placement on; files already \
        placed do not move, and the Title stays in the Media path they are in.";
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
    pub title: Title,
    pub choice: MediaPathChoice,
}

pub struct PlacementExplain {
    store: Store,
    placement: MediaPathChooser,
}

impl Operation for PlacementExplain {
    const NAME: &'static str = "placement_explain";
    const DESCRIPTION: &'static str = "Say which Media path a Title's files go to and why: the Media path \
        its files are already in, else the one picked at want_add, else the one holding \
        its narrowest Tag, else the default Media path. Changes nothing.";
    const READ_ONLY: bool = true;
    type Input = PlacementExplainInput;
    type Output = PlacementExplainOutput;

    async fn call(
        &self,
        _: CallContext,
        input: PlacementExplainInput,
    ) -> Result<PlacementExplainOutput, OperationError> {
        let (title, placed) = self
            .store
            .call(move |connection| {
                let title = want::title(connection, &input.title_id)?;
                let placed = media_file::media_paths_of_title(connection, &title.id)?;
                Ok((title, placed))
            })
            .await?;
        let choice = self
            .placement
            .choose(&title, &placed)
            .ok_or_else(no_library)?;
        Ok(PlacementExplainOutput { title, choice })
    }
}
