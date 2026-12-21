//! Registers the library operations; the Tag operations and `placement_explain` live here.

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{
    CallContext, Event, EventBus, Operation, OperationError, Registry, RegistryError, Tag,
    TagOrigin, Title,
};
use bowerbird_wants::tag::{self, TitleTag};
use bowerbird_wants::want;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::doctor::FactsOf;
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
        })?
        .register(scan.unmatched(facts_of))?
        .register(LibraryAdopt {
            store: store.clone(),
            bus: bus.clone(),
            library_config: library_config.clone(),
        })?
        .register(LibraryIgnore {
            store: store.clone(),
            bus: bus.clone(),
            library_config: library_config.clone(),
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
            library_config: library_config.clone(),
        })?;
    Ok(())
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
    ) -> Result<TagOutput, OperationError> {
        let (title, logged) = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let changed = tag::set(&transaction, &input.title_id, &input.tag, origin)?;
                let title = want::title(&transaction, &input.title_id)?;
                let logged = if changed {
                    let by = context.caller.to_string();
                    let (title, tag) = (title.clone(), input.tag);
                    let (event, change) = match origin {
                        TagOrigin::Removed => {
                            let change = format!("tag {tag} removed");
                            (Event::TagRemoved { by, title, tag }, change)
                        }
                        TagOrigin::Added | TagOrigin::Classifier => {
                            let change = format!("tag {tag} added");
                            (Event::TagAdded { by, title, tag }, change)
                        }
                    };
                    Some((event_log::append(&transaction, &event)?, change))
                } else {
                    None
                };
                transaction.commit()?;
                Ok((title, logged))
            })
            .await?;
        let change = logged.map(|(logged, change)| {
            self.bus.publish(logged);
            change
        });
        Ok(TagOutput { title, change })
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TagOutput {
    #[serde(flatten)]
    pub title: Title,
    /// `tag stand-up added` or `tag stand-up removed`; null when the Title already showed it
    /// so: nothing is logged.
    pub change: Option<String>,
}

pub struct TagAdd(SetTag);

impl Operation for TagAdd {
    const NAME: &'static str = "tag_add";
    const DESCRIPTION: &'static str = "Add a Tag to a Title. It stays through every refresh, \
        and from the Title's next placement on its files go to the first Media path with a \
        placement rule the Title matches, Tags included; files \
        already placed do not move, and the Title stays in the Media path they are in. On a \
        Title that has it already, `change` is null. A Tag over 40 characters once saved \
        is refused.";
    type Input = TagInput;
    type Output = TagOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TagInput,
    ) -> Result<TagOutput, OperationError> {
        Tag::check_added([&input.tag])?;
        self.0.set(context, input, TagOrigin::Added).await
    }
}

pub struct TagRemove(SetTag);

impl Operation for TagRemove {
    const NAME: &'static str = "tag_remove";
    const DESCRIPTION: &'static str = "Remove a Tag from a Title. The Classifier does not \
        bring it back on refresh; tag_add undoes it. On a Title without it, `change` is null.";
    type Input = TagInput;
    type Output = TagOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TagInput,
    ) -> Result<TagOutput, OperationError> {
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
    /// Null when no Media path takes the Title.
    pub choice: Option<MediaPathChoice>,
    /// Where a new Title of its Kind and Tags goes: each Media path with a rule for its Kind,
    /// top to bottom, then the default.
    pub by_rules: ByRules,
}

pub struct PlacementExplain {
    pub(crate) store: Store,
    pub(crate) library_config: LibraryConfig,
}

impl Operation for PlacementExplain {
    const NAME: &'static str = "placement_explain";
    const DESCRIPTION: &'static str = "Say which Media path a Title's files go to and why: the Media path \
        its files are already in, else the one picked at want_add, else the first Media path, \
        in media_path_list's order, with a placement rule the Title matches (its Kind and every \
        Tag the rule names); `rule` is the rule that chose it. Else its Kind's default (reason \
        `default`). `choice` is null only while a default is missing. Changes nothing.";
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
                let placed = want::media_paths_of_title(connection, &title.id)?;
                Ok((title, placed))
            })
            .await?;
        let library = self.library_config.library().ok_or_else(no_library)?;
        let choice = crate::media_path_choice::choose(&library, &title, &placed);
        let by_rules = crate::media_path_choice::by_rules(&library, &title);
        Ok(PlacementExplainOutput {
            title,
            choice,
            by_rules,
        })
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{ProfileId, UserId};
    use bowerbird_core::{Caller, ErrorKind, ExternalIds, Kind, Scope};
    use bowerbird_wants::want::NewWant;

    use super::*;

    /// #1889: tag_add refuses a Tag over 40 characters in its saved form, and keeps nothing.
    #[tokio::test]
    async fn tag_add_refuses_a_tag_over_forty_characters() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(dir.path());
        let wanted = store
            .call(|connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Cedar Hollow".into(),
                    year: Some(2011),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add_picked(
                    connection,
                    &EventBus::default(),
                    input,
                    &want::Picked::default(),
                    &want::all_placeable(),
                    &want::adopts_nothing(),
                    "local",
                )
            })
            .await
            .unwrap();
        let add = TagAdd(SetTag {
            store: store.clone(),
            bus: EventBus::default(),
        });
        let call = |tag: &str| {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            let input = TagInput {
                title_id: wanted.title.id.clone(),
                tag: Tag::new(tag).unwrap(),
            };
            add.call(context, input)
        };

        // 41 characters typed, 40 once saved: the limit counts the saved form.
        let forty = format!("{} Tag!", "x".repeat(36));
        let added = call(&forty).await.unwrap();
        assert!(added.title.tags.iter().any(|tag| tag.as_str().len() == 40));
        let refused = call(&"y".repeat(41)).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput);
        assert_eq!(refused.message, "a Tag holds at most 40 characters");
        let title_id = wanted.title.id.clone();
        let tags = store
            .call(move |connection| want::title(connection, &title_id))
            .await
            .unwrap()
            .tags;
        assert!(
            !tags.iter().any(|tag| tag.as_str().starts_with('y')),
            "{tags:?}"
        );
    }
}
