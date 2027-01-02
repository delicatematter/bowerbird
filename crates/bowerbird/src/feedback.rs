//! Reports about Bowerbird that agents send to the project's relay, and the list of those sent.

use std::sync::Arc;

use bowerbird_config::{Live, SettingsSection};
use bowerbird_core::id::FeedbackId;
use bowerbird_core::store::{Store, StoreError, Tables};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Kind, Limit, Nudge, Offset, Operation, OperationError, Page,
    Registry, RegistryError, ToolClass, date,
};
use bowerbird_http::FeedbackError;
use bowerbird_metadata::Relay;
use rusqlite::{Connection, OptionalExtension as _};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const TABLES: Tables = Tables {
    area: "feedback",
    sql: include_str!("feedback/tables.sql"),
};

/// Of each text. The relay checks the same (deploy/relay/worker/feedback.ts).
const MAX_CHARS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FeedbackSettings {
    /// Let agents send the project reports about Bowerbird.
    ///
    /// An agent is told to ask you before each one, and to leave out anything about you or your
    /// setup. Off, nothing is sent.
    pub enabled: bool,
}

impl Default for FeedbackSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl SettingsSection for FeedbackSettings {
    const KEY: &'static str = "feedback";
}

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    settings: Live<FeedbackSettings>,
    relay: Arc<Relay>,
) -> Result<Feedback, RegistryError> {
    let feedback = Feedback {
        store: store.clone(),
        bus: bus.clone(),
        settings,
        relay,
        sending: Arc::default(),
    };
    registry
        .register(FeedbackAdd(feedback.clone()))?
        .register(FeedbackList(store.clone()))?;
    Ok(feedback)
}

#[derive(Clone)]
pub struct Feedback {
    store: Store,
    bus: EventBus,
    settings: Live<FeedbackSettings>,
    relay: Arc<Relay>,
    /// One report at a time, so one sent twice at once is sent once.
    sending: Arc<tokio::sync::Mutex<()>>,
}

impl Feedback {
    /// Whether a report would be sent.
    pub fn open(&self) -> bool {
        self.refused().is_none()
    }

    fn refused(&self) -> Option<OperationError> {
        let (message, hint) = if !self.settings.get().enabled {
            (
                "feedback is turned off here, so nothing was sent",
                "a person turns it on in Settings > Metadata",
            )
        } else if !self.relay.is_the_projects() {
            (
                "feedback goes only to the project's relay, which this Bowerbird does not use, so \
                 nothing was sent",
                "nothing to do: leave it",
            )
        } else {
            return None;
        };
        Some(OperationError::new(ErrorKind::Conflict, message).with_hint(hint))
    }

    /// Sends `report`; `None` when the relay has the same one already. It is kept before it goes, so
    /// one whose answer never comes is listed, and goes again under the id the relay stores it once by.
    async fn send(&self, report: Report) -> Result<Option<FeedbackId>, OperationError> {
        if let Some(refused) = self.refused() {
            return Err(refused);
        }
        let _one = self.sending.lock().await;
        let sought = json(&report)?;
        let known = self.store.read(move |c| kept(c, &sought)).await?;
        let retried = known.is_some();
        let id = match known {
            Some((_, false)) => return Ok(None),
            Some((id, true)) => id,
            None => {
                let id = FeedbackId::generate();
                let row = id.clone();
                let sent = SentFeedback {
                    sent_at: date::now_seconds(),
                    unconfirmed: true,
                    report: report.clone(),
                };
                self.store.call(move |c| keep(c, &row, &sent)).await?;
                id
            }
        };
        let numbered = json(&Numbered { id: &id, report })?;
        let outcome = self.relay.send_feedback(numbered).await;
        let row = id.clone();
        match &outcome {
            Ok(()) => self.store.call(move |c| confirm(c, &row)).await?,
            Err(FeedbackError::Refused(_)) => self.store.call(move |c| drop_row(c, &row)).await?,
            // An earlier try of it went out, and may be stored.
            Err(FeedbackError::NotSent(_)) if !retried => {
                self.store.call(move |c| drop_row(c, &row)).await?;
            }
            Err(FeedbackError::NotSent(_) | FeedbackError::Unanswered(_)) => {}
        }
        self.bus.nudge(Nudge::Feedback);
        match outcome {
            Ok(()) => Ok(Some(id)),
            Err(
                FeedbackError::NotSent(error)
                | FeedbackError::Refused(error)
                | FeedbackError::Unanswered(error),
            ) => Err(error),
        }
    }
}

fn json(value: &impl Serialize) -> Result<String, OperationError> {
    serde_json::to_string(value)
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
}

/// What an agent reports. Every field may be left out, but not all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    /// The feature, page or tool it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub happened: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
}

impl Report {
    /// The characters of its texts together.
    fn chars(&self) -> usize {
        [
            &self.about,
            &self.doing,
            &self.happened,
            &self.expected,
            &self.feedback,
        ]
        .into_iter()
        .flatten()
        .map(|text| text.chars().count())
        .sum()
    }
}

/// A report as the relay gets it.
#[derive(Serialize)]
struct Numbered<'a> {
    id: &'a FeedbackId,
    #[serde(flatten)]
    report: Report,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SentFeedback {
    #[serde(with = "date::stored")]
    sent_at: i64,
    unconfirmed: bool,
    #[serde(flatten)]
    report: Report,
}

