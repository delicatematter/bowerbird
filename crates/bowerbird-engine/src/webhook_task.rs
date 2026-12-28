//! `webhook.send`: the Task that sends one webhook an Automation asked for.

use std::future::Future;

use bowerbird_core::id::{AutomationId, WebhookId};
use bowerbird_core::store::StoreError;
use bowerbird_wants::automation::{self, DueWebhook};
use futures::future::BoxFuture;
use rusqlite::Connection;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::engine::Engine;
use crate::pacing;
use crate::task::{self, Failures, OWN, TaskChange, TaskRecord};
use crate::task_handlers::{TaskHandler, read, tagged};

pub(crate) const WEBHOOK_SEND: &str = "webhook.send";

/// How many are sent together, so one slow receiver does not hold up the rest.
const TOGETHER: u32 = 8;

pub(crate) struct WebhookSend;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WebhookSendChange {
    #[allow(dead_code, reason = "names the Task in a list")]
    automation_id: AutomationId,
    webhook_id: WebhookId,
}

impl TaskHandler for WebhookSend {
    fn kind(&self) -> &'static str {
        WEBHOOK_SEND
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<WebhookSendChange>(generator, self.kind())
    }

    fn bulk(&self) -> bool {
        true
    }

    /// Never called: [`Engine::send_webhooks_at`] runs each, beside the Task worker.
    fn run<'a>(
        &'a self,
        _: &'a Engine,
        _: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async { Err("runs apart".to_owned()) })
    }
}

/// The name of a `webhook.send`'s Automation, or its id once that is gone.
pub(crate) fn automation_name(
    connection: &Connection,
    change: &TaskChange,
) -> Result<Option<String>, StoreError> {
    let Some(id) = change.fields.get("automation_id").and_then(Value::as_str) else {
        return Ok(None);
    };
    let name = automation::name(connection, &AutomationId::new(id))?;
    Ok(Some(name.unwrap_or_else(|| id.to_owned())))
}

/// A canceled Task's webhook is never sent.
pub(crate) fn canceled(connection: &Connection, change: &TaskChange) -> Result<(), StoreError> {
    if change.kind == WEBHOOK_SEND
        && let Ok(sending) = read::<WebhookSendChange>(change)
    {
        automation::drop_webhook(connection, &sending.webhook_id)?;
    }
    Ok(())
}

fn send_task(webhook_id: &WebhookId, automation_id: &AutomationId) -> TaskRecord {
    let fields = [
        ("automation_id", automation_id.as_str()),
        ("webhook_id", webhook_id.as_str()),
    ];
    let change = TaskChange {
        kind: WEBHOOK_SEND.into(),
        title_id: None,
        fields: Map::from_iter(fields.map(|(name, id)| (name.to_owned(), id.into()))),
    };
    TaskRecord::new(change, OWN)
}

impl Engine {
    /// Queues a Task for each webhook asked for since, and runs those due with `send`; how many
    /// ran. The worker calls this once a second.
    pub async fn send_webhooks_at<F>(
        &self,
        now: i64,
        send: impl Fn(DueWebhook) -> F,
    ) -> Result<usize, StoreError>
    where
        F: Future<Output = Result<(), String>>,
    {
        let kinds = self.kinds();
        let due = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let tasks: Vec<_> = (automation::queue_webhooks(&transaction)?.iter())
                    .map(|(webhook_id, automation_id)| send_task(webhook_id, automation_id))
                    .collect();
                task::queue_in(&transaction, &kinds, &tasks)?;
                transaction.commit()?;
                task::take_apart(c, &kinds, false, &[WEBHOOK_SEND], TOGETHER, now)
            })
            .await?;
        let ran = due.len();
        if ran > 0 {
            self.tasks_changed();
        }
        let sent = (due.into_iter()).map(|task| self.send_webhook(task, now, &send));
        let ended = futures::future::join_all(sent).await;
        if ran > 0 {
            self.tasks_changed();
        }
        ended.into_iter().collect::<Result<(), _>>()?;
        Ok(ran)
    }

    /// Not taken, it is queued again, and waits as a look-up that failed does. Taken, those of its
    /// Automation that wait are due at once: the receiver is back.
    async fn send_webhook<F>(
        &self,
        task: TaskRecord,
        now: i64,
        send: &impl Fn(DueWebhook) -> F,
    ) -> Result<(), StoreError>
    where
        F: Future<Output = Result<(), String>>,
    {
        let store = &self.inner.store;
        let webhook = match read::<WebhookSendChange>(&task.change) {
            Ok(sending) => {
                (store.read(move |c| automation::webhook(c, &sending.webhook_id))).await?
            }
            Err(error) => {
                (store.call(move |c| task::end(c, &task.id, Err(error)))).await?;
                return Ok(());
            }
        };
        let mut error = None;
        let known = webhook.is_some();
        if let Some(webhook) = webhook {
            error = send(webhook.clone()).await.err();
            if let Some(error) = &error {
                tracing::warn!(automation = %webhook.automation_id, "{error}");
            }
            let said = error.clone();
            let logged = store
                .call(move |c| automation::webhook_tried(c, &webhook, said.as_deref()))
                .await?;
            for event in logged {
                self.inner.bus.publish(event);
            }
        }
        let Some(error) = error else {
            return store
                .call(move |c| {
                    if known {
                        task::wake_put_off(c, &task.id)?;
                    }
                    task::end(c, &task.id, Ok(None)).map(drop)
                })
                .await;
        };
        let failures = Failures {
            faults: task.failures.faults.saturating_add(1),
            ..task.failures
        };
        let until = now.saturating_add(pacing::fault_wait(failures.faults));
        (store.call(move |c| task::put_off(c, &task.id, until, Some(error), failures))).await
    }
}
