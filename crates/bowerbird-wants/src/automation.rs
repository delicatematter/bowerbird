//! Automations at the steps of a Want: what they read, and when each last ran.

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_automations::{
    AddSteps, Automation, AutomationEvent, ReleaseValues, Run, Sample, Step, Trigger, Webhook,
    WebhookRequest, held_words, release_like, shown, too_long,
};
use bowerbird_core::condition::{HeldFile, Known};
use bowerbird_core::id::{AutomationId, TitleId, WebhookId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::store::{Store, StoreError, event_log, record};
use bowerbird_core::{
    ConfigKind as _, Event, KindReceiver, LoggedEvent, Tag, Title, WarningKind, WebhookSave,
    WebhookSaveChange, date,
};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::want::{self, TitleRecord};
use crate::{cleanup, enumerate, warning};

/// Who an Event names when an Automation changed Tags.
pub const BY: &str = "automation";

/// Who changes a Want.
#[derive(Debug, Clone, Copy)]
pub enum By<'a> {
    /// As [`Caller`](bowerbird_core::Caller) displays.
    Caller(&'a str),
    /// By its name.
    Automation(&'a str),
}

impl<'a> From<&'a str> for By<'a> {
    fn from(caller: &'a str) -> Self {
        Self::Caller(caller)
    }
}

impl By<'_> {
    /// An Event's `by`.
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Caller(id) => id,
            Self::Automation(_) => BY,
        }
    }

    /// An Event's `automation`.
    pub(crate) fn automation(&self) -> Option<String> {
        match self {
            Self::Caller(_) => None,
            Self::Automation(name) => Some((*name).to_owned()),
        }
    }
}

/// When an automation last ran, and what its open warnings say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LastRun {
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why its last webhook was not sent. It is tried again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webhook_error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RunRecord {
    at: String,
}

/// Gives the steps the Automations in force.
pub fn read_from(store: &Store, automations: KindReceiver<Automation>) {
    let source = move || serde_json::to_string(&**automations.borrow());
    store.set_config(Automation::KEY, Arc::new(source));
}

/// By id, the disabled too.
fn in_force(connection: &Connection) -> Result<BTreeMap<AutomationId, Automation>, StoreError> {
    let json: Option<String> =
        connection.query_row("SELECT config(?1)", [Automation::KEY], |row| row.get(0))?;
    Ok(json.map_or_else(|| Ok(BTreeMap::new()), |json| serde_json::from_str(&json))?)
}

/// Every Automation, the disabled too, in the order they run.
pub fn all(connection: &Connection) -> Result<Vec<(AutomationId, Automation)>, StoreError> {
    let mut automations: Vec<_> = in_force(connection)?.into_iter().collect();
    // Stable, so those of one priority stay by id.
    automations.sort_by_key(|(_, one)| one.priority);
    Ok(automations)
}

/// Forgets the webhooks nobody sends any more, as after an edit by hand before a start.
pub fn started(connection: &Connection) -> Result<(), StoreError> {
    drop_unaddressed(connection, &in_force(connection)?).map(drop)
}

/// A save of `automation`, in its transaction. What failed before it is over.
pub fn saved(
    connection: &Connection,
    id: &AutomationId,
    automation: &Automation,
) -> Result<(), StoreError> {
    let change = match (automation.enabled, &automation.webhook) {
        (false, _) => WebhookSaveChange::TurnedOff,
        (true, None) => WebhookSaveChange::UrlRemoved,
        (true, Some(_)) => WebhookSaveChange::Saved,
    };
    forgive(connection, id, Some(automation), change)
}

/// A delete, in its transaction.
pub fn deleted(connection: &Connection, id: &AutomationId) -> Result<(), StoreError> {
    record::delete(connection, "automation_run", "id", id.as_str())?;
    forgive(connection, id, None, WebhookSaveChange::Deleted)
}

