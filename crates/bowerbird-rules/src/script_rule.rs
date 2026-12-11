use std::sync::Arc;

use bowerbird_core::OperationError;
use bowerbird_core::plugin::{Candidate, Decision, Rule};
use bowerbird_script::{Script, ScriptHost};
use serde::Deserialize;
use serde_json::Value;

/// The entry function gets the Candidate and returns `#{ verdict, score, reason }`.
pub(crate) struct ScriptRule {
    host: Arc<ScriptHost>,
    script: Script,
    function: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: String,
    #[serde(default = "default_function")]
    function: String,
}

fn default_function() -> String {
    "decide".to_owned()
}

impl ScriptRule {
    pub(crate) const NAME: &'static str = "script";

    pub(crate) fn new(arguments: &Value, host: &Arc<ScriptHost>) -> Result<Self, String> {
        let arguments: Arguments =
            serde_json::from_value(arguments.clone()).map_err(|error| error.to_string())?;
        let script = host
            .compile(&arguments.source)
            .map_err(|error| error.to_string())?;
        let defined = script
            .functions()
            .iter()
            .any(|f| f.name == arguments.function && f.params.len() == 1);
        if !defined {
            return Err(format!(
                "the script defines no `{}(candidate)`",
                arguments.function
            ));
        }
        Ok(Self {
            host: Arc::clone(host),
            script,
            function: arguments.function,
        })
    }
}

impl Rule for ScriptRule {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        Ok(self.host.call(&self.script, &self.function, candidate)?)
    }
}
