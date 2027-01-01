//! Automations past Config itself: what a save does to their webhooks, when each last ran, and
//! the test of one.

use bowerbird_automations::{Automation, FUNCTIONS, SampleOutcome, Webhook, samples, test};
use bowerbird_core::id::{AutomationId, TitleId};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError, blocking,
};
use bowerbird_script::ScriptError;
use bowerbird_settings::config::Config;
use bowerbird_wants::automation::{self, LastRun};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Claims the kind and gives the steps its items.
pub(crate) fn claim(config: &mut Config, store: &Store) -> anyhow::Result<()> {
    let automations = config.kind::<Automation>()?;
    automation::read_from(store, automations);
    config.save_with::<Automation>(|connection, id, item| {
        let saved: Automation = serde_json::from_value(item.clone())?;
        automation::saved(connection, &AutomationId::new(id.as_str()), &saved)?;
        bowerbird_engine::cancel_dropped_webhooks(connection)
    });
    config.delete_with::<Automation>(|connection, id, _| {
        automation::deleted(connection, &AutomationId::new(id.as_str()))?;
        bowerbird_engine::cancel_dropped_webhooks(connection)
    });
    Ok(())
}

/// Forgets what nobody sends since an edit by hand. Once no check refuses the start.
pub(crate) fn started(store: &Store) -> Result<(), StoreError> {
    store.call_at_start(|connection| {
        automation::started(connection)?;
        bowerbird_engine::cancel_dropped_webhooks(connection)
    })
}

pub(crate) fn register(registry: &mut Registry, store: &Store) -> Result<(), RegistryError> {
    registry.register(AutomationList(store.clone()))?;
    registry.register(AutomationCheck(store.clone()))?;
    Ok(())
}

struct AutomationList(Store);

#[derive(Debug, Serialize, JsonSchema)]
struct AutomationListOutput {
    /// In the order they run.
    automations: Vec<AutomationRow>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct AutomationRow {
    id: AutomationId,
    #[serde(flatten)]
    automation: Automation,
    /// `None` before its first run.
    last_run: Option<LastRun>,
}

impl Operation for AutomationList {
    const NAME: &'static str = "automation_list";
    const DESCRIPTION: &'static str = "Automations in the order they run, each with its last run. \
        settings_save saves one, kind `automation`.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = AutomationListOutput;

    async fn call(
        &self,
        _: CallContext,
        _: NoInput,
    ) -> Result<AutomationListOutput, OperationError> {
        let (all, mut runs) = (self.0)
            .read(|connection| {
                Ok((
                    automation::all(connection)?,
                    automation::last_runs(connection)?,
                ))
            })
            .await?;
        let automations = (all.into_iter())
            .map(|(id, automation)| AutomationRow {
                last_run: runs.remove(&id),
                id,
                automation,
            })
            .collect();
        Ok(AutomationListOutput { automations })
    }
}

struct AutomationCheck(Store);

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AutomationCheckInput {
    draft: Automation,
    /// Titles to test too.
    #[serde(default)]
    title_ids: Vec<TitleId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct AutomationCheckOutput {
    /// What runs: `code`, or what `form` makes.
    code: String,
    /// Why it cannot run at all.
    error: Option<ScriptError>,
    /// The test events of each trigger, then `title_ids` at each: what it would do.
    events: Vec<SampleOutcome>,
    /// What a script can call.
    functions: Vec<String>,
}

impl Operation for AutomationCheck {
    const NAME: &'static str = "automation_check";
    const DESCRIPTION: &'static str =
        "Tests an automation on test events: what it would do at each.";
    const READ_ONLY: bool = true;
    type Input = AutomationCheckInput;
    type Output = AutomationCheckOutput;

    async fn call(
        &self,
        _: CallContext,
        input: AutomationCheckInput,
    ) -> Result<AutomationCheckOutput, OperationError> {
        let automation = input.draft;
        if automation.code.is_none() && automation.form.is_none() {
            let message = "form or code: one of them";
            return Err(OperationError::new(ErrorKind::InvalidInput, message));
        }
        let mut errors = (automation.webhook.as_ref()).map_or_else(Vec::new, Webhook::validate);
        if let (Some(form), None) = (&automation.form, &automation.code) {
            errors.extend(form.refused_conditions(&automation.triggers));
        }
        if !errors.is_empty() {
            let errors: Vec<_> = (errors.iter())
                .map(|error| format!("{}: {}", error.field, error.message))
                .collect();
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                errors.join("; "),
            ));
        }
        let ids = input.title_ids;
        let triggers = automation.triggers.clone();
        let mut events = samples(&triggers);
        let from_library = (self.0)
            .read(move |connection| {
                (triggers.iter())
                    .flat_map(|trigger| ids.iter().map(|id| (*trigger, id)))
                    .map(|(trigger, id)| automation::samples_of(connection, trigger, id))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await?;
        events.extend(from_library.into_iter().flatten());
        let code = automation.source();
        let (error, events) = match blocking(move || test(&automation, events)).await? {
            Ok(events) => (None, events),
            Err(error) => (Some(error), Vec::new()),
        };
        Ok(AutomationCheckOutput {
            code,
            error,
            events,
            functions: FUNCTIONS.map(str::to_owned).to_vec(),
        })
    }
}
