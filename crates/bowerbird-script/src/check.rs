use std::sync::Arc;

use bowerbird_core::{CallContext, ErrorKind, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ScriptError;
use crate::host::{ScriptFunction, ScriptHost};

/// The host every Script runs on, so a check sees production's limits and host functions.
pub fn register(registry: &mut Registry, host: &Arc<ScriptHost>) -> Result<(), RegistryError> {
    registry.register(ScriptCheck {
        host: Arc::clone(host),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScriptCheckInput {
    /// Rhai source.
    pub source: String,
    /// Run one function on sample input under the same limits as production.
    #[serde(default)]
    pub call: Option<ScriptCheckCall>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScriptCheckCall {
    /// A function defined in the script with one parameter.
    pub function: String,
    pub input: Value,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptCheckOutput {
    /// Absent: the script compiled and any `call` returned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ScriptError>,
    pub functions: Vec<ScriptFunction>,
    /// What `call.function` returned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
}

/// A script failure is this operation's normal answer, so it comes back in the output, not as an
/// `OperationError`.
pub struct ScriptCheck {
    host: Arc<ScriptHost>,
}

impl Operation for ScriptCheck {
    const NAME: &'static str = "script_check";
    const DESCRIPTION: &'static str = "Compile an Adapter's Script, its Rhai `source`, and list its \
        functions; optionally run one function on sample input under the Script limits. Errors \
        carry line and column.";
    const READ_ONLY: bool = true;
    type Input = ScriptCheckInput;
    type Output = ScriptCheckOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ScriptCheckInput,
    ) -> Result<ScriptCheckOutput, OperationError> {
        let host = Arc::clone(&self.host);
        tokio::task::spawn_blocking(move || check(&host, &input))
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
    }
}

fn check(host: &ScriptHost, input: &ScriptCheckInput) -> ScriptCheckOutput {
    let script = match host.compile(&input.source) {
        Ok(script) => script,
        Err(error) => {
            return ScriptCheckOutput {
                error: Some(error),
                functions: Vec::new(),
                output: None,
            };
        }
    };
    let functions = script.functions();
    let (output, error) = match &input.call {
        None => (None, None),
        Some(call) => match host.call::<Value, Value>(&script, &call.function, &call.input) {
            Ok(output) => (Some(output), None),
            Err(error) => (None, Some(error)),
        },
    };
    ScriptCheckOutput {
        error,
        functions,
        output,
    }
}
