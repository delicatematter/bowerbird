//! Automations at the steps of a Want: the stored copy of their Config items, what they read,
//! and when each last ran.

use std::collections::BTreeMap;

use bowerbird_automations::{
    AddSteps, Automation, AutomationEvent, ReleaseValues, Run, Sample, Step, Trigger, Webhook,
    WebhookRequest, held_words, release_like, shown,
};
use bowerbird_core::condition::{HeldFile, Known};
use bowerbird_core::id::{AutomationId, TitleId, WebhookId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::{Event, LoggedEvent, Title, WarningKind, date};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::want::{self, TitleRecord};
use crate::{cleanup, enumerate, warning};

/// Who an Event names when an Automation changed Tags.
pub const BY: &str = "automation";

/// When an Automation last ran, and what failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LastRun {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why its last webhook was not sent. It is tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_error: Option<String>,
}

impl LastRun {
    fn now(error: Option<String>) -> Self {
        Self {
            at: date::timestamp(date::now_seconds()),
            error,
            webhook_error: None,
        }
    }
}

/// Every Automation, the disabled too, in the order they run.
pub fn all(connection: &Connection) -> Result<Vec<(AutomationId, Automation)>, StoreError> {
    let mut statement = connection.prepare("SELECT id, body FROM automation ORDER BY id")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut automations = Vec::new();
    for row in rows {
        let (id, body) = row?;
        let automation: Automation = record::decode("automation", &id, &body)?;
        automations.push((AutomationId::new(id), automation));
    }
    // Stable, so those of one priority stay by id.
    automations.sort_by_key(|(_, one)| one.priority);
    Ok(automations)
}

/// Makes `automations`, as Config loaded them, the stored ones.
pub fn replace_all(
    connection: &mut Connection,
    automations: &BTreeMap<AutomationId, Automation>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute("DELETE FROM automation", [])?;
    for (id, automation) in automations {
        record::put(&transaction, "automation", "id", id.as_str(), automation)?;
    }
    drop_unaddressed(&transaction)?;
    Ok(transaction.commit()?)
}

/// Stores a saved one. What failed before the save is over.
pub fn write(
    connection: &Connection,
    id: &AutomationId,
    automation: &Automation,
) -> Result<(), StoreError> {
    record::put(connection, "automation", "id", id.as_str(), automation)?;
    drop_unaddressed(connection)?;
    connection.execute(
        "UPDATE automation_run SET body = json_remove(body, '$.error', '$.webhook_error') WHERE id = ?1",
        [id.as_str()],
    )?;
    forgive(connection, id)
}

/// Closes both its Warnings.
fn forgive(connection: &Connection, id: &AutomationId) -> Result<(), StoreError> {
    for kind in [WarningKind::AutomationFailed, WarningKind::WebhookFailed] {
        warning::automation_fixed(connection, kind, id)?;
    }
    Ok(())
}

pub fn delete(connection: &Connection, id: &AutomationId) -> Result<(), StoreError> {
    record::delete(connection, "automation", "id", id.as_str())?;
    record::delete(connection, "automation_run", "id", id.as_str())?;
    drop_unaddressed(connection)?;
    forgive(connection, id)
}

/// What `trigger` runs now.
fn step(connection: &Connection, trigger: Trigger) -> Result<Step, StoreError> {
    Ok(Step::new(all(connection)?, trigger))
}

/// What an add runs.
pub fn add_steps(connection: &Connection) -> Result<AddSteps, StoreError> {
    Ok(AddSteps::new(all(connection)?))
}

pub fn last_runs(connection: &Connection) -> Result<BTreeMap<AutomationId, LastRun>, StoreError> {
    let mut statement = connection.prepare("SELECT id, body FROM automation_run")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut runs = BTreeMap::new();
    for row in rows {
        let (id, body) = row?;
        let run = record::decode("automation_run", &id, &body)?;
        runs.insert(AutomationId::new(id), run);
    }
    Ok(runs)
}

/// A webhook as it waits. Its address and the Automation's own headers are read as it is sent.
#[derive(Debug, Serialize, Deserialize)]
struct WaitingWebhook {
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// The JSON to send, to the byte.
    content: String,
}

/// A webhook to send now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueWebhook {
    pub id: WebhookId,
    pub automation_id: AutomationId,
    pub to: Webhook,
    /// Those the script set.
    pub headers: BTreeMap<String, String>,
    pub content: String,
}

/// Forgets the webhooks nobody sends any more: their Automation went, is off, or has no URL.
fn drop_unaddressed(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM webhook WHERE automation_id NOT IN
         (SELECT id FROM automation WHERE json_extract(body, '$.webhook') IS NOT NULL
          AND json_extract(body, '$.enabled'))",
        [],
    )?;
    Ok(())
}

fn keep_webhook(
    connection: &Connection,
    automation_id: &AutomationId,
    request: &WebhookRequest,
) -> Result<(), StoreError> {
    let waiting = WaitingWebhook {
        headers: request.headers.clone(),
        content: serde_json::to_string(&request.body)?,
    };
    connection.execute(
        "INSERT INTO webhook (id, automation_id, body) VALUES (?1, ?2, ?3)",
        (
            &request.body.id,
            automation_id.as_str(),
            serde_json::to_string(&waiting)?,
        ),
    )?;
    Ok(())
}

