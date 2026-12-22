//! Fixtures: Recorded responses kept with an Adapter, each with what it should yield. A
//! built-in Adapter's come from the binary, read only; an added one's live in the store.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, LazyLock};

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{CallContext, ErrorKind, Operation, OperationError, date};
use bowerbird_http::key_runs;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::AdapterOrigin;
use crate::host_functions::FAILURES;
use crate::indexers::Indexers;
use crate::recent_responses::BLANKED_COOKIE;
use crate::recorded::{RecordedResponse, RequestFunction};
use crate::site_request::SiteResponse;

/// A fixture's name: its key under its Adapter, and a built-in one's file stem.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct FixtureName(String);

impl FixtureName {
    /// A list row shows it whole.
    pub const MAX_LENGTH: usize = 64;
    const PATTERN: &str = "^[a-z0-9][a-z0-9._-]{0,63}$";

    pub fn try_new(raw: impl Into<String>) -> Result<Self, String> {
        let raw = raw.into();
        if bowerbird_core::id::is_file_stem(&raw, Self::MAX_LENGTH) {
            Ok(Self(raw))
        } else {
            Err(format!(
                "a fixture's name is 1 to {} lowercase letters, digits, '.', '_' or '-', starting with a letter or digit",
                Self::MAX_LENGTH
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FixtureName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for FixtureName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for FixtureName {
    fn schema_name() -> Cow<'static, str> {
        "FixtureName".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "pattern": Self::PATTERN })
    }
}

/// Unset: no error, no failure thrown, and at most half a Listing page's Listings dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureExpect {
    /// The failure thrown, e.g. `signed_out` for a wrong-password page.
    Failure(String),
    /// A Listing page with at least this many Listings.
    AtLeast(u32),
}

/// A Recorded response kept with an Adapter, and what it should yield.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AdapterFixture {
    pub name: FixtureName,
    pub function: RequestFunction,
    pub response: SiteResponse,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect: Option<FixtureExpect>,
    /// RFC 3339, UTC. Absent for a built-in Adapter's fixture, which is read only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<CallerName>,
}

/// An `adapter_fixture` body.
#[derive(Serialize, Deserialize)]
struct FixtureRecord {
    adapter_id: AdapterId,
    name: FixtureName,
    function: RequestFunction,
    response: SiteResponse,
    expect: Option<FixtureExpect>,
    #[serde(with = "date::stored")]
    kept_at: i64,
    /// The Caller, as an Event names one.
    by: String,
}