/// Drops the webhooks nobody sends once `id` is `now`, and closes both its Warnings.
fn forgive(
    connection: &Connection,
    id: &AutomationId,
    now: Option<&Automation>,
    change: WebhookSaveChange,
) -> Result<(), StoreError> {
    let mut automations = in_force(connection)?;
    automations.remove(id);
    automations.extend(now.map(|now| (id.clone(), now.clone())));
    let not_sent = drop_unaddressed(connection, &automations)?;
    let saved = Some(WebhookSave { change, not_sent });
    warning::automation_fixed(connection, WarningKind::AutomationFailed, id, None)?;
    warning::automation_fixed(connection, WarningKind::WebhookFailed, id, saved)?;
    Ok(())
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
        let run: RunRecord = record::decode("automation_run", &id, &body)?;
        let id = AutomationId::new(id);
        let name = name(connection, &id)?.unwrap_or_default();
        let error = |kind| warning::automation_error(connection, kind, &id, &name);
        let last = LastRun {
            at: run.at,
            error: error(WarningKind::AutomationFailed)?,
            webhook_error: error(WarningKind::WebhookFailed)?,
        };
        runs.insert(id, last);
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

/// Forgets the webhooks nobody sends any more: their Automation went, is off, or has no URL. How
/// many.
fn drop_unaddressed(
    connection: &Connection,
    automations: &BTreeMap<AutomationId, Automation>,
) -> Result<usize, StoreError> {
    let sending: Vec<&AutomationId> = (automations.iter())
        .filter(|(_, one)| one.enabled && one.webhook.is_some())
        .map(|(id, _)| id)
        .collect();
    Ok(connection.execute(
        "DELETE FROM webhook WHERE automation_id NOT IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&sending)?],
    )?)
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

/// A webhook not sent yet.
pub struct UnsentWebhook {
    pub id: WebhookId,
    pub automation_id: AutomationId,
    pub automation_name: String,
}

/// Oldest first.
pub fn unsent_webhooks(connection: &Connection) -> Result<Vec<UnsentWebhook>, StoreError> {
    let automations = in_force(connection)?;
    let mut statement = connection.prepare("SELECT id, automation_id FROM webhook ORDER BY id")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get(0)?, AutomationId::new(row.get::<_, String>(1)?)))
    })?;
    let mut unsent = Vec::new();
    for row in rows {
        let (id, automation_id) = row?;
        if let Some(automation) = automations.get(&automation_id) {
            unsent.push(UnsentWebhook {
                id,
                automation_name: automation.name.clone(),
                automation_id,
            });
        }
    }
    Ok(unsent)
}

/// None once it was sent, or nobody has it any more.
pub fn webhook(connection: &Connection, id: &WebhookId) -> Result<Option<DueWebhook>, StoreError> {
    let row = connection
        .query_row(
            "SELECT automation_id, body FROM webhook WHERE id = ?1",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((automation_id, waiting)) = row else {
        return Ok(None);
    };
    let waiting: WaitingWebhook = record::decode("webhook", id.as_str(), &waiting)?;
    let automation_id = AutomationId::new(automation_id);
    let automation = in_force(connection)?.remove(&automation_id);
    Ok(automation.and_then(|one| one.webhook).map(|to| DueWebhook {
        id: id.clone(),
        automation_id,
        to,
        headers: waiting.headers,
        content: waiting.content,
    }))
}

fn name(connection: &Connection, id: &AutomationId) -> Result<Option<String>, StoreError> {
    Ok(in_force(connection)?.remove(id).map(|one| one.name))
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
    let logged = match error {
        None => warning::automation_fixed(&transaction, WarningKind::WebhookFailed, id, None)?,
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
    runs: &[Run],
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut each = BTreeMap::new();
    for run in runs {
        if let Some(request) = &run.webhook {
            keep_webhook(connection, &run.id, request)?;
        }
        let (_, error) = each.entry(&run.id).or_insert((&run.name, None));
        *error = error.or(run.error.as_ref());
    }
    let mut logged = Vec::new();
    for (id, (name, error)) in each {
        let at = date::timestamp(date::now_seconds());
        record::put(
            connection,
            "automation_run",
            "id",
            id.as_str(),
            &RunRecord { at },
        )?;
        if let Some(error) = error {
            let (kind, error) = (WarningKind::AutomationFailed, error.to_string());
            logged.extend(warning::automation_failed(
                connection, kind, id, name, &error,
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
        Some((release, detail)) => (Some(release), format!("From your library, {detail}")),
        None => (None, "From your library".to_owned()),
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
    let change = want::tags_changed(&before, &after, &too_long(&runs));
    let mut logged = Vec::new();
    if !change.is_empty() {
        want::write_title(connection, &title)?;
        if title.removed_at.is_none() {
            let event = tags_updated(&runs, &before, after, &change);
            logged.push(event_log::append(connection, &event)?);
        }
    }
    logged.extend(note_runs(connection, &runs)?);
    Ok(logged)
}

/// The Event of the Tags that `runs` changed, naming each Automation whose change is in it.
pub(crate) fn tags_updated(runs: &[Run], before: &Title, after: Title, change: &[String]) -> Event {
    let changed = |tag: &Tag| before.tags.contains(tag) != after.tags.contains(tag);
    let mut names: Vec<&str> = Vec::new();
    for run in runs {
        if run.changed_tags.iter().any(changed) && !names.contains(&run.name.as_str()) {
            names.push(&run.name);
        }
    }
    Event::TitleTagsUpdated {
        by: Some(BY.to_owned()),
        automation: Some(names.join(", ")),
        change: change.join(" · "),
        title: after,
    }
}

/// Fires `title.metadata_refreshed` for a Title about to be written with its new details. Its Tags
/// change on `title`, and the caller logs them from the runs it returns.
pub(crate) fn refreshed(
    connection: &Connection,
    title: &mut TitleRecord,
) -> Result<Vec<Run>, StoreError> {
    let step = step(connection, Trigger::TitleMetadataRefreshed)?;
    let runs = run(connection, &step, title, None)?;
    // Its Warning is in the log; a page reads it at its next load.
    note_runs(connection, &runs)?;
    Ok(runs)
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
