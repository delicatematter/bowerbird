//! Automations at the steps of a Want: the stored copy of their Config items, what they read,
//! and when each last ran.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_automations::{
    Automation, AutomationEvent, ReleaseValues, Run, Sample, Step, Trigger, Webhook,
    WebhookRequest, release_like, shown,
};
use bowerbird_core::condition::{HeldFile, Known};
use bowerbird_core::id::{AutomationId, TitleId, WebhookId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::{Event, LoggedEvent, Tag, TagOrigin, Title, WarningKind, date};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::want::{self, TitleRecord};
use crate::warning;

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
pub fn step(connection: &Connection, trigger: Trigger) -> Result<Step, StoreError> {
    Ok(Step::new(all(connection)?, trigger))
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

/// The webhooks with no Task yet, oldest first, marked as having one: the caller queues it in
/// the same transaction.
pub fn queue_webhooks(
    connection: &Connection,
) -> Result<Vec<(WebhookId, AutomationId)>, StoreError> {
    let mut statement =
        connection.prepare("SELECT id, automation_id FROM webhook WHERE queued = 0 ORDER BY id")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get(0)?, AutomationId::new(row.get::<_, String>(1)?)))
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

pub fn name(connection: &Connection, id: &AutomationId) -> Result<Option<String>, StoreError> {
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

/// The Title as an Automation on `trigger` reads it.
pub fn event(
    connection: &Connection,
    trigger: Trigger,
    title_id: &TitleId,
    release: Option<ReleaseValues>,
) -> Result<AutomationEvent, StoreError> {
    let title = want::read_title(connection, title_id)?;
    let files = files(connection, title_id)?;
    let known = title.known();
    Ok(event_of(trigger, &title, known.as_ref(), files, release))
}

/// The Title as a test event of `trigger`.
pub fn sample(
    connection: &Connection,
    trigger: Trigger,
    title_id: &TitleId,
) -> Result<Sample, StoreError> {
    let title = want::read_title(connection, title_id)?;
    let (release, detail) = match release_like(trigger, title.kind, &title.name, title.year) {
        Some((release, detail)) => (Some(release), format!("From your Library, {detail}")),
        None => (None, "From your Library".to_owned()),
    };
    Ok(Sample {
        kind: title.kind,
        event: event(connection, trigger, title_id, release)?,
        name: title.name,
        year: title.year,
        detail,
        tags: title.tags,
    })
}

/// A Title just asked for as its match will leave it, for what is judged at the add. Nothing is
/// stored and no webhook is kept: `title.changed` fires at the match.
pub(crate) fn foreseen(
    connection: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
) -> Result<Title, StoreError> {
    let mut title = want::read_title(connection, title_id)?;
    let lists = title.lists.clone();
    let seasons = want::season_years(metadata);
    let known = Known {
        lists: Some(&lists),
        seasons: &seasons,
        ..Known::from(metadata)
    };
    let step = step(connection, Trigger::TitleChanged)?;
    change(connection, &step, &mut title, &known)?;
    Ok(title.title())
}

fn event_of(
    trigger: Trigger,
    title: &TitleRecord,
    known: Option<&Known<'_>>,
    files: Vec<HeldFile>,
    release: Option<ReleaseValues>,
) -> AutomationEvent {
    let unasked = Known {
        kind: title.kind,
        year: title.year,
        status: None,
        lists: Some(&title.lists),
        facts: None,
        seasons: &[],
    };
    let known = known.unwrap_or(&unasked);
    let mut values = known.values(&title.name, shown(&read_at(trigger, title)));
    values.files = files;
    AutomationEvent::new(trigger, values, release)
}

/// The Tags the first Automation on `trigger` reads.
fn read_at(trigger: Trigger, title: &TitleRecord) -> BTreeMap<Tag, TagOrigin> {
    let mut tags = title.tags.clone();
    if trigger == Trigger::TitleRequested {
        // Those picked for it.
        tags.retain(|_, origin| *origin == TagOrigin::Added);
    }
    tags
}

/// Runs the Automations of `trigger` for a Title, in the transaction of the step it tells of, once
/// that is written. Publish the Events after commit. `title.changed` has [`title_changed`].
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
    let title = want::read_title(connection, title_id)?;
    let files = files(connection, title_id)?;
    let event = event_of(trigger, &title, title.known().as_ref(), files, release);
    // No action of these triggers changes a Tag.
    let mut tags = read_at(trigger, &title);
    note_runs(connection, step.run(event, &mut tags))
}

/// Fires `title.changed` for a Title about to be written: its Tags are changed on `title`.
/// `known` is what is known of it now. A Tag this changes fires nothing again.
pub(crate) fn title_changed(
    connection: &Connection,
    title: &mut TitleRecord,
    known: &Known<'_>,
) -> Result<(), StoreError> {
    let step = step(connection, Trigger::TitleChanged)?;
    let runs = change(connection, &step, title, known)?;
    // Its Warning is in the log; a page reads it at its next load.
    note_runs(connection, runs)?;
    Ok(())
}

fn change(
    connection: &Connection,
    step: &Step,
    title: &mut TitleRecord,
    known: &Known<'_>,
) -> Result<Vec<Run>, StoreError> {
    if step.is_empty() {
        return Ok(Vec::new());
    }
    let files = files(connection, &title.id)?;
    let event = event_of(Trigger::TitleChanged, title, Some(known), files, None);
    Ok(step.run(event, &mut title.tags))
}

/// Fires `title.changed` for each Title that got a file, from its stored facts, and logs the Tags
/// that changed. One never matched waits for its match.
pub fn titles_changed<'a>(
    connection: &Connection,
    title_ids: impl IntoIterator<Item = &'a TitleId>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let title_ids = BTreeSet::from_iter(title_ids);
    if title_ids.is_empty() {
        return Ok(Vec::new());
    }
    let step = step(connection, Trigger::TitleChanged)?;
    let (mut logged, mut ran) = (Vec::new(), Vec::new());
    for title_id in title_ids {
        let before = want::read_title(connection, title_id)?;
        let Some(known) = before.known() else {
            continue;
        };
        let mut after = before.clone();
        ran.extend(change(connection, &step, &mut after, &known)?);
        if before == after {
            continue;
        }
        want::write_title(connection, &after)?;
        let change = want::tags_changed(&before.title(), &after.title());
        if before.removed_at.is_none() && !change.is_empty() {
            let event = Event::TitleTagsUpdated {
                by: Some(BY.to_owned()),
                title: after.title(),
                change: change.join(" · "),
            };
            logged.push(event_log::append(connection, &event)?);
        }
    }
    logged.extend(note_runs(connection, ran)?);
    Ok(logged)
}