/// A webhook with no Task yet.
pub struct NewWebhook {
    pub id: WebhookId,
    pub automation_id: AutomationId,
    pub automation_name: String,
}

/// The webhooks with no Task yet, oldest first, marked as having one: the caller queues it in
/// the same transaction.
pub fn queue_webhooks(connection: &Connection) -> Result<Vec<NewWebhook>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT webhook.id, automation_id, json_extract(automation.body, '$.name')
         FROM webhook JOIN automation ON automation.id = automation_id
         WHERE queued = 0 ORDER BY webhook.id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(NewWebhook {
            id: row.get(0)?,
            automation_id: AutomationId::new(row.get::<_, String>(1)?),
            automation_name: row.get(2)?,
        })
    })?;
    let new = rows.collect::<Result<Vec<_>, _>>()?;
    if !new.is_empty() {
        connection.execute("UPDATE webhook SET queued = 1 WHERE queued = 0", [])?;
    }
    Ok(new)
}

/// None once it was sent, or nobody has it any more.
pub fn webhook(connection: &Connection, id: &WebhookId) -> Result<Option<DueWebhook>, StoreError> {
    let row = connection
        .query_row(
            "SELECT automation_id, webhook.body, automation.body
             FROM webhook JOIN automation ON automation.id = automation_id WHERE webhook.id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((automation_id, waiting, automation)) = row else {
        return Ok(None);
    };
    let waiting: WaitingWebhook = record::decode("webhook", id.as_str(), &waiting)?;
    let automation: Automation = record::decode("automation", &automation_id, &automation)?;
    Ok(automation.webhook.map(|to| DueWebhook {
        id: id.clone(),
        automation_id: AutomationId::new(automation_id),
        to,
        headers: waiting.headers,
        content: waiting.content,
    }))
}

fn name(connection: &Connection, id: &AutomationId) -> Result<Option<String>, StoreError> {
    let automation: Option<Automation> = record::get(connection, "automation", "id", id.as_str())?;
    Ok(automation.map(|automation| automation.name))
}

pub fn drop_webhook(connection: &Connection, id: &WebhookId) -> Result<bool, StoreError> {
    record::delete(connection, "webhook", "id", id.as_str())
}

/// It was sent, which closes the Automation's `webhook_failed`, or `error` says why not, which
/// raises it. Publish the Events after commit.
pub fn webhook_tried(
    connection: &mut Connection,
    tried: &DueWebhook,
    error: Option<&str>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let transaction = connection.transaction()?;
    // Not once the Automation was deleted meanwhile.
    if webhook(&transaction, &tried.id)?.is_none() {
        return Ok(Vec::new());
    }
    if error.is_none() {
        drop_webhook(&transaction, &tried.id)?;
    }
    let id = &tried.automation_id;
    let last = last_runs(&transaction)?.remove(id);
    let last = LastRun {
        webhook_error: error.map(str::to_owned),
        ..last.unwrap_or_else(|| LastRun::now(None))
    };
    record::put(&transaction, "automation_run", "id", id.as_str(), &last)?;
    let logged = match error {
        None => warning::automation_fixed(&transaction, WarningKind::WebhookFailed, id)?,
        Some(error) => {
            let name = name(&transaction, id)?.unwrap_or_default();
            let kind = WarningKind::WebhookFailed;
            warning::automation_failed(&transaction, kind, id, &name, error)?
        }
    };
    transaction.commit()?;
    Ok(logged.into_iter().collect())
}

/// Notes that each ran, keeps the webhooks they asked for, and raises a Warning for each that
/// failed. Of one that ran for many Titles the first failure counts. A failure stands, as its
/// Warning does, until a save.
pub(crate) fn note_runs(
    connection: &Connection,
    runs: Vec<Run>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut each = BTreeMap::<AutomationId, Run>::new();
    for run in runs {
        if let Some(request) = &run.webhook {
            keep_webhook(connection, &run.id, request)?;
        }
        match each.get_mut(&run.id) {
            Some(first) => first.error = first.error.take().or(run.error),
            None => {
                each.insert(run.id.clone(), run);
            }
        }
    }
    if each.is_empty() {
        return Ok(Vec::new());
    }
    let mut before = last_runs(connection)?;
    let mut logged = Vec::new();
    for (id, run) in each {
        let error = run.error.map(|error| error.to_string());
        let (failed, webhook_error) =
            (before.remove(&id)).map_or((None, None), |last| (last.error, last.webhook_error));
        let last = LastRun {
            webhook_error,
            ..LastRun::now(error.clone().or(failed))
        };
        record::put(connection, "automation_run", "id", id.as_str(), &last)?;
        if let Some(error) = error {
            let kind = WarningKind::AutomationFailed;
            logged.extend(warning::automation_failed(
                connection, kind, &id, &run.name, &error,
            )?);
        }
    }
    Ok(logged)
}

/// The Title's files in the Library, for a script to read.
pub(crate) fn files(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<HeldFile>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT media_file.path, json_extract(media_file.body, '$.bytes')
         FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE part.title_id = ?1
           AND json_extract(media_file.body, '$.replaced_by') IS NULL
           AND json_extract(media_file.body, '$.gone_at') IS NULL
         ORDER BY media_file.path",
    )?;
    let rows = statement.query_map([title_id.as_str()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    rows.map(|row| {
        let (path, bytes) = row?;
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        Ok(HeldFile::new(name, u64::try_from(bytes).unwrap_or(0)))
    })
    .collect()
}

/// The Title as a test event of `trigger`; at `season.enumerated` one for each of its seasons, so
/// none for a film.
pub fn samples_of(
    connection: &Connection,
    trigger: Trigger,
    title_id: &TitleId,
) -> Result<Vec<Sample>, StoreError> {
    let mut title = want::read_title(connection, title_id)?;
    if trigger == Trigger::TitleRequested {
        // An add has only the Tags picked for it.
        title.tags.retain(|_, origin| origin.is_by_hand());
    }
    if trigger.is_enumerated() {
        let events = enumerate::events(connection, trigger, &title, date::now_seconds())?;
        return (events.into_iter())
            .map(|(season, event)| {
                Ok(Sample {
                    kind: title.kind,
                    detail: held_words(&event),
                    event,
                    name: title.name.clone(),
                    year: title.year,
                    tags: title.tags.clone(),
                    can_mark: cleanup::can_mark(connection, title_id, season)?,
                })
            })
            .collect();
    }
    let files = files(connection, title_id)?;
    let (release, detail) = match release_like(trigger, title.kind, &title.name, title.year) {
        Some((release, detail)) => (Some(release), format!("From your Library, {detail}")),
        None => (None, "From your Library".to_owned()),
    };
    Ok(vec![Sample {
        kind: title.kind,
        event: event_of(trigger, &title, files, release),
        name: title.name,
        year: title.year,
        detail,
        tags: title.tags,
        can_mark: false,
    }])
}

/// A Title just asked for as its match will leave it, for what is judged at the add. Nothing is
/// stored and no webhook is kept: `title.metadata_refreshed` fires at the match.
pub(crate) fn foreseen(
    connection: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
) -> Result<Title, StoreError> {
    let mut title = want::read_title(connection, title_id)?;
    want::fill_in(&mut title, metadata);
    let step = step(connection, Trigger::TitleMetadataRefreshed)?;
    run(connection, &step, &mut title, None)?;
    Ok(title.title())
}

pub(crate) fn event_of(
    trigger: Trigger,
    title: &TitleRecord,
    files: Vec<HeldFile>,
    release: Option<ReleaseValues>,
) -> AutomationEvent {
    let known = title.known().unwrap_or(Known {
        kind: title.kind,
        year: title.year,
        status: None,
        lists: Some(&title.lists),
        facts: None,
        seasons: &[],
    });
    let mut values = known.values(&title.name, shown(&title.tags));
    values.files = files;
    AutomationEvent::new(trigger, values, release)
}

/// Runs the Automations of `trigger` for a Title, in the transaction of the step it tells of, once
/// that is written, and logs the Tags that changed. A Tag this changes fires nothing again. Publish
/// the Events after commit. `title.metadata_refreshed` has [`refreshed`].
pub fn fire(
    connection: &Connection,
    trigger: Trigger,
    title_id: &TitleId,
    release: Option<ReleaseValues>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let step = step(connection, trigger)?;
    if step.is_empty() {
        return Ok(Vec::new());
    }
    let mut title = want::read_title(connection, title_id)?;
    let before = title.title();
    let runs = run(connection, &step, &mut title, release)?;
    let after = title.title();
    let change = want::tags_changed(&before, &after);
    let mut logged = Vec::new();
    if !change.is_empty() {
        want::write_title(connection, &title)?;
        if title.removed_at.is_none() {
            let event = Event::TitleTagsUpdated {
                by: Some(BY.to_owned()),
                title: after,
                change: change.join(" · "),
            };
            logged.push(event_log::append(connection, &event)?);
        }
    }
    logged.extend(note_runs(connection, runs)?);
    Ok(logged)
}

/// Fires `title.metadata_refreshed` for a Title about to be written with its new details. Its Tags
/// change on `title`, and the caller logs them.
pub(crate) fn refreshed(
    connection: &Connection,
    title: &mut TitleRecord,
) -> Result<(), StoreError> {
    let step = step(connection, Trigger::TitleMetadataRefreshed)?;
    let runs = run(connection, &step, title, None)?;
    // Its Warning is in the log; a page reads it at its next load.
    note_runs(connection, runs)?;
    Ok(())
}

fn run(
    connection: &Connection,
    step: &Step,
    title: &mut TitleRecord,
    release: Option<ReleaseValues>,
) -> Result<Vec<Run>, StoreError> {
    if step.is_empty() {
        return Ok(Vec::new());
    }
    let files = files(connection, &title.id)?;
    let event = event_of(step.trigger(), title, files, release);
    Ok(step.run(event, &mut title.tags))
}
