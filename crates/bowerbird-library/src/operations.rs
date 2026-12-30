//! Registers the library operations; `title_list_tags` and `title_explain_placement` live here.

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::store::Store;
use bowerbird_core::{
    CallContext, EventBus, Operation, OperationError, Registry, RegistryError, Title,
};
use bowerbird_profiles::Profiles;
use bowerbird_wants::tag::{self, TitleTag};
use bowerbird_wants::want;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::doctor::FactsOf;
use crate::folder_list::FolderList;
use crate::gauges::Statting;
use crate::library_config::LibraryConfig;
use crate::library_scan::{LibraryScan, no_library};
use crate::media_path_choice::{ByRules, MediaPathChoice};
use crate::media_path_storage::MediaPathList;
use crate::unmatched::{LibraryAdopt, LibraryIgnore};

#[allow(clippy::too_many_arguments, reason = "what `app` built, passed once")]
pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    library_config: &LibraryConfig,
    profiles: &Profiles,
    scan: &LibraryScan,
    statting: &Statting,
    remove_refused_of: &bowerbird_core::RemoveRefusedOf<MediaPathId>,
    facts_of: &FactsOf,
) -> Result<(), RegistryError> {
    registry
        .register(MediaPathList {
            store: store.clone(),
            library_config: library_config.clone(),
            statting: statting.clone(),
            remove_refused_of: remove_refused_of.clone(),
            scanning: scan.scanning(),
            copy_checks: scan.copy_checks().clone(),
        })?
        .register(FolderList {
            library_config: library_config.clone(),
        })?
        .register(scan.unmatched(facts_of))?
        .register(LibraryAdopt {
            store: store.clone(),
            bus: bus.clone(),
            library_config: library_config.clone(),
            profiles: profiles.clone(),
            reader: scan.reader(),
        })?
        .register(LibraryIgnore {
            store: store.clone(),
            bus: bus.clone(),
            library_config: library_config.clone(),
        })?
        .register(TitleListTags {
            store: store.clone(),
        })?
        .register(TitleExplainPlacement {
            store: store.clone(),
            library_config: library_config.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleListTagsInput {
    pub title_id: TitleId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListTagsOutput {
    /// By tag, those taken away too, each with where it came from.
    pub tags: Vec<TitleTag>,
}

pub struct TitleListTags {
    store: Store,
}

impl Operation for TitleListTags {
    const NAME: &'static str = "title_list_tags";
    const AS_WRITTEN: bool = true;
    const DESCRIPTION: &'static str = "A title's tags with where each came from: an automation, \
        or a person who added or removed it.";
    const READ_ONLY: bool = true;
    type Input = TitleListTagsInput;
    type Output = TitleListTagsOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListTagsInput,
    ) -> Result<TitleListTagsOutput, OperationError> {
        let tags = self
            .store
            .read(move |connection| tag::list(connection, &input.title_id))
            .await?;
        Ok(TitleListTagsOutput { tags })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleExplainPlacementInput {
    pub title_id: TitleId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleExplainPlacementOutput {
    pub title: Title,
    /// Null when no media path takes the title.
    pub choice: Option<MediaPathChoice>,
    /// Where a new title of its kind and tags goes: each media path that takes its kind,
    /// top to bottom, then the default.
    pub by_rules: ByRules,
}

pub struct TitleExplainPlacement {
    pub(crate) store: Store,
    pub(crate) library_config: LibraryConfig,
}

impl Operation for TitleExplainPlacement {
    const NAME: &'static str = "title_explain_placement";
    const DESCRIPTION: &'static str = "Which media path a title's files go to and why: the one \
        its files are in, else the one picked at title_create, else the first that takes its \
        kind and whose tags it has (`rule`), else the last that takes its kind. `choice` is null \
        only while none takes it.";
    const READ_ONLY: bool = true;
    type Input = TitleExplainPlacementInput;
    type Output = TitleExplainPlacementOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleExplainPlacementInput,
    ) -> Result<TitleExplainPlacementOutput, OperationError> {
        let (title, placed) = self
            .store
            .call(move |connection| {
                let title = want::title(connection, &input.title_id)?;
                let placed = want::media_paths_of_title(connection, &title.id)?;
                Ok((title, placed))
            })
            .await?;
        let library = self.library_config.library().ok_or_else(no_library)?;
        let choice = crate::media_path_choice::choose(&library, &title, &placed);
        let by_rules =
            crate::media_path_choice::by_rules(&library, &self.library_config.naming(), &title);
        Ok(TitleExplainPlacementOutput {
            title,
            choice,
            by_rules,
        })
    }
}
