//! `adapter_contract`: what an agent writes an Adapter against, built from
//! the tables and constants the host enforces, so it cannot drift from them.

use bowerbird_core::id::AdapterId;
use bowerbird_core::{CallContext, ErrorKind, Frequency, Operation, OperationError, Size, Span};
use bowerbird_http::RateLimit;
use bowerbird_script::ScriptLimits;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adapter::{Adapter, BUILT_IN, FUNCTIONS, read_schema};
use crate::host_functions::{FAILURES, HOST_FUNCTIONS, REGEX_BYTES, UNTYPED_ERROR};
use crate::sign_in::{SIGN_IN_STEPS, SIGN_INS_PER_DAY};
use crate::tracker::{MAX_PAGES, default_max_pages};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdapterContractInput {
    /// A built-in Adapter whose YAML to include in `built_in`, e.g. `tracker_three`. Unset: none.
    #[serde(default)]
    pub adapter: Option<AdapterId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractOutput {
    /// The functions an Adapter defines, each taking one input.
    pub functions: Vec<AdapterContractFunction>,
    /// Everything an Adapter can call besides Rhai's own functions. None reads a file, the
    /// network, the clock or a Secret.
    pub host_functions: Vec<AdapterContractHostFunction>,
    /// What an Adapter throws to say why a page or sign-in failed, e.g.
    /// `throw changed("no torrent table")`.
    pub failures: Vec<AdapterContractFailure>,
    /// What any other error makes the Tracker read.
    pub other_errors: String,
    pub limits: AdapterContractLimits,
    /// The JSON Schema of an `adapter` Config item: the header, and the Rhai
    /// `source` defining the functions.
    pub header: Value,
    /// The Adapters Bowerbird ships, as worked examples.
    pub built_in: Vec<AdapterContractBuiltIn>,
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
    /// What the Adapter says by throwing it.
    pub when: &'static str,
    /// What Bowerbird does on it.
    pub reads: &'static str,
}

/// Every Adapter runs under these alike, built in or from Config.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractLimits {
    /// Each call of an Adapter function.
    pub per_call: ScriptLimits,
    /// The largest Site response body; a larger one fails the request.
    pub response_body: Size,
    /// The most Feed pages one poll reads, while paging back to the newest Release the
    /// last poll saw. A first poll reads one.
    pub feed_pages: u32,
    /// The most pages one search reads, unless the Tracker's `searching.max_pages` says otherwise.
    pub search_pages: u32,
    /// The most a Tracker's `searching.max_pages` may be.
    pub search_pages_max: u32,
    /// Form sign-ins a Tracker starts in a UTC day.
    pub sign_ins: Frequency,
    /// Site requests one form sign-in may take; `login` is called once more to read the
    /// last answer.
    pub sign_in_requests: usize,
    /// A Tracker's Rate limit when neither it nor its Adapter sets one. Every Site
    /// request, sign-in included, goes under the Tracker's Rate limit.
    pub rate_limit: RateLimit,
    /// Elements nested deeper are left out of `html`.
    pub html_depth: usize,
    /// A page nested deeper by its tags fails `html`.
    pub html_nesting: usize,
    /// The longest selector.
    pub selector: Size,
    /// The most a regex may take compiled.
    pub regex: Size,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterContractBuiltIn {
    pub id: AdapterId,
    pub name: Option<String>,
    /// Of `yaml`.
    pub size: Size,
    /// As shipped, an `adapter` Config item; only for the one asked for in
    /// `built_in`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yaml: Option<&'static str>,
}

pub struct AdapterContract {
    /// The Script host's, which every Adapter call runs under.
    pub(crate) script_limits: ScriptLimits,
    pub(crate) feed_pages: u32,
}

impl Operation for AdapterContract {
    const NAME: &'static str = "adapter_contract";
    const DESCRIPTION: &'static str = "What an Adapter is written against, for adding one for a site Bowerbird ships no Adapter for: the functions an Adapter defines (when each is called, when it is required, the JSON Schema of its one input and of what it returns), the host functions it can call, the failures it throws and what each makes the Tracker read, the limits Bowerbird holds every Adapter to, and the JSON Schema of an `adapter` Config item (`header`). `built_in` lists the Adapters Bowerbird ships; name one in the input's `adapter` to get its YAML as a worked example. An Adapter is saved with settings_save as an `adapter` Config item, and a Tracker names it in `adapter`. A Tracker that names a `site.proxy` sends every Site request and link fetch through it; an Adapter never sees it.";
    const READ_ONLY: bool = true;
    type Input = AdapterContractInput;
    type Output = AdapterContractOutput;

    async fn call(
        &self,
        _: CallContext,
        input: AdapterContractInput,
    ) -> Result<AdapterContractOutput, OperationError> {
        self.contract(input.adapter.as_ref())
    }
}

impl AdapterContract {
    fn contract(&self, asked: Option<&AdapterId>) -> Result<AdapterContractOutput, OperationError> {
        let built_in = built_in_adapters(asked)?;
        let limits = self.script_limits.clone();
        Ok(AdapterContractOutput {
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
                feed_pages: self.feed_pages,
                search_pages: default_max_pages(),
                search_pages_max: MAX_PAGES,
                sign_ins: Frequency::new(SIGN_INS_PER_DAY, Span::days(1)),
                sign_in_requests: SIGN_IN_STEPS,
                rate_limit: RateLimit::INDEXER,
                html_depth: crate::html::MAX_DEPTH,
                html_nesting: crate::html::MAX_NESTING,
                selector: bytes(crate::html::MAX_SELECTOR),
                regex: bytes(REGEX_BYTES),
            },
            header: read_schema::<Adapter>(),
            built_in,
        })
    }
}

