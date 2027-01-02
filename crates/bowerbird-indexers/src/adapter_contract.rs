//! `adapter_contract`: what an agent writes an Adapter against, built from
//! the tables and constants the host enforces, so it cannot drift from them.

use std::sync::Arc;

use crate::script::ScriptLimits;
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::{CallContext, ErrorKind, Frequency, Operation, OperationError, Size, Span};
use bowerbird_http::RateLimit;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adapter::{FUNCTIONS, SHIPPED, read_schema, shipped};
use crate::adapter_check::{AdapterProblem, ListedCheck};
use crate::adapter_config::Adapter;
use crate::adapter_fixture::FixtureName;
use crate::host_functions::{
    FAILURES, HOST_FUNCTIONS, REGEX_BYTES, REGEX_TEXT_BYTES, UNTYPED_ERROR,
};
use crate::indexers::Indexers;
use crate::sign_in::{SIGN_IN_STEPS, SIGN_INS_PER_DAY};
use crate::tracker_config::{MAX_PAGES, default_pages_per_search};

/// How to add an Adapter, as this build ships it.
const GUIDE: &str = include_str!("../../../docs/adapters.md");

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdapterContractInput {
    /// Answer this adapter instead of the contract: its config item, fixtures, check and
    /// trackers.
    #[serde(default)]
    pub adapter: Option<AdapterId>,
    /// Answer this one of the contract's `shipped` instead.
    #[serde(default)]
    pub shipped: Option<AdapterId>,
    /// Answer only `text`: the contract, or `adapter`, as one Markdown document.
    #[serde(default)]
    pub text: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractOutput {
    /// Absent when an adapter or `text` is asked for.
    #[serde(flatten)]
    pub contract: Option<AdapterContractParts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter: Option<AdapterContractAdapter>,
    /// The adapter `shipped` asked for, as an `adapter` config item.
    // As its file has it, so that one saved unedited compares as the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Adapter>")]
    pub shipped_item: Option<Value>,
    /// The guide, then the contract as JSON. With `adapter`, its YAML, fixtures and problems.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractParts {
    /// How to add an adapter: `docs/adapters.md` as this build ships it.
    pub guide: &'static str,
    #[serde(flatten)]
    pub contract: AdapterContractBody,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractBody {
    /// The functions an adapter defines, each taking one input.
    pub functions: Vec<AdapterContractFunction>,
    /// Everything an adapter can call besides Rhai's own functions. None reads a file, the
    /// network, the clock or a secret.
    pub host_functions: Vec<AdapterContractHostFunction>,
    /// What an adapter throws to say why a page or sign-in failed, e.g.
    /// `throw changed("no torrent table")`.
    pub failures: Vec<AdapterContractFailure>,
    /// What any other error makes the tracker read.
    pub other_errors: String,
    pub limits: AdapterContractLimits,
    /// The JSON Schema of an `adapter` config item: the header, and the Rhai
    /// `source` defining the functions.
    pub header: Value,
    /// The adapters Bowerbird ships. Each was placed in config once, a person's own to edit and
    /// remove from then on, so `adapter_list` says which are there.
    pub shipped: Vec<ShippedAdapter>,
}

/// The adapter asked for.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractAdapter {
    pub id: AdapterId,
    /// As an `adapter` config item: what settings_save takes.
    pub item: Adapter,
    /// `text` shows one still as shipped with its comments, so it is not built from `item`.
    #[serde(skip)]
    pub yaml: String,
    pub fixtures: Vec<FixtureName>,
    /// `adapter_check` on its fixtures.
    pub check: ListedCheck,
    /// The first 20 of `check`'s problems.
    pub problems: Vec<AdapterProblem>,
    /// The trackers naming it, on or off.
    pub used_by: Vec<IndexerId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractFunction {
    pub name: &'static str,
    pub called: &'static str,
    pub required: &'static str,
    /// The JSON Schema of its one input.
    pub input: Value,
    /// The JSON Schema of what it returns.
    pub output: Value,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractHostFunction {
    pub name: &'static str,
    pub signature: &'static str,
    pub meaning: &'static str,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractFailure {
    pub name: &'static str,
    pub signature: String,
    /// What the adapter says by throwing it.
    pub when: &'static str,
    /// What Bowerbird does on it.
    pub reads: &'static str,
}

/// Every adapter runs under these alike.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractLimits {
    /// Each call of an adapter function.
    pub per_call: ScriptLimits,
    /// The largest site response body; a larger one fails the request.
    pub response_body: Size,
    /// The most feed pages one poll reads, while paging back to the newest release the
    /// last poll saw. A first poll reads one.
    pub feed_pages: u32,
    /// The most pages one search reads, unless the tracker's `pages_per_search` says otherwise.
    pub search_pages: u32,
    /// The most a tracker's `pages_per_search` may be.
    pub search_pages_max: u32,
    /// Form sign-ins a tracker starts in a UTC day.
    pub sign_ins: Frequency,
    /// Site requests one form sign-in may take; `login` is called once more to read the
    /// last answer.
    pub sign_in_requests: usize,
    /// A tracker's rate limit when neither it nor its adapter sets one. Every site
    /// request, sign-in included, goes under the tracker's rate limit.
    pub rate_limit: RateLimit,
    /// Elements nested deeper are left out of `html`.
    pub html_depth: usize,
    /// A page nested deeper by its tags fails `html`.
    pub html_nesting: usize,
    /// A page that makes more elements fails `html`.
    pub html_elements: usize,
    /// The longest selector.
    pub selector: Size,
    /// The most a regex may take compiled.
    pub regex: Size,
    /// The longest regex.
    pub regex_text: Size,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ShippedAdapter {
    pub id: AdapterId,
    pub name: Option<String>,
    /// Of its YAML.
    pub size: Size,
}

pub struct AdapterContract {
    pub(crate) indexers: Arc<Indexers>,
    pub(crate) feed_pages: u32,
}

impl Operation for AdapterContract {
    const NAME: &'static str = "adapter_contract";
    const DESCRIPTION: &'static str = "How to write an adapter for a site none serves: the \
        functions it defines, with the JSON Schema of each input and answer, the host functions \
        it can call, the failures it throws, its limits, and the JSON Schema of an `adapter` \
        Config item (`header`). `guide` says how to add one, with a whole example; `shipped` \
        lists the adapters Bowerbird ships. Save one with settings_save as an `adapter` config \
        item; a tracker names it in `adapter`. A tracker's `proxy` carries its site requests and \
        link fetches; an adapter never sees it.";
    const READ_ONLY: bool = true;
    type Input = AdapterContractInput;
    type Output = AdapterContractOutput;

    async fn call(
        &self,
        _: CallContext,
        input: AdapterContractInput,
    ) -> Result<AdapterContractOutput, OperationError> {
        let adapter = match input.adapter {
            Some(id) => Some(self.adapter(id).await?),
            None => None,
        };
        let shipped_item = match input.shipped {
            Some(id) => Some(shipped_item(&id).ok_or_else(|| {
                OperationError::new(
                    ErrorKind::NotFound,
                    format!("Bowerbird ships no adapter {id}"),
                )
                .with_hint("`shipped` lists them")
            })?),
            None => None,
        };
        // An Adapter comes without the contract, so its size takes no room from the guide.
        // `text` has no form for `shipped`.
        let whole = adapter.is_none() && (shipped_item.is_none() || input.text);
        let contract = whole.then(|| AdapterContractParts {
            guide: GUIDE,
            contract: contract(self.indexers.script_limits().clone(), self.feed_pages),
        });
        let answer = AdapterContractOutput {
            contract,
            adapter,
            shipped_item,
            text: None,
        };
        if !input.text {
            return Ok(answer);
        }
        Ok(AdapterContractOutput {
            text: Some(text(&answer)?),
            contract: None,
            adapter: None,
            shipped_item: None,
        })
    }
}

fn shipped_item(id: &AdapterId) -> Option<Value> {
    let (_, yaml) = SHIPPED.iter().find(|(one, _)| *one == id.as_str())?;
    serde_saphyr::from_str(yaml).ok()
}

impl AdapterContract {
    async fn adapter(&self, id: AdapterId) -> Result<AdapterContractAdapter, OperationError> {
        let not_found = || {
            OperationError::new(ErrorKind::NotFound, format!("no adapter {id}"))
                .with_hint("adapter_list shows them")
        };
        let adapter = self.indexers.adapters().get(&id).ok_or_else(not_found)?;
        let (fixtures, check) = (self.indexers.check_saved(&id).await?).ok_or_else(not_found)?;
        let yaml = match SHIPPED.iter().find(|(shipped, _)| *shipped == id.as_str()) {
            Some((_, yaml)) if adapter.is_shipped(&id) => (*yaml).to_owned(),
            _ => serde_saphyr::to_string(&adapter)
                .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?,
        };
        let used_by = self.indexers.used_by(&id);
        Ok(AdapterContractAdapter {
            id,
            item: adapter,
            yaml,
            fixtures,
            check: ListedCheck::from(&check),
            problems: check.problems,
            used_by,
        })
    }
}

/// What was asked for as one document an agent reads top down.
fn text(answer: &AdapterContractOutput) -> Result<String, OperationError> {
    let mut text = String::new();
    if let Some(parts) = &answer.contract {
        text.push_str(&format!(
            "{}\n# The contract\n\n```json\n{}\n```\n",
            parts.guide,
            json(&parts.contract)?
        ));
    }
    if let Some(adapter) = &answer.adapter {
        let used_by: Vec<&str> = adapter.used_by.iter().map(IndexerId::as_str).collect();
        let used_by = match used_by.is_empty() {
            true => "none".to_owned(),
            false => used_by.join(", "),
        };
        let mut fixtures: String = (adapter.fixtures.iter())
            .map(|name| format!("- {name}\n"))
            .collect();
        if fixtures.is_empty() {
            fixtures.push_str("None.\n");
        }
        let yaml = adapter.yaml.trim_end();
        text.push_str(&format!(
            "# The adapter {id}\n\nUsed by: {used_by}.\n\n```yaml\n{yaml}\n```\n\n\
             ## Fixtures\n\n{fixtures}\n## Problems\n\n```json\n{check}\n```\n",
            id = adapter.id,
            check =
                json(&serde_json::json!({"check": adapter.check, "problems": adapter.problems}))?,
        ));
    }
    Ok(text)
}

fn json(value: &impl Serialize) -> Result<String, OperationError> {
    serde_json::to_string(value)
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
}

/// Built from the tables and constants the host enforces.
fn contract(limits: ScriptLimits, feed_pages: u32) -> AdapterContractBody {
    AdapterContractBody {
        functions: FUNCTIONS
            .iter()
            .map(|function| AdapterContractFunction {
                name: function.name,
                called: function.called,
                required: function.required.when(),
                input: (function.input)(),
                output: (function.output)(),
            })
            .collect(),
        host_functions: HOST_FUNCTIONS
            .iter()
            .map(|function| AdapterContractHostFunction {
                name: function.name,
                signature: function.signature,
                meaning: function.meaning,
            })
            .collect(),
        failures: FAILURES
            .iter()
            .map(|failure| AdapterContractFailure {
                name: failure.name,
                signature: failure.signature(),
                when: failure.when,
                reads: failure.reads,
            })
            .collect(),
        other_errors: UNTYPED_ERROR.to_owned(),
        limits: AdapterContractLimits {
            response_body: limits.max_string_size,
            per_call: limits,
            feed_pages,
            search_pages: default_pages_per_search(),
            search_pages_max: MAX_PAGES,
            sign_ins: Frequency::new(SIGN_INS_PER_DAY, Span::days(1)),
            sign_in_requests: SIGN_IN_STEPS,
            rate_limit: RateLimit::INDEXER,
            html_depth: crate::html::MAX_DEPTH,
            html_nesting: crate::html::MAX_NESTING,
            html_elements: crate::html::MAX_ELEMENTS,
            selector: bytes(crate::html::MAX_SELECTOR),
            regex: bytes(REGEX_BYTES),
            regex_text: bytes(REGEX_TEXT_BYTES),
        },
        header: read_schema::<Adapter>(),
        shipped: shipped_adapters().collect(),
    }
}

fn bytes(count: usize) -> Size {
    Size::from_bytes(u64::try_from(count).unwrap_or(u64::MAX))
}

/// Every Adapter Bowerbird ships, by id.
pub(crate) fn shipped_adapters() -> impl Iterator<Item = ShippedAdapter> {
    SHIPPED.iter().map(|&(id, yaml)| {
        let id = AdapterId::new(id);
        ShippedAdapter {
            name: (shipped().get(&id)).and_then(|adapter| adapter.name.clone()),
            size: bytes(yaml.len()),
            id,
        }
    })
}

#[cfg(test)]
mod only_grows;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rhai::Engine;
    use schemars::generate::SchemaSettings;

    use super::*;
    use crate::listing::ListingPage;
    use crate::protocol_input::{FeedInput, LoginInput, ParseInput, SearchInput};
    use crate::site_request::SiteRequest;

    pub(super) fn contract() -> AdapterContractBody {
        super::contract(ScriptLimits::default(), 10)
    }

    /// `name` and its parameter count from `name(a: A, b: B) -> R` or a property's
    /// `node.name -> R`; Rhai writes a property getter `get$name(node: HtmlNode)`.
    fn arity(signature: &str) -> (String, usize) {
        let head = signature.split(" -> ").next().unwrap_or(signature);
        if let Some((_, property)) = head.split_once('.')
            && !head.contains('(')
        {
            return (property.to_owned(), 1);
        }
        let (name, rest) = head.split_once('(').unwrap();
        let params = rest.trim_end_matches(')').trim();
        let mut count = usize::from(!params.is_empty());
        let mut depth = 0;
        for c in params.chars() {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                ',' if depth == 0 => count += 1,
                _ => {}
            }
        }
        (name.trim_start_matches("get$").to_owned(), count)
    }

    #[test]
    fn the_contract_names_every_host_function() {
        let mut engine = Engine::new_raw();
        crate::register_host_functions(&mut engine);
        let registered: BTreeSet<(String, usize)> = engine
            .gen_fn_signatures(false)
            .iter()
            .map(|signature| arity(signature))
            .collect();
        let served: BTreeSet<(String, usize)> = contract()
            .host_functions
            .iter()
            .map(|function| {
                let (name, params) = arity(function.signature);
                assert_eq!(name, function.name, "{}", function.signature);
                (name, params)
            })
            .chain(FAILURES.iter().map(|failure| (failure.name.to_owned(), 1)))
            .collect();
        assert_eq!(registered, served);
    }

    #[test]
    fn the_contract_schemas_are_the_types() {
        fn sent<T: JsonSchema>() -> Value {
            let mut schema = SchemaSettings::draft2020_12()
                .for_serialize()
                .into_generator()
                .into_root_schema_for::<T>();
            bowerbird_core::operation::compact_schema(schema.as_object_mut().unwrap());
            schema.to_value()
        }
        let expected = [
            (
                "feed_request",
                sent::<FeedInput>(),
                read_schema::<SiteRequest>(),
            ),
            (
                "search_request",
                sent::<SearchInput>(),
                read_schema::<SiteRequest>(),
            ),
            ("parse", sent::<ParseInput>(), read_schema::<ListingPage>()),
            (
                "capabilities_request",
                sent::<FeedInput>(),
                read_schema::<SiteRequest>(),
            ),
            (
                "login",
                sent::<LoginInput>(),
                read_schema::<Option<SiteRequest>>(),
            ),
        ];
        let served = contract();
        assert_eq!(served.functions.len(), expected.len());
        for (function, (name, input, output)) in served.functions.iter().zip(expected) {
            assert_eq!(function.name, name);
            assert_eq!(function.input, input, "{name}");
            assert_eq!(function.output, output, "{name}");
        }
        assert_eq!(served.header, read_schema::<Adapter>());
    }

    #[test]
    fn shipped_lists_each_adapter() {
        let listed = contract().shipped;
        let ids: Vec<&str> = listed.iter().map(|adapter| adapter.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "animebytes",
                "arcadia",
                "bhd",
                "btn",
                "example-form",
                "example-key",
                "example-token",
                "hdbits",
                "nebulance",
                "nexusphp",
                "ptp",
                "rss",
                "rss-search",
                "torznab",
                "unit3d"
            ]
        );
    }

    /// A time or a size is served in its written form, under a key that names no unit.
    #[test]
    fn served_limits_carry_their_unit_in_the_value() {
        let served = serde_json::to_value(contract()).unwrap();
        let per_call = &served["limits"]["per_call"];
        assert_eq!(per_call["max_wall_time"], "2s");
        assert_eq!(per_call["max_string_size"], "4MB");
        assert_eq!(served["limits"]["response_body"], "4MB");
    }
}
