//! `webhook.send`: the Task that sends one webhook an Automation asked for.

use std::collections::HashSet;
use std::future::Future;

use bowerbird_core::TokenScope;
use bowerbird_core::id::{AutomationId, TaskId, WebhookId};
use bowerbird_core::store::StoreError;
use bowerbird_wants::automation::{self, DueWebhook, UnsentWebhook};
use futures::future::BoxFuture;
use rusqlite::Connection;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::engine::Engine;
use crate::pacing;
use crate::task::{self, Failures, Kinds, OWN, TaskChange, TaskRecord};
use crate::task_handlers::{TaskHandler, read, tagged};

pub(crate) const WEBHOOK_SEND: &str = "webhook.send";

/// How many are sent together, so one slow receiver does not hold up the rest.
const TOGETHER: usize = 8;

pub(crate) struct WebhookSend;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WebhookSendChange {
    #[allow(dead_code, reason = "wake_put_off reads it")]
    automation_id: AutomationId,
    /// As it was when this was queued: the task outlives its automation.
    #[allow(dead_code, reason = "names the task in a list")]
    automation_name: String,
    webhook_id: WebhookId,
}

impl TaskHandler for WebhookSend {
    fn kind(&self) -> &'static str {
        WEBHOOK_SEND
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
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

/// The name of a `webhook.send`'s Automation.
pub(crate) fn automation_name(change: &TaskChange) -> Option<&str> {
    change.fields.get("automation_name").and_then(Value::as_str)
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

/// Cancels the queued Tasks whose webhook is dropped, as when its Automation is turned off. Run
/// in the transaction that drops them.
pub fn cancel_dropped(connection: &Connection) -> Result<(), StoreError> {
    let mut statement = connection.prepare(
        "SELECT id FROM task WHERE json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.change.kind') = ?1
             AND json_extract(body, '$.change.webhook_id') NOT IN (SELECT id FROM webhook)",
    )?;
    let ids = statement.query_map([WEBHOOK_SEND], |row| row.get(0))?;
    for id in ids.collect::<Result<Vec<TaskId>, _>>()? {
        task::cancel_open(connection, &id)?;
    }
    Ok(())
}

fn send_task(unsent: &UnsentWebhook) -> TaskRecord {
    let fields = [
        ("automation_id", unsent.automation_id.as_str()),
        ("automation_name", unsent.automation_name.as_str()),
        ("webhook_id", unsent.id.as_str()),
    ];
    let change = TaskChange {
        kind: WEBHOOK_SEND.into(),
        title_id: None,
        fields: Map::from_iter(fields.map(|(name, value)| (name.to_owned(), value.into()))),
    };
    TaskRecord::new(change, OWN)
}

/// Gives each webhook its Task, if it has none.
fn queue(connection: &mut Connection, kinds: &Kinds) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut unsent = automation::unsent_webhooks(&transaction)?;
    if unsent.is_empty() {
        return Ok(());
    }
    let queued: HashSet<WebhookId> = task::open_tasks(&transaction, kinds, WEBHOOK_SEND)?
        .iter()
        .filter_map(|task| read::<WebhookSendChange>(&task.change).ok())
        .map(|sending| sending.webhook_id)
        .collect();
    unsent.retain(|webhook| !queued.contains(&webhook.id));
    let tasks: Vec<_> = unsent.iter().map(send_task).collect();
    task::queue_in(&transaction, kinds, &tasks)?;
    Ok(transaction.commit()?)
}

impl Engine {
    async fn queue_webhooks(&self) -> Result<(), StoreError> {
        let kinds = self.kinds();
        (self.inner.store)
            .call_kept(&self.inner.webhooks_queued, (), move |c| queue(c, &kinds))
            .await?;
        Ok(())
    }

    /// Queues a Task for each webhook asked for since, and takes those due that may be sent beside
    /// `sending`, which the worker still sends. Each runs with `send` once it is awaited.
    pub async fn send_webhooks_at<S, F>(
        &self,
        now: i64,
        sending: Vec<TaskId>,
        send: S,
    ) -> Result<Vec<(TaskId, impl Future<Output = Result<(), StoreError>>)>, StoreError>
    where
        S: Fn(DueWebhook) -> F + Clone,
        F: Future<Output = Result<(), String>>,
    {
        self.queue_webhooks().await?;
        let kinds = self.kinds();
        let due = (self.inner.store)
            .call(move |c| {
                task::take_apart(c, &kinds, false, &[WEBHOOK_SEND], &sending, TOGETHER, now)
            })
            .await?;
        if !due.is_empty() {
            self.tasks_changed();
        }
        let sent = due.into_iter().map(|task| {
            let (id, send) = (task.id.clone(), send.clone());
            let ended = async move {
                let ended = self.send_webhook(task, now, send).await;
                self.tasks_changed();
                ended
            };
            (id, ended)
        });
        Ok(sent.collect())
    }

    /// Not taken, it is queued again, and waits as a look-up that failed does. Taken, those of its
    /// Automation that wait are due at once: the receiver is back.
    async fn send_webhook<F>(
        &self,
        task: TaskRecord,
        now: i64,
        send: impl Fn(DueWebhook) -> F,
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
        // Dropped since it was taken.
        let Some(webhook) = webhook else {
            return (store.call(move |c| task::cancel_open(c, &task.id))).await;
        };
        let error = send(webhook.clone()).await.err();
        if let Some(error) = &error {
            tracing::warn!(automation = %webhook.automation_id, "{error}");
        }
        let (id, said) = (webhook.id.clone(), error.clone());
        let logged = store
            .call(move |c| automation::webhook_tried(c, &webhook, said.as_deref()))
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        let Some(error) = error else {
            return store
                .call(move |c| {
                    task::wake_put_off(c, &task.id)?;
                    task::end(c, &task.id, Ok(None)).map(drop)
                })
                .await;
        };
        let failures = Failures {
            faults: task.failures.faults.saturating_add(1),
            ..task.failures
        };
        let until = now.saturating_add(pacing::fault_wait(failures.faults));
        (store.call(move |c| {
            // Dropped while it was sent.
            if automation::webhook(c, &id)?.is_none() {
                return task::cancel_open(c, &task.id);
            }
            task::put_off(c, &task.id, until, Some(error), failures)
        }))
        .await
    }
}
