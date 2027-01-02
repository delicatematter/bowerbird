//! `list_test` and `list_preview`: what the Lists page shows of a List without changing anything.

use std::collections::BTreeMap;

use bowerbird_core::config::foreign_secrets;
use bowerbird_core::id::{ConfigItemId, ListId};
use bowerbird_core::{
    CallContext, ConfigKind as _, ErrorKind, NoInput, Operation, OperationError, Registry,
    RegistryError, ToolClass, ValidationError,
};
use bowerbird_secrets::{Plaintext, SecretName};
use bowerbird_titles::recheck_profile;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::follow::{Counts, Lists};
use crate::list_config::List;

pub fn register(registry: &mut Registry, lists: &Lists) -> Result<(), RegistryError> {
    registry
        .register(ListTest(lists.clone()))?
        .register(ListPreview(lists.clone()))?;
    Ok(())
}

/// Each list's answer, by id.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListTestOutput {
    pub lists: BTreeMap<ListId, ListAnswer>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListAnswer {
    /// The films and shows on it, when it answered.
    pub titles: Option<usize>,
    /// Why it was not read.
    #[schemars(with = "Option<bowerbird_core::FreeText>")]
    pub error: Option<String>,
}

struct ListTest(Lists);

impl Operation for ListTest {
    const NAME: &'static str = "list_test";
    const DESCRIPTION: &'static str =
        "Reads each list that is on: how many titles it holds, or why it does not answer.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = NoInput;
    type Output = ListTestOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ListTestOutput, OperationError> {
        let lists = self.0.lists.borrow().clone();
        let tests = lists
            .iter()
            .filter(|(_, list)| list.enabled)
            .map(|(id, list)| async move {
                let secret = self.0.secret(id, list);
                let answer = match self.0.readers.count(list, secret.as_ref()).await {
                    Ok(titles) => ListAnswer {
                        titles: Some(titles),
                        error: None,
                    },
                    Err(error) => ListAnswer {
                        titles: None,
                        error: Some(error.to_string()),
                    },
                };
                (id.clone(), answer)
            });
        Ok(ListTestOutput {
            lists: futures::future::join_all(tests).await.into_iter().collect(),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPreviewInput {
    pub list_id: ListId,
    pub list: List,
    /// By the secret's name in `list`; never saved.
    #[serde(default)]
    pub secrets: BTreeMap<SecretName, Plaintext>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListPreviewOutput {
    /// None with `errors`.
    pub counts: Option<Counts>,
    /// Why `list` would not save; when any, it was not read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationError>,
}

struct ListPreview(Lists);

impl Operation for ListPreview {
    const NAME: &'static str = "list_preview";
    const DESCRIPTION: &'static str =
        "Counts what a list, saved or not, would ask for. Saves nothing.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = ListPreviewInput;
    type Output = ListPreviewOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ListPreviewInput,
    ) -> Result<ListPreviewOutput, OperationError> {
        let ListPreviewInput {
            list_id,
            list,
            secrets,
        } = input;
        let named = list.secret();
        let own = ConfigItemId::from(list_id.clone());
        let mut errors = foreign_secrets(
            List::KEY,
            &own,
            named.map(|(field, name)| (field, name.as_str())),
        );
        errors.extend(list.validate());
        if let Err(error) = recheck_profile(&self.0.handles.profiles, &list.profile) {
            errors.push(ValidationError::new("profile", error.to_string()));
        }
        if !errors.is_empty() {
            return Ok(ListPreviewOutput {
                counts: None,
                errors,
            });
        }
        let given = named.and_then(|(_, name)| secrets.get(name)).cloned();
        let secret = given.or_else(|| self.0.secret(&list_id, &list));
        match self.0.counted(&list, secret.as_ref()).await? {
            Ok(counts) => Ok(ListPreviewOutput {
                counts: Some(counts),
                errors,
            }),
            Err(error) => Err(OperationError::new(
                ErrorKind::Unavailable,
                error.to_string(),
            )),
        }
    }
}