/// Each built-in Adapter's fixtures.
macro_rules! built_in_fixtures {
    ($($(#[$cfg:meta])? $adapter:literal: [$($name:literal),* $(,)?]),* $(,)?) => {
        &[$($(#[$cfg])? (
            $adapter,
            &[$(($name, include_str!(concat!("../adapters/", $adapter, "/fixtures/", $name, ".json")))),*],
        )),*]
    };
}

/// Each built-in Adapter with its fixture files, `adapters/<adapter>/fixtures/<name>.json`.
type FixtureFiles = &'static [(&'static str, &'static [(&'static str, &'static str)])];

const BUILT_IN_FIXTURES: FixtureFiles = built_in_fixtures! {
    "tracker_one": ["call-limit", "feed", "feed-no-seeders", "reshaped", "wrong-key"],
    #[cfg(any(test, feature = "testing"))]
    "example-form": [
        "feed", "feed-empty", "feed-signed-out", "login-sent", "login-signed-in",
        "login-wrong-password", "search-dubbed", "search-show",
    ],
    #[cfg(any(test, feature = "testing"))]
    "example-key": ["feed", "last-page", "reshaped", "search-nothing", "wrong-key"],
    #[cfg(any(test, feature = "testing"))]
    "example-token": [
        "feed", "feed-signed-out", "login-captcha", "login-form", "login-redirect",
        "login-sent-back", "login-signed-in", "search-nothing",
    ],
    "tracker_three": [
        "feed-empty", "feed-no-seeders", "feed-signed-out", "login-not-signed-in", "login-sent",
        "login-signed-in", "login-wrong-password", "search-dubbed", "search-episode",
        "search-episode-none",
    ],
    "nexusphp": ["feed", "refused", "search-nothing", "wrong-key"],
    "tracker_two": [
        "feed-escaped-apostrophe", "feed-escaped-backslash", "feed-no-seeders",
        "feed-plain-apostrophe", "feed-signed-out", "login-captcha", "login-form",
        "login-redirect", "login-signed-in", "login-wrong-password",
    ],
    "torznab": ["feed", "search-cdata", "search-nothing", "wrong-key"],
    "unit3d": ["feed", "search-nothing", "wrong-key"],
};

/// A repo fixture: what the Adapter made of it exactly, which `tests/fixtures.rs` holds it
/// to.
#[derive(Deserialize)]
struct RepoFixture {
    function: RequestFunction,
    response: SiteResponse,
    yields: Value,
}

struct BuiltIn {
    adapter: AdapterId,
    fixture: AdapterFixture,
}

/// Read once: a few hundred KB of JSON.
static BUILT_IN: LazyLock<Vec<BuiltIn>> = LazyLock::new(|| {
    let mut fixtures = Vec::new();
    let files = (BUILT_IN_FIXTURES.iter()).flat_map(|(adapter, files)| {
        files
            .iter()
            .map(move |(name, json)| (*adapter, *name, *json))
    });
    for (adapter, name, json) in files {
        let read = serde_json::from_str::<RepoFixture>(json).map_err(|error| error.to_string());
        match FixtureName::try_new(name).and_then(|name| Ok((name, read?))) {
            Ok((name, fixture)) => fixtures.push(BuiltIn {
                adapter: AdapterId::new(adapter),
                fixture: AdapterFixture {
                    name,
                    function: fixture.function,
                    response: fixture.response,
                    expect: expect_of(&fixture.yields),
                    kept_at: None,
                    by: None,
                },
            }),
            Err(error) => tracing::error!(adapter, fixture = name, %error, "a built-in fixture"),
        }
    }
    fixtures
});

/// The expectation a repo fixture's exact yield meets: its failure, else at least its
/// Listings.
fn expect_of(yields: &Value) -> Option<FixtureExpect> {
    if let Some(failure) = yields.get("failure").and_then(Value::as_str) {
        return Some(FixtureExpect::Failure(failure.to_owned()));
    }
    let listings = yields.get("listings").and_then(Value::as_array)?.len();
    (listings > 0).then(|| FixtureExpect::AtLeast(u32::try_from(listings).unwrap_or(u32::MAX)))
}

fn built_in(adapter: &AdapterId) -> Vec<AdapterFixture> {
    (BUILT_IN.iter())
        .filter(|built_in| &built_in.adapter == adapter)
        .map(|built_in| built_in.fixture.clone())
        .collect()
}

fn check_expect(expect: Option<&FixtureExpect>) -> Result<(), OperationError> {
    let Some(FixtureExpect::Failure(failure)) = expect else {
        return Ok(());
    };
    if FAILURES.iter().any(|known| known.name == failure) {
        return Ok(());
    }
    let names: Vec<&str> = FAILURES.iter().map(|known| known.name).collect();
    Err(OperationError::new(
        ErrorKind::InvalidInput,
        format!("expect.failure: one of {}", names.join(", ")),
    ))
}

/// Refuses a response holding a cookie, or a run that looks like a key outside a query
/// parameter `plain` names. Says where each run is and how long, never its value.
fn check_keys(response: &SiteResponse, plain: &[String]) -> Result<(), OperationError> {
    let cookie = (response.headers.iter())
        .any(|(name, value)| name.eq_ignore_ascii_case("set-cookie") && value != BLANKED_COOKIE);
    if cookie {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "response.headers.set-cookie holds a cookie",
        )
        .with_hint(format!(
            "blank it as {BLANKED_COOKIE}, as indexer_response does"
        )));
    }
    let plain: Vec<&str> = plain.iter().map(String::as_str).collect();
    let mut found = Vec::new();
    let mut scan = |at: &str, text: &str, lines: bool| {
        for run in key_runs(text, &plain) {
            let before = &text[..run.start];
            let place = if lines {
                let line = before.matches('\n').count() + 1;
                let line_start = before.rfind('\n').map_or(0, |at| at + 1);
                let column = before[line_start..].chars().count() + 1;
                format!("{at} line {line}, column {column}")
            } else {
                format!("{at} column {}", before.chars().count() + 1)
            };
            found.push(format!("{place}, {} long", run.length));
        }
    };
    scan("response.url", &response.url, false);
    for (name, value) in &response.headers {
        scan(&format!("response.headers.{name}"), value, false);
    }
    scan("response.body", &response.body, true);
    if let Some(state) = &response.state {
        scan("response.state", &state.to_string(), false);
    }
    if found.is_empty() {
        return Ok(());
    }
    const SHOWN: usize = 10;
    let total = found.len();
    let mut message = format!(
        "{total} run{} of letters and digits that look{} like a key: {}",
        if total == 1 { "" } else { "s" },
        if total == 1 { "s" } else { "" },
        found[..total.min(SHOWN)].join("; ")
    );
    if total > SHOWN {
        message.push_str(&format!("; and {} more", total - SHOWN));
    }
    Err(
        OperationError::new(ErrorKind::InvalidInput, message).with_hint(
            "replace each with SCRUBBED, or name its query parameter in the Adapter's plain_params",
        ),
    )
}