fn bytes(count: usize) -> Size {
    Size::from_bytes(u64::try_from(count).unwrap_or(u64::MAX))
}

fn built_in_adapters(
    asked: Option<&AdapterId>,
) -> Result<Vec<AdapterContractBuiltIn>, OperationError> {
    if let Some(id) = asked
        && !BUILT_IN
            .iter()
            .any(|(built_in, _)| *built_in == id.as_str())
    {
        let ids: Vec<&str> = BUILT_IN.iter().map(|(id, _)| *id).collect();
        return Err(
            OperationError::new(ErrorKind::NotFound, format!("no built-in Adapter {id}"))
                .with_hint(format!("the built-in Adapters: {}", ids.join(", "))),
        );
    }
    let built_in = crate::adapter::built_in();
    let adapters = BUILT_IN.iter().map(|&(id, yaml)| AdapterContractBuiltIn {
        id: AdapterId::new(id),
        name: (built_in.get(&AdapterId::new(id))).and_then(|adapter| adapter.name.clone()),
        size: bytes(yaml.len()),
        yaml: asked
            .is_some_and(|asked| asked.as_str() == id)
            .then_some(yaml),
    });
    Ok(adapters.collect())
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
    use crate::protocol_input::{FeedInput, LoginInput, SearchInput};
    use crate::site_request::{SiteRequest, SiteResponse};

    pub(super) fn contract(asked: Option<&str>) -> Result<AdapterContractOutput, OperationError> {
        let operation = AdapterContract {
            script_limits: ScriptLimits::default(),
            feed_pages: 10,
        };
        operation.contract(asked.map(AdapterId::new).as_ref())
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
        let served: BTreeSet<(String, usize)> = contract(None)
            .unwrap()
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
            (
                "parse",
                sent::<SiteResponse>(),
                read_schema::<ListingPage>(),
            ),
            (
                "login",
                sent::<LoginInput>(),
                read_schema::<Option<SiteRequest>>(),
            ),
        ];
        let served = contract(None).unwrap();
        assert_eq!(served.functions.len(), expected.len());
        for (function, (name, input, output)) in served.functions.iter().zip(expected) {
            assert_eq!(function.name, name);
            assert_eq!(function.input, input, "{name}");
            assert_eq!(function.output, output, "{name}");
        }
        assert_eq!(served.header, read_schema::<Adapter>());
    }

    #[test]
    fn built_in_holds_each_adapter_as_shipped() {
        let listed = contract(None).unwrap().built_in;
        let ids: Vec<&str> = listed.iter().map(|adapter| adapter.id.as_str()).collect();
        assert_eq!(ids, ["tracker_one", "tracker_two", "tracker_three"]);
        assert!(listed.iter().all(|adapter| adapter.yaml.is_none()));
        for id in ids {
            let adapters = contract(Some(id)).unwrap().built_in;
            for adapter in &adapters {
                let Some(yaml) = adapter.yaml else {
                    assert_ne!(adapter.id.as_str(), id, "the one asked for has its YAML");
                    continue;
                };
                assert_eq!(adapter.id.as_str(), id, "only the one asked for");
                assert_eq!(adapter.size, bytes(yaml.len()));
            }
        }
        let unknown = contract(Some("nosuch")).err().unwrap();
        assert_eq!(unknown.kind, ErrorKind::NotFound);
    }

    /// A time or a size is served in its written form, under a key that names no unit.
    #[test]
    fn served_limits_carry_their_unit_in_the_value() {
        let served = serde_json::to_value(contract(None).unwrap()).unwrap();
        let per_call = &served["limits"]["per_call"];
        assert_eq!(per_call["max_wall_time"], "2s");
        assert_eq!(per_call["max_string_size"], "4MB");
        assert_eq!(served["limits"]["response_body"], "4MB");
    }

    /// An agent reads the whole answer in one call.
    #[test]
    fn the_contract_reads_in_one_call() {
        let bytes = |asked| serde_json::to_vec(&contract(asked).unwrap()).unwrap().len();
        let largest = BUILT_IN.iter().map(|(id, _)| bytes(Some(*id))).max();
        println!("without an Adapter: {}, largest: {largest:?}", bytes(None));
        assert!(largest.unwrap() <= 40 * 1024, "{largest:?}");
    }
}