/// The kept row of the same report, and whether it is unconfirmed.
fn kept(connection: &Connection, report: &str) -> Result<Option<(FeedbackId, bool)>, StoreError> {
    let found = connection.query_row(
        "SELECT id, json_extract(body, '$.unconfirmed') FROM feedback
         WHERE json_remove(body, '$.sent_at', '$.unconfirmed') = json(?1) LIMIT 1",
        [report],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    Ok(found.optional()?)
}

fn keep(connection: &Connection, id: &FeedbackId, sent: &SentFeedback) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO feedback (id, body) VALUES (?1, ?2)",
        (id.as_str(), serde_json::to_string(sent)?),
    )?;
    Ok(())
}

fn confirm(connection: &Connection, id: &FeedbackId) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE feedback SET body = json_set(body, '$.unconfirmed', json('false')) WHERE id = ?1",
        [id.as_str()],
    )?;
    Ok(())
}

fn drop_row(connection: &Connection, id: &FeedbackId) -> Result<(), StoreError> {
    connection.execute("DELETE FROM feedback WHERE id = ?1", [id.as_str()])?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedbackAddInput {
    /// The feature or tool.
    #[serde(default)]
    pub about: Option<String>,
    /// Films or shows.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// What was being done.
    #[serde(default)]
    pub doing: Option<String>,
    /// What went wrong.
    #[serde(default)]
    pub happened: Option<String>,
    /// What should have happened.
    #[serde(default)]
    pub expected: Option<String>,
    /// Anything else.
    #[serde(default)]
    pub feedback: Option<String>,
}

impl FeedbackAddInput {
    fn report(self) -> Result<Report, OperationError> {
        let report = Report {
            about: text(self.about),
            kind: self.kind,
            doing: text(self.doing),
            happened: text(self.happened),
            expected: text(self.expected),
            feedback: text(self.feedback),
        };
        let length = report.chars();
        if length > MAX_CHARS {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("a report takes at most {MAX_CHARS} characters in all; this has {length}"),
            ));
        }
        if report == Report::default() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "the report is empty: fill in at least one field",
            ));
        }
        Ok(report)
    }
}

/// `value` without the space around it; `None` when nothing is left.
fn text(value: Option<String>) -> Option<String> {
    let value = value?.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedbackAddOutput {
    /// Null when the same report was sent before: it is not sent again.
    pub change: Option<FeedbackAdded>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedbackAdded {
    pub feedback_id: FeedbackId,
}

pub struct FeedbackAdd(Feedback);

impl Operation for FeedbackAdd {
    const NAME: &'static str = "feedback_add";
    const DESCRIPTION: &'static str = "Tells Bowerbird's makers what misled you, is missing or \
        makes your user unhappy. At most 1,000 characters.\n\
        Write no personal data and nothing about the user, where they are or their setup: no \
        names, addresses, accounts, file paths, server or tracker names, and no quotes from \
        them.\n\
        Make up film and show titles, unless the problem needs the real one.\n\
        First show your user the exact text and ask for permission. Send only after a yes. \
        After a no, do not ask again about it.";
    const CLASS: ToolClass = ToolClass::Settings;
    const OPEN_WORLD: bool = true;
    type Input = FeedbackAddInput;
    type Output = FeedbackAddOutput;

    async fn call(
        &self,
        _: CallContext,
        input: FeedbackAddInput,
    ) -> Result<FeedbackAddOutput, OperationError> {
        let sent = self.0.send(input.report()?).await?;
        Ok(FeedbackAddOutput {
            change: sent.map(|feedback_id| FeedbackAdded { feedback_id }),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedbackListInput {
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

/// One report, as it was sent.
#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedbackSent {
    pub id: FeedbackId,
    /// RFC 3339, UTC.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub sent_at: String,
    /// No answer said whether the relay stored it. The same report sent again settles it.
    pub unconfirmed: bool,
    #[serde(flatten)]
    pub report: Report,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedbackListOutput {
    /// The newest first.
    #[serde(flatten)]
    pub page: Page<FeedbackSent>,
}

pub struct FeedbackList(Store);

impl Operation for FeedbackList {
    const NAME: &'static str = "feedback_list";
    const DESCRIPTION: &'static str = "Reports sent from here.";
    const READ_ONLY: bool = true;
    type Input = FeedbackListInput;
    type Output = FeedbackListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: FeedbackListInput,
    ) -> Result<FeedbackListOutput, OperationError> {
        Ok(self.0.read(move |c| list(c, &input)).await?)
    }
}

fn list(
    connection: &Connection,
    input: &FeedbackListInput,
) -> Result<FeedbackListOutput, StoreError> {
    let total = connection.query_row("SELECT count(*) FROM feedback", [], |row| row.get(0))?;
    // Ids are made in time order.
    let mut statement =
        connection.prepare("SELECT id, body FROM feedback ORDER BY id DESC LIMIT ?1 OFFSET ?2")?;
    let rows = statement.query_map((input.limit.get(), input.offset.get()), |row| {
        Ok((row.get::<_, FeedbackId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, body) = row?;
        let sent: SentFeedback = serde_json::from_str(&body)?;
        items.push(FeedbackSent {
            id,
            sent_at: date::timestamp(sent.sent_at),
            unconfirmed: sent.unconfirmed,
            report: sent.report,
        });
    }
    Ok(FeedbackListOutput {
        page: Page::new(items, total, input.offset),
    })
}
