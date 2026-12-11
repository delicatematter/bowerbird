use std::cell::Cell;
use std::time::{Duration, Instant};

use rhai::module_resolvers::DummyModuleResolver;
use rhai::{AST, CallFnOptions, Dynamic, Engine, Scope};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{ScriptError, ScriptErrorKind};
use crate::script_settings::ScriptSettings;

thread_local! {
    /// The running call's deadline. Rhai's progress callback gets only the operation count, so
    /// a per-call deadline has to reach it out of band; a call runs on one thread throughout.
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Restores the previous deadline on drop, so a panicking host function cannot leave it stale.
struct DeadlineGuard(Option<Instant>);

impl DeadlineGuard {
    fn set(deadline: Instant) -> Self {
        Self(DEADLINE.replace(Some(deadline)))
    }
}

impl Drop for DeadlineGuard {
    fn drop(&mut self) {
        DEADLINE.set(self.0);
    }
}

/// Reading the clock on every operation would cost more than the script itself.
const CLOCK_EVERY_OPERATIONS: u64 = 1024;

/// A compiled Script. Compile once, call many times.
#[derive(Debug, Clone)]
pub struct Script {
    ast: AST,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ScriptFunction {
    pub name: String,
    pub params: Vec<String>,
}

impl Script {
    pub fn functions(&self) -> Vec<ScriptFunction> {
        self.ast
            .iter_functions()
            .map(|function| ScriptFunction {
                name: function.name.to_owned(),
                params: function.params.iter().map(|&p| p.to_owned()).collect(),
            })
            .collect()
    }
}

/// Compiles and runs Scripts under [`ScriptSettings`]. Scripts get no I/O: no modules, no
/// `eval`, `print` goes to the log; anything else is a host function added through
/// [`ScriptHost::engine_mut`] before the host is shared.
#[derive(Debug)]
pub struct ScriptHost {
    engine: Engine,
    settings: ScriptSettings,
}

impl ScriptHost {
    pub fn new(settings: ScriptSettings) -> Self {
        let mut engine = Engine::new();
        // Rhai reads 0 as unlimited; here every limit holds, so 0 becomes the tightest value.
        engine
            .set_max_operations(settings.max_operations.max(1))
            .set_max_call_levels(settings.max_call_depth.max(1))
            .set_max_expr_depths(
                settings.max_expression_depth.max(1),
                settings.max_expression_depth.max(1),
            )
            .set_max_string_size(settings.max_string_size.max(1))
            .set_max_array_size(settings.max_array_size.max(1))
            .set_max_map_size(settings.max_map_size.max(1))
            .set_max_modules(0)
            .set_module_resolver(DummyModuleResolver::new())
            .disable_symbol("eval")
            .on_print(|text| tracing::debug!(target: "script", "{text}"))
            .on_debug(|text, source, position| {
                tracing::debug!(target: "script", ?source, %position, "{text}");
            })
            .on_progress(|operations| {
                if operations % CLOCK_EVERY_OPERATIONS != 0 {
                    return None;
                }
                match DEADLINE.get() {
                    Some(deadline) if Instant::now() >= deadline => Some(Dynamic::UNIT),
                    _ => None,
                }
            });
        Self { engine, settings }
    }

    /// For registering host functions. Everything registered here is reachable by every Script.
    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    pub fn settings(&self) -> &ScriptSettings {
        &self.settings
    }

    pub fn compile(&self, source: &str) -> Result<Script, ScriptError> {
        let ast = self
            .engine
            .compile(source)
            .map_err(|error| ScriptError::from_parse(&error))?;
        Ok(Script { ast })
    }

    /// Calls `function(input)` in `script` and reads its return value as `O`. CPU-bound up to
    /// the wall-time limit: from async code, run it in `spawn_blocking`.
    pub fn call<I, O>(&self, script: &Script, function: &str, input: &I) -> Result<O, ScriptError>
    where
        I: Serialize + ?Sized,
        O: DeserializeOwned,
    {
        let input = rhai::serde::to_dynamic(input)
            .map_err(|error| ScriptError::new(ScriptErrorKind::Input, error.to_string()))?;
        if let Err(error) = self.engine.ensure_data_size_within_limits(&input) {
            return Err(ScriptError::new(
                ScriptErrorKind::Input,
                format!("input: {error}"),
            ));
        }
        let deadline = Instant::now() + Duration::from_millis(self.settings.max_wall_time_ms);
        let guard = DeadlineGuard::set(deadline);
        // Top-level statements are not re-run per call: the entry function is the contract.
        let options = CallFnOptions::new().eval_ast(false);
        let result = self.engine.call_fn_with_options::<Dynamic>(
            options,
            &mut Scope::new(),
            &script.ast,
            function,
            (input,),
        );
        drop(guard);
        let output = result
            .map_err(|error| ScriptError::from_eval(*error, self.settings.max_wall_time_ms))?;
        // Rhai skips the size check on `map[key] = value` and on return values, so a map can
        // outgrow its limit inside a call; this keeps it from reaching the host.
        self.engine
            .ensure_data_size_within_limits(&output)
            .map_err(|error| ScriptError::from_eval(*error, self.settings.max_wall_time_ms))?;
        rhai::serde::from_dynamic(&output).map_err(|error| {
            ScriptError::new(
                ScriptErrorKind::Output,
                format!("{function} returned {}: {error}", output.type_name()),
            )
        })
    }
}
