//! `tracker_script_contract`: what an agent writes an Indexer script against, built from
//! the tables and constants the host enforces, so it cannot drift from them.

use bowerbird_core::id::TrackerScriptId;
use bowerbird_core::{CallContext, ErrorKind, Frequency, Operation, OperationError, Size, Span};
use bowerbird_http::RateLimit;
use bowerbird_script::ScriptLimits;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::host_functions::{FAILURES, HOST_FUNCTIONS, REGEX_BYTES, UNTYPED_ERROR};
use crate::sign_in::{SIGN_IN_STEPS, SIGN_INS_PER_DAY};
use crate::tracker::{MAX_PAGES, default_max_pages};
use crate::tracker_script::{BUILT_IN, FUNCTIONS, TrackerScript, read_schema};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackerScriptContractInput {
    /// A built-in script whose YAML to include in `built_in`, e.g. `tracker_three`. Unset: none.
    #[serde(default)]
    pub built_in: Option<TrackerScriptId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrackerScriptContractOutput {
    /// The functions a script defines, each taking one input.
    pub functions: Vec<ScriptContractFunction>,
    /// Everything a script can call besides Rhai's own functions. None reads a file, the
    /// network, the clock or a Secret.
    pub host_functions: Vec<ScriptContractHostFunction>,
    /// What a script throws to say why a page or sign-in failed, e.g.
    /// `throw changed("no torrent table")`.
    pub failures: Vec<ScriptContractFailure>,
    /// What any other error makes the Tracker read.
    pub other_errors: String,
    pub limits: ScriptContractLimits,
    /// The JSON Schema of a `tracker_script` Config item: the header, and the Rhai
    /// `source` defining the functions.
    pub header: Value,
    /// The scripts Bowerbird ships, as worked examples.
    pub built_in: Vec<ScriptContractBuiltIn>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptContractFunction {
    pub name: &'static str,
    pub called: &'static str,
    pub required: &'static str,
    /// The JSON Schema of its one input.
    pub input: Value,
    /// The JSON Schema of what it returns.
    pub output: Value,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptContractHostFunction {
    pub name: &'static str,
    pub signature: &'static str,
    pub meaning: &'static str,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptContractFailure {
    pub name: &'static str,
    pub signature: String,
    /// What the script says by throwing it.
    pub when: &'static str,
    /// What Bowerbird does on it.
    pub reads: &'static str,
}

/// Every script runs under these alike, built in or from Config.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptContractLimits {
    /// Each call of a script function.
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
    /// A Tracker's Rate limit when neither it nor its script sets one. Every Site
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
pub struct ScriptContractBuiltIn {
    pub id: TrackerScriptId,
    pub name: Option<String>,
    /// Of `yaml`.
    pub size: Size,
    /// As shipped, a `tracker_script` Config item; only for the one asked for in
    /// `built_in`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yaml: Option<&'static str>,
}

pub struct TrackerScriptContract {
    /// The Script host's, which every script call runs under.
    pub(crate) script_limits: ScriptLimits,
    pub(crate) feed_pages: u32,
}

impl Operation for TrackerScriptContract {
    const NAME: &'static str = "tracker_script_contract";
    const DESCRIPTION: &'static str = "What a Tracker script is written against, for adding one for a site Bowerbird ships no script for: the functions a script defines (when each is called, when it is required, the JSON Schema of its one input and of what it returns), the host functions it can call, the failures it throws and what each makes the Tracker read, the limits Bowerbird holds every script to, and the JSON Schema of a `tracker_script` Config item (`header`). `built_in` lists the scripts Bowerbird ships; name one in the input's `built_in` to get its YAML as a worked example. A script is saved with settings_save as a `tracker_script` Config item, and a Tracker names it in `script`. A Tracker that names a `site.proxy` sends every Site request and link fetch through it; a script never sees it.";
    const READ_ONLY: bool = true;
    type Input = TrackerScriptContractInput;
    type Output = TrackerScriptContractOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TrackerScriptContractInput,
    ) -> Result<TrackerScriptContractOutput, OperationError> {
        self.contract(input.built_in.as_ref())
    }
}

impl TrackerScriptContract {
    fn contract(
        &self,
        asked: Option<&TrackerScriptId>,
    ) -> Result<TrackerScriptContractOutput, OperationError> {
        let built_in = built_in_scripts(asked)?;
        let script = self.script_limits.clone();
        Ok(TrackerScriptContractOutput {
            functions: FUNCTIONS
                .iter()
                .map(|function| ScriptContractFunction {
                    name: function.name,
                    called: function.called,
                    required: function.required.when(),
                    input: (function.input)(),
                    output: (function.output)(),
                })
                .collect(),
            host_functions: HOST_FUNCTIONS
                .iter()
                .map(|function| ScriptContractHostFunction {
                    name: function.name,
                    signature: function.signature,
                    meaning: function.meaning,
                })
                .collect(),
            failures: FAILURES
                .iter()
                .map(|failure| ScriptContractFailure {
                    name: failure.name,
                    signature: failure.signature(),
                    when: failure.when,
                    reads: failure.reads,
                })
                .collect(),
            other_errors: UNTYPED_ERROR.to_owned(),
            limits: ScriptContractLimits {
                response_body: script.max_string_size,
                per_call: script,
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
            header: read_schema::<TrackerScript>(),
            built_in,
        })
    }
}

fn bytes(count: usize) -> Size {
    Size::from_bytes(u64::try_from(count).unwrap_or(u64::MAX))
}

fn built_in_scripts(
    asked: Option<&TrackerScriptId>,
) -> Result<Vec<ScriptContractBuiltIn>, OperationError> {
    if let Some(id) = asked
        && !BUILT_IN
            .iter()
            .any(|(built_in, _)| *built_in == id.as_str())
    {
        let ids: Vec<&str> = BUILT_IN.iter().map(|(id, _)| *id).collect();
        return Err(
            OperationError::new(ErrorKind::NotFound, format!("no built-in script {id}"))
                .with_hint(format!("the built-in scripts: {}", ids.join(", "))),
        );
    }
    let built_in = crate::tracker_script::built_in();
    let scripts = BUILT_IN.iter().map(|&(id, yaml)| ScriptContractBuiltIn {
        id: TrackerScriptId::new(id),
        name: (built_in.get(&TrackerScriptId::new(id))).and_then(|script| script.name.clone()),
        size: bytes(yaml.len()),
        yaml: asked
            .is_some_and(|asked| asked.as_str() == id)
            .then_some(yaml),
    });
    Ok(scripts.collect())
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

    pub(super) fn contract(
        asked: Option<&str>,
    ) -> Result<TrackerScriptContractOutput, OperationError> {
        let operation = TrackerScriptContract {
            script_limits: ScriptLimits::default(),
            feed_pages: 10,
        };
        operation.contract(asked.map(TrackerScriptId::new).as_ref())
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
        assert_eq!(served.header, read_schema::<TrackerScript>());
    }

    #[test]
    fn built_in_holds_each_script_as_shipped() {
        let listed = contract(None).unwrap().built_in;
        let ids: Vec<&str> = listed.iter().map(|script| script.id.as_str()).collect();
        assert_eq!(ids, ["tracker_one", "tracker_two", "tracker_three"]);
        assert!(listed.iter().all(|script| script.yaml.is_none()));
        for id in ids {
            let scripts = contract(Some(id)).unwrap().built_in;
            for script in &scripts {
                let Some(yaml) = script.yaml else {
                    assert_ne!(script.id.as_str(), id, "the one asked for has its YAML");
                    continue;
                };
                assert_eq!(script.id.as_str(), id, "only the one asked for");
                assert_eq!(script.size, bytes(yaml.len()));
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
        assert_eq!(per_call["max_string_size"], "4.194304MB");
        assert_eq!(served["limits"]["response_body"], "4.194304MB");
    }

    /// An agent reads the whole answer in one call.
    #[test]
    fn the_contract_reads_in_one_call() {
        let bytes = |asked| serde_json::to_vec(&contract(asked).unwrap()).unwrap().len();
        let largest = BUILT_IN.iter().map(|(id, _)| bytes(Some(*id))).max();
        println!("without a script: {}, largest: {largest:?}", bytes(None));
        assert!(largest.unwrap() <= 40 * 1024, "{largest:?}");
    }
}
