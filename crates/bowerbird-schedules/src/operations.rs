use bowerbird_core::id::ScheduleId;
use bowerbird_core::schedule::When;
use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError, date,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::schedules::{Schedule, ScheduleRun, Schedules};

pub fn register(registry: &mut Registry, schedules: &Schedules) -> Result<(), RegistryError> {
    registry
        .register(ScheduleList(schedules.clone()))?
        .register(ScheduleGet(schedules.clone()))?
        .register(ScheduleSet(schedules.clone()))?
        .register(ScheduleRunNow(schedules.clone()))?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScheduleListOutput {
    pub schedules: Vec<Schedule>,
    /// The server's clock, RFC 3339 in UTC: a time picked for a next run is read against it.
    pub now: String,
}

pub struct ScheduleList(Schedules);

impl Operation for ScheduleList {
    const NAME: &'static str = "schedule_list";
    const DESCRIPTION: &'static str = "Every Schedule: the recurring work Bowerbird does by \
        itself (feed_poll, missing_search, library_scan, title_refresh, backup, retention), \
        each with whether it is on, when it runs (every so many minutes, daily at a time, or \
        weekly on a day at a time, in schedules.utc_offset), its next run, whether it runs \
        now, and its last few runs with what each did.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ScheduleListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ScheduleListOutput, OperationError> {
        Ok(ScheduleListOutput {
            schedules: self.0.list().await?,
            now: date::timestamp(date::now_seconds()),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleIdInput {
    /// As schedule_list gives it.
    pub schedule_id: ScheduleId,
}

pub struct ScheduleGet(Schedules);

impl Operation for ScheduleGet {
    const NAME: &'static str = "schedule_get";
    const DESCRIPTION: &'static str =
        "One Schedule, as schedule_list gives it, with its last few runs.";
    const READ_ONLY: bool = true;
    type Input = ScheduleIdInput;
    type Output = Schedule;

    async fn call(
        &self,
        _: CallContext,
        input: ScheduleIdInput,
    ) -> Result<Schedule, OperationError> {
        Ok(self.0.get(&input.schedule_id).await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSetInput {
    pub schedule_id: ScheduleId,
    /// Off, it never runs by itself; schedule_run still runs it.
    #[serde(default)]
    pub on: Option<bool>,
    /// `{"every": {"minutes": 15}}`, `{"daily": {"at": "03:00"}}` or
    /// `{"weekly": {"day": "sunday", "at": "03:00"}}`.
    #[serde(default)]
    pub when: Option<When>,
    /// RFC 3339: its next run, e.g. a first Library scan a minute from now. Without it, a
    /// Schedule turned on or retimed next runs at the first slot after now.
    #[serde(default)]
    pub next_run_at: Option<String>,
}

pub struct ScheduleSet(Schedules);

impl Operation for ScheduleSet {
    const NAME: &'static str = "schedule_set";
    const DESCRIPTION: &'static str = "Switch a Schedule on or off, retime it, or set its next \
        run. Takes effect at once, without a restart. Fields left out stay as they are.";
    type Input = ScheduleSetInput;
    type Output = Schedule;

    async fn call(
        &self,
        context: CallContext,
        input: ScheduleSetInput,
    ) -> Result<Schedule, OperationError> {
        let next_run_at = input
            .next_run_at
            .as_deref()
            .map(|at| {
                date::seconds(at).ok_or_else(|| {
                    OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("next_run_at: {at:?} is not RFC 3339 in UTC, YYYY-MM-DDTHH:MM:SSZ"),
                    )
                })
            })
            .transpose()?;
        self.0
            .set(
                &input.schedule_id,
                input.on,
                input.when,
                next_run_at,
                context.caller.to_string(),
            )
            .await
    }
}

pub struct ScheduleRunNow(Schedules);

impl Operation for ScheduleRunNow {
    const NAME: &'static str = "schedule_run";
    const DESCRIPTION: &'static str = "Run a Schedule now, on or off, and answer with the run \
        once it ends: what it did, or why it failed. Its next run stays as it was. Refused \
        while the Schedule runs: two runs never overlap.";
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
