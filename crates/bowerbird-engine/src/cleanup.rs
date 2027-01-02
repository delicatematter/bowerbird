//! Cleanup as people and agents use it, the timer that approves, and the pass of the `enumerate`
//! Schedule. What a mark is: `bowerbird_titles::cleanup`.

use std::collections::BTreeSet;

use bowerbird_core::id::TitleId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    CallContext, Limit, Offset, Operation, OperationError, Page, ToolClass, date,
};
use bowerbird_titles::cleanup::{self, Pending};
use bowerbird_titles::enumerate::{self, EnumerateSteps};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cleaning_up::LimitUsed;
use crate::engine::Engine;
use crate::schedules::Outcome;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupListInput {
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CleanupListOutput {
    #[serde(flatten)]
    pub page: Page<Pending>,
    /// How many films and shows have something not approved yet, across every page.
    pub waiting: u32,
    /// What `limit_reached` and `over_limit` were held against. Null until something approved is
    /// looked at.
    pub limit: Option<LimitUsed>,
}

pub struct CleanupList {
    pub(crate) engine: Engine,
}

impl Operation for CleanupList {
    const NAME: &'static str = "cleanup_list";
    const DESCRIPTION: &'static str = "What automations marked for cleanup, the one added first \
        on top: films, whole shows and seasons, none of them wanted any more. A show marked whole \
        is one row, with a row beside it for each season that is kept, or approved \
        before the show or due sooner. title_update's `keep` and `seasons_kept` keep one.";
    const READ_ONLY: bool = true;
    type Input = CleanupListInput;
    type Output = CleanupListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: CleanupListInput,
    ) -> Result<CleanupListOutput, OperationError> {
        let after = self.engine.inner.cleanup.get().approves_after();
        let store = &self.engine.inner.store;
        let mut pending = store.read(move |c| cleanup::pending(c, after)).await?;
        let limit = self.engine.note_not_deleted(&mut pending);
        let waiting = (pending.iter())
            .filter(|one| one.approved_at.is_none() && !one.keep)
            .map(|one| &one.title.id)
            .collect::<BTreeSet<_>>()
            .len();
        Ok(CleanupListOutput {
            limit,
            waiting: u32::try_from(waiting).unwrap_or(u32::MAX),
            page: Page::of(pending, input.offset, input.limit),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupApproveInput {
    /// From cleanup_list.
    pub title_id: TitleId,
    /// The row's; none for a film or a whole show.
    #[serde(default)]
    pub season: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CleanupApproveOutput {
    /// `approved`; null when it was already.
    pub change: Option<String>,
}

pub struct CleanupApprove {
    pub(crate) engine: Engine,
}

impl Operation for CleanupApprove {
    const NAME: &'static str = "cleanup_approve";
    const DESCRIPTION: &'static str = "Approve one marked film, show or season for cleanup; a \
        whole show takes in the marks of its seasons. \
        Refused when it is not marked. title_update's `keep` and `seasons_kept` take it back.";
    // Nothing is deleted by it.
    const CLASS: ToolClass = ToolClass::Settings;
    type Input = CleanupApproveInput;
    type Output = CleanupApproveOutput;

    async fn call(
        &self,
        context: CallContext,
        input: CleanupApproveInput,
    ) -> Result<CleanupApproveOutput, OperationError> {
        let by = context.caller.to_string();
        let CleanupApproveInput { title_id, season } = input;
        let logged = (self.engine.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let now = date::now_seconds();
                let logged = cleanup::approve(&transaction, &title_id, season, now, &by)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        let change = logged.is_some().then(|| "approved".to_owned());
        if let Some(event) = logged {
            self.engine.inner.bus.publish(event);
        }
        Ok(CleanupApproveOutput { change })
    }
}

impl Engine {
    /// Approves each mark older than `cleanup.auto_approve.after`, in Shadow too.
    pub async fn approve_marks(&self) -> Result<(), StoreError> {
        let Some(after) = self.inner.cleanup.get().approves_after() else {
            return Ok(());
        };
        let logged = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let logged = cleanup::approve_older(&transaction, date::now_seconds(), after)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        Ok(())
    }

    /// One pass of `enumerate`: each Title's turn in a transaction of its own, so nothing else
    /// waits long for the store. A restart ends it, and the next pass starts over.
    pub async fn enumerate(&self) -> Result<Outcome, StoreError> {
        let store = &self.inner.store;
        let (steps, title_ids) = store
            .call(|c| {
                let steps = EnumerateSteps::read(c)?;
                let title_ids = match steps.is_empty() {
                    true => Vec::new(),
                    false => enumerate::title_ids(c)?,
                };
                Ok((std::sync::Arc::new(steps), title_ids))
            })
            .await?;
        let (mut marked, mut runs) = (0_usize, Vec::new());
        for title_id in title_ids {
            let (steps, unplaceable_of) = (steps.clone(), self.unplaceable_of());
            let done = store
                .call(move |c| {
                    let transaction = c.transaction()?;
                    let now = date::now_seconds();
                    let done = enumerate::enumerate(
                        &transaction,
                        &steps,
                        &title_id,
                        &unplaceable_of,
                        now,
                    )?;
                    transaction.commit()?;
                    Ok(done)
                })
                .await?;
            marked += usize::from(done.marked);
            runs.extend(done.runs);
            for event in done.logged {
                self.inner.bus.publish(event);
            }
        }
        let logged = store
            .call(move |c| {
                let transaction = c.transaction()?;
                let logged = steps.note(&transaction, runs)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        Ok(Outcome::nothing_if(
            marked == 0,
            match marked {
                0 => "Nothing marked".to_owned(),
                1 => "1 title marked".to_owned(),
                n => format!("{n} titles marked"),
            },
        ))
    }
}
