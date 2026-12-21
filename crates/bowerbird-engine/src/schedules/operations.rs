use bowerbird_core::Span;
use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::schedules::schedule::{Schedule, ScheduleRef, ScheduleRun, Schedules};

pub fn register(registry: &mut Registry, schedules: &Schedules) -> Result<(), RegistryError> {
    registry
        .register(ScheduleList(schedules.clone()))?
        .register(ScheduleSet(schedules.clone()))?
        .register(ScheduleRunNow(schedules.clone()))?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScheduleListOutput {
    pub schedules: Vec<Schedule>,
}

pub struct ScheduleList(Schedules);

impl Operation for ScheduleList {
    const NAME: &'static str = "schedule_list";
    const DESCRIPTION: &'static str = "Every Schedule: the recurring work Bowerbird does by \
        itself (new_releases, missing_search, library_scan, title_refresh, pruning, watch_sync), \
        each with whether it is on, how often it runs (`when`, like `6h`, counted \
        from the last run's start), its next run, whether it runs now, and \
        its last few runs with what each did.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ScheduleListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ScheduleListOutput, OperationError> {
        Ok(ScheduleListOutput {
            schedules: self.0.list().await?,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleIdInput {
    /// Its name, e.g. `missing_search`, or its id.
    pub schedule_id: ScheduleRef,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSetInput {
    /// Its name, e.g. `missing_search`, or its id.
    pub schedule_id: ScheduleRef,
    /// Off, it never runs by itself; schedule_run still runs it.
    #[serde(default)]
    pub on: Option<bool>,
    /// How often it runs, from `1m` to `365d`: like `15m`, `6h` or `1d`.
    #[serde(default)]
    pub when: Option<Span>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScheduleSetOutput {
    #[serde(flatten)]
    pub schedule: Schedule,
    /// What changed, e.g. `on · every 2h`; null when it already had the `on` and
    /// `when` given: nothing is logged.
    pub change: Option<String>,
}

pub struct ScheduleSet(Schedules);

impl Operation for ScheduleSet {
    const NAME: &'static str = "schedule_set";
    const DESCRIPTION: &'static str = "Switch a Schedule on or off, or retime it: turned on \
        or retimed, it next runs one `when` from now. Takes effect at once, without a restart. \
        Fields left out stay as they are, and so does a Schedule given what it has: `change` \
        null, its next run as it was. schedule_run runs one now. `schedule_id` takes its \
        name, e.g. `missing_search`, or its id.";
    type Input = ScheduleSetInput;
    type Output = ScheduleSetOutput;

    async fn call(
        &self,
        context: CallContext,
        input: ScheduleSetInput,
    ) -> Result<ScheduleSetOutput, OperationError> {
        let (schedule, change) = self
            .0
            .set(
                &input.schedule_id,
                input.on,
                input.when,
                context.caller.to_string(),
            )
            .await?;
        Ok(ScheduleSetOutput { schedule, change })
    }
}

pub struct ScheduleRunNow(Schedules);

impl Operation for ScheduleRunNow {
    const NAME: &'static str = "schedule_run";
    const DESCRIPTION: &'static str = "Start a run of a Schedule now, on or off. Answers at \
        once with the run started; it goes on after the call. When it ends, schedule_list \
        shows its outcome as the Schedule's last run, and a run that did something logs a \
        schedule_ran Event (event_list). Its next run stays as it was. Refused while the \
        Schedule runs: two runs never overlap. `schedule_id` takes its name or its id.";
    type Input = ScheduleIdInput;
    type Output = ScheduleRun;

    async fn call(
        &self,
        context: CallContext,
        input: ScheduleIdInput,
    ) -> Result<ScheduleRun, OperationError> {
        self.0
            .run(&input.schedule_id, context.caller.to_string())
            .await
    }
}