fn read(c: &Connection, adapter: &AdapterId) -> Result<Vec<FixtureRecord>, StoreError> {
    let mut statement =
        c.prepare("SELECT name, body FROM adapter_fixture WHERE adapter_id = ?1 ORDER BY name")?;
    let rows = statement.query_map([adapter.as_str()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut records = Vec::new();
    for row in rows {
        let (name, body) = row?;
        records.push(record::decode(
            "adapter_fixture",
            &format!("{adapter}/{name}"),
            &body,
        )?);
    }
    Ok(records)
}

fn read_one(
    c: &Connection,
    adapter: &AdapterId,
    name: &FixtureName,
) -> Result<Option<FixtureRecord>, StoreError> {
    let body: Option<String> = c
        .query_row(
            "SELECT body FROM adapter_fixture WHERE adapter_id = ?1 AND name = ?2",
            params![adapter.as_str(), name.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    body.map(|body| record::decode("adapter_fixture", &format!("{adapter}/{name}"), &body))
        .transpose()
}

fn write(c: &Connection, kept: &FixtureRecord) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO adapter_fixture (adapter_id, name, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (adapter_id, name) DO UPDATE SET body = excluded.body",
        params![
            kept.adapter_id.as_str(),
            kept.name.as_str(),
            record::encode(kept)?
        ],
    )?;
    Ok(())
}

/// Whether a row was there to delete.
fn delete(c: &Connection, adapter: &AdapterId, name: &FixtureName) -> Result<bool, StoreError> {
    let deleted = c.execute(
        "DELETE FROM adapter_fixture WHERE adapter_id = ?1 AND name = ?2",
        params![adapter.as_str(), name.as_str()],
    )?;
    Ok(deleted > 0)
}

pub fn delete_fixtures(c: &Connection, adapter: &AdapterId) -> Result<(), StoreError> {
    c.execute(
        "DELETE FROM adapter_fixture WHERE adapter_id = ?1",
        [adapter.as_str()],
    )?;
    Ok(())
}

fn no_adapter(adapter: &AdapterId) -> OperationError {
    OperationError::new(ErrorKind::NotFound, format!("no Adapter {adapter}"))
        .with_hint("adapter_list shows them")
}

fn read_only(adapter: &AdapterId) -> OperationError {
    OperationError::new(
        ErrorKind::InvalidInput,
        format!("the Adapter {adapter} is built in: its fixtures are read only"),
    )
    .with_hint("keep fixtures on a copy of it, which can take these with from.fixture")
}

/// Every fixture of `adapter`: a built-in's from the binary, else those kept, by name.
async fn fixtures_of(
    indexers: &Indexers,
    adapter: &AdapterId,
) -> Result<Vec<AdapterFixture>, OperationError> {
    fixtures(indexers, adapter)
        .await?
        .ok_or_else(|| no_adapter(adapter))
}

/// [`fixtures_of`]; `None` for an id no Adapter has.
pub(crate) async fn fixtures(
    indexers: &Indexers,
    adapter: &AdapterId,
) -> Result<Option<Vec<AdapterFixture>>, OperationError> {
    let Some((_, origin)) = indexers.adapters().all().remove(adapter) else {
        return Ok(None);
    };
    if origin == AdapterOrigin::Builtin {
        return Ok(Some(built_in(adapter)));
    }
    let id = adapter.clone();
    let (records, callers) = (indexers.store())
        .call(move |connection| {
            let records = read(connection, &id)?;
            let bys = records.iter().map(|kept| kept.by.as_str());
            let callers = caller_names(connection, date::now_seconds(), bys)?;
            Ok((records, callers))
        })
        .await?;
    Ok(Some(
        records
            .into_iter()
            .map(|kept| AdapterFixture {
                by: callers.get(&kept.by).cloned(),
                name: kept.name,
                function: kept.function,
                response: kept.response,
                expect: kept.expect,
                kept_at: Some(date::timestamp(kept.kept_at)),
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureSource {
    /// An entry of `indexer_response`; `index` 0 is the newest.
    Recent { indexer_id: IndexerId, index: usize },
    /// A Site response written by hand.
    Response(RecordedResponse),
    /// Another Adapter's fixture, built in or kept, with its `expect` unless one is
    /// given.
    Fixture {
        adapter: AdapterId,
        name: FixtureName,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdapterFixtureKeepInput {
    /// An added Adapter.
    pub adapter: AdapterId,
    /// Keeping a name again replaces that fixture.
    pub name: FixtureName,
    #[serde(default)]
    pub expect: Option<FixtureExpect>,
    /// Where the response comes from.
    pub from: FixtureSource,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterFixtureKept {
    #[serde(flatten)]
    pub fixture: AdapterFixture,
    /// `kept` or `replaced`; null when that name already held the same fixture, which then
    /// keeps its `kept_at`.
    pub change: Option<String>,
}

pub struct AdapterFixtureKeep {
    pub(crate) indexers: Arc<Indexers>,
}

impl Operation for AdapterFixtureKeep {
    const NAME: &'static str = "adapter_fixture_keep";
    const DESCRIPTION: &'static str = "Keep a Site response as a fixture of an added Adapter, \
        with what it should yield. Refused while the response holds a cookie or a run of 16 or \
        more letters and digits that looks like a key, outside a query parameter the Adapter's \
        `plain_params` names; the refusal says where, never the value.";
    type Input = AdapterFixtureKeepInput;
    type Output = AdapterFixtureKept;

    async fn call(
        &self,
        context: CallContext,
        input: AdapterFixtureKeepInput,
    ) -> Result<AdapterFixtureKept, OperationError> {
        let AdapterFixtureKeepInput {
            adapter: adapter_id,
            name,
            expect,
            from,
        } = input;
        let (adapter, origin) = (self.indexers.adapters().all().remove(&adapter_id))
            .ok_or_else(|| no_adapter(&adapter_id))?;
        if origin == AdapterOrigin::Builtin {
            return Err(read_only(&adapter_id));
        }
        let (function, mut response, expect) = match from {
            FixtureSource::Recent { indexer_id, index } => {
                let recent = self.indexers.responses().of(&indexer_id);
                let Some(recent) = recent.into_iter().nth(index) else {
                    return Err(OperationError::new(
                        ErrorKind::NotFound,
                        format!("no recent answer {index} of Tracker {indexer_id}"),
                    )
                    .with_hint("indexer_response lists them, 0 the newest"));
                };
                let function = RequestFunction::from_str(&recent.function).map_err(|_| {
                    OperationError::new(
                        ErrorKind::Internal,
                        format!("a recent answer to {}", recent.function),
                    )
                })?;
                (function, recent.response, expect)
            }
            FixtureSource::Response(recorded) => (recorded.function, recorded.response, expect),
            FixtureSource::Fixture {
                adapter: from,
                name: from_name,
            } => {
                let found = (fixtures_of(&self.indexers, &from).await?.into_iter())
                    .find(|fixture| fixture.name == from_name);
                let Some(found) = found else {
                    return Err(OperationError::new(
                        ErrorKind::NotFound,
                        format!("no fixture {from_name} of Adapter {from}"),
                    )
                    .with_hint("adapter_fixture_list names them"));
                };
                (found.function, found.response, expect.or(found.expect))
            }
        };
        check_expect(expect.as_ref())?;
        // A hand-written response may name headers as a capture does, `Set-Cookie`.
        response.headers = (response.headers.into_iter())
            .map(|(name, value)| (name.to_ascii_lowercase(), value))
            .collect();
        check_keys(&response, &adapter.plain_params)?;
        let kept = FixtureRecord {
            adapter_id,
            name,
            function,
            response,
            expect,
            kept_at: date::now_seconds(),
            by: context.caller.to_string(),
        };
        let (kept, by, change) = (self.indexers.store())
            .call(move |connection| {
                let was = read_one(connection, &kept.adapter_id, &kept.name)?;
                let (kept, change) = match was {
                    Some(was)
                        if (was.function, &was.response, &was.expect)
                            == (kept.function, &kept.response, &kept.expect) =>
                    {
                        (was, None)
                    }
                    was => {
                        write(connection, &kept)?;
                        let word = if was.is_some() { "replaced" } else { "kept" };
                        (kept, Some(word.to_owned()))
                    }
                };
                let mut by = caller_names(connection, date::now_seconds(), [kept.by.as_str()])?;
                let by = by.remove(&kept.by);
                Ok((kept, by, change))
            })
            .await?;
        Ok(AdapterFixtureKept {
            fixture: AdapterFixture {
                name: kept.name,
                function: kept.function,
                response: kept.response,
                expect: kept.expect,
                kept_at: Some(date::timestamp(kept.kept_at)),
                by,
            },
            change,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdapterFixtureInput {
    pub adapter: AdapterId,
    /// As `adapter_fixture_list` names it.
    pub name: FixtureName,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterFixtureRemoved {
    pub removed: FixtureName,
}

pub struct AdapterFixtureRemove {
    pub(crate) indexers: Arc<Indexers>,
}

impl Operation for AdapterFixtureRemove {
    const NAME: &'static str = "adapter_fixture_remove";
    const DESCRIPTION: &'static str =
        "Remove a fixture kept with an added Adapter. A built-in Adapter's are read only.";
    type Input = AdapterFixtureInput;
    type Output = AdapterFixtureRemoved;

    async fn call(
        &self,
        _: CallContext,
        input: AdapterFixtureInput,
    ) -> Result<AdapterFixtureRemoved, OperationError> {
        let AdapterFixtureInput { adapter, name } = input;
        let origin = self.indexers.adapters().all().remove(&adapter);
        if origin.is_some_and(|(_, origin)| origin == AdapterOrigin::Builtin) {
            return Err(read_only(&adapter));
        }
        let (id, removed) = (adapter.clone(), name.clone());
        let deleted = (self.indexers.store())
            .call(move |connection| delete(connection, &id, &removed))
            .await?;
        if !deleted {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no fixture {name} of Adapter {adapter}"),
            )
            .with_hint("adapter_fixture_list names them"));
        }
        Ok(AdapterFixtureRemoved { removed: name })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdapterFixtureListInput {
    pub adapter: AdapterId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterFixtureListOutput {
    /// By name.
    pub fixtures: Vec<AdapterFixture>,
}

pub struct AdapterFixtureList {
    pub(crate) indexers: Arc<Indexers>,
}

impl Operation for AdapterFixtureList {
    const NAME: &'static str = "adapter_fixture_list";
    const DESCRIPTION: &'static str = "An Adapter's fixtures, each a Site response with what it \
        should yield.";
    const READ_ONLY: bool = true;
    type Input = AdapterFixtureListInput;
    type Output = AdapterFixtureListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: AdapterFixtureListInput,
    ) -> Result<AdapterFixtureListOutput, OperationError> {
        let mut fixtures = fixtures_of(&self.indexers, &input.adapter).await?;
        fixtures.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(AdapterFixtureListOutput { fixtures })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn every_fixture_file_is_built_in() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("adapters");
        let mut on_disk = Vec::new();
        for adapter in std::fs::read_dir(&root).unwrap() {
            let adapter = adapter.unwrap();
            let Ok(files) = std::fs::read_dir(adapter.path().join("fixtures")) else {
                continue;
            };
            for file in files {
                let path = file.unwrap().path();
                if path.extension().is_some_and(|e| e == "json") {
                    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                    on_disk.push((adapter.file_name().to_string_lossy().into_owned(), name));
                }
            }
        }
        on_disk.sort();
        let mut listed: Vec<(String, String)> = (BUILT_IN_FIXTURES.iter())
            .flat_map(|(adapter, files)| {
                (files.iter()).map(|(name, _)| ((*adapter).to_owned(), (*name).to_owned()))
            })
            .collect();
        listed.sort();
        assert_eq!(
            listed, on_disk,
            "BUILT_IN_FIXTURES lists every fixture file"
        );
        assert_eq!(BUILT_IN.len(), listed.len(), "each one reads");
    }

    /// So a copy can take every one of its built-in's fixtures.
    #[test]
    fn every_built_in_fixture_passes_the_keep_scan_under_its_adapter() {
        let adapters = crate::adapter::built_in();
        let mut refused = Vec::new();
        for BuiltIn { adapter, fixture } in BUILT_IN.iter() {
            let plain = &adapters[adapter].plain_params;
            if let Err(error) = check_keys(&fixture.response, plain) {
                refused.push(format!("{adapter}/{}: {}", fixture.name, error.message));
            }
        }
        assert!(refused.is_empty(), "{}", refused.join("\n"));
    }

    #[test]
    fn a_built_in_fixture_expects_its_failure_or_at_least_its_listings() {
        let expect = |adapter: &str, name: &str| {
            (built_in(&AdapterId::new(adapter)).into_iter())
                .find(|fixture| fixture.name.as_str() == name)
                .unwrap()
                .expect
        };
        assert_eq!(
            expect("example-form", "login-wrong-password"),
            Some(FixtureExpect::Failure("signed_out".to_owned())),
            "its failure"
        );
        assert_eq!(
            expect("example-form", "search-show"),
            Some(FixtureExpect::AtLeast(2)),
            "its Listings"
        );
        assert_eq!(
            expect("example-form", "feed-empty"),
            None,
            "an empty page: a page"
        );
        assert_eq!(
            expect("example-form", "login-sent"),
            None,
            "a sign-in step: no error"
        );
    }
}
