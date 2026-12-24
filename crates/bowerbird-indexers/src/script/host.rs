use std::cell::Cell;
use std::time::Instant;

use rhai::module_resolvers::DummyModuleResolver;
use rhai::{
    AST, Array, CallFnOptions, Dynamic, Engine, EvalAltResult, ImmutableString, Map,
    NativeCallContext, Position, Scope,
};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::script::error::{ScriptError, ScriptErrorKind};
use crate::script::script_limits::ScriptLimits;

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

/// Ends the running call once it is past its deadline. For a host function that may work long:
/// Rhai checks only between operations.
pub(crate) fn check_deadline() -> Result<(), Box<EvalAltResult>> {
    match DEADLINE.get() {
        Some(deadline) if Instant::now() >= deadline => {
            Err(EvalAltResult::ErrorTerminated(Dynamic::UNIT, Position::NONE).into())
        }
        _ => Ok(()),
    }
}

/// A host function's text would pass the string limit. Rhai measures a value only once it is made.
pub(crate) fn too_long() -> Box<EvalAltResult> {
    EvalAltResult::ErrorDataTooLarge("Length of string".to_owned(), Position::NONE).into()
}

/// Rhai's `replace`, measured before the text is made.
fn replace(
    engine: &Engine,
    text: &mut ImmutableString,
    find: &str,
    with: &str,
) -> Result<(), Box<EvalAltResult>> {
    if text.is_empty() {
        return Ok(());
    }
    let found = text.matches(find).count();
    let size = (text.len() - found * find.len()).saturating_add(found.saturating_mul(with.len()));
    if size > engine.max_string_size() {
        return Err(too_long());
    }
    *text = text.replace(find, with).into();
    Ok(())
}

/// Rhai's `to_json`, its map measured before the text is made.
fn to_json(engine: &Engine, map: Map) -> Result<String, Box<EvalAltResult>> {
    let map = Dynamic::from_map(map);
    engine.ensure_data_size_within_limits(&map)?;
    Ok(rhai::format_map_as_json(&map.cast::<Map>()))
}

/// Rhai walks and drops a value by recursion, and none of its limits bounds how deep a Script
/// nests one. The deepest tried under the default `max_operations` fit in 32 MiB; the rest is
/// margin. Memory backs only the pages touched.
const STACK_BYTES: usize = 256 * 1024 * 1024;

/// Levels of arrays and maps a Script may return or throw: as many as `parse_json` reads.
/// The host handles the value on an ordinary stack.
pub(super) const MAX_VALUE_DEPTH: usize = 128;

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

/// Compiles and runs Scripts under [`ScriptLimits`]. Scripts get no I/O: no modules, no
/// `eval`, `print` goes to the log; anything else is a host function added through
/// [`ScriptHost::engine_mut`] before the host is shared.
#[derive(Debug)]
pub struct ScriptHost {
    engine: Engine,
    limits: ScriptLimits,
}

impl ScriptHost {
    pub fn new(limits: ScriptLimits) -> Self {
        let mut engine = Engine::new();
        // Rhai reads 0 as unlimited; here every limit holds, so 0 becomes the tightest value.
        engine
            .set_max_operations(limits.max_operations.max(1))
            .set_max_call_levels(limits.max_call_depth.max(1))
            .set_max_expr_depths(
                limits.max_expression_depth.max(1),
                limits.max_expression_depth.max(1),
            )
            .set_max_string_size(limits.string_bytes().max(1))
            .set_max_array_size(limits.max_array_size.max(1))
            .set_max_map_size(limits.max_map_size.max(1))
            .set_max_modules(0)
            .set_module_resolver(DummyModuleResolver::new())
            .disable_symbol("eval")
            .on_print(|text| tracing::debug!("{text}"))
            .on_debug(|text, source, position| {
                tracing::debug!(?source, %position, "{text}");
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
        // Rhai's own, which `disable_symbol` does not reach: a sleep outlasts the wall-time
        // limit, and no Script reads the clock.
        engine
            .register_fn("sleep", |_: rhai::INT| unavailable("sleep"))
            .register_fn("sleep", |_: rhai::FLOAT| unavailable("sleep"))
            .register_fn("timestamp", || unavailable("timestamp"));
        // Rhai's own again, which make their text before it is measured.
        engine
            .register_fn(
                "replace",
                |context: NativeCallContext, text: &mut ImmutableString, find: &str, with: &str| {
                    replace(context.engine(), text, find, with)
                },
            )
            .register_fn(
                "replace",
                |context: NativeCallContext, text: &mut ImmutableString, find: &str, with: char| {
                    replace(context.engine(), text, find, &with.to_string())
                },
            )
            .register_fn(
                "replace",
                |context: NativeCallContext, text: &mut ImmutableString, find: char, with: &str| {
                    replace(context.engine(), text, &find.to_string(), with)
                },
            )
            .register_fn("to_json", |context: NativeCallContext, map: Map| {
                to_json(context.engine(), map)
            });
        Self { engine, limits }
    }

    /// For registering host functions. Everything registered here is reachable by every Script.
    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    pub fn limits(&self) -> &ScriptLimits {
        &self.limits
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
        O: DeserializeOwned + Send,
    {
        let input = rhai::serde::to_dynamic(input)
            .map_err(|error| ScriptError::new(ScriptErrorKind::Input, error.to_string()))?;
        if let Err(error) = self.engine.ensure_data_size_within_limits(&input) {
            return Err(ScriptError::new(
                ScriptErrorKind::Input,
                format!("input: {error}"),
            ));
        }
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("script".to_owned())
                .stack_size(STACK_BYTES)
                .spawn_scoped(scope, || self.run(script, function, input))
                .map_err(|error| {
                    ScriptError::new(ScriptErrorKind::Input, format!("no thread for it: {error}"))
                })?
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }

    /// [`ScriptHost::call`] on its own thread, which every value the Script made dies on.
    fn run<O: DeserializeOwned>(
        &self,
        script: &Script,
        function: &str,
        input: Dynamic,
    ) -> Result<O, ScriptError> {
        let deadline = Instant::now() + self.limits.max_wall_time.to_std();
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
        let output =
            result.map_err(|error| ScriptError::from_eval(*error, self.limits.max_wall_time))?;
        if nests_deeper(&output, MAX_VALUE_DEPTH) {
            return Err(ScriptError::new(
                ScriptErrorKind::Limit,
                format!("{function} returned a value nested deeper than {MAX_VALUE_DEPTH}"),
            ));
        }
        // Rhai skips the size check on `map[key] = value` and on return values, so a map can
        // outgrow its limit inside a call; this keeps it from reaching the host.
        self.engine
            .ensure_data_size_within_limits(&output)
            .map_err(|error| ScriptError::from_eval(*error, self.limits.max_wall_time))?;
        rhai::serde::from_dynamic(&output).map_err(|error| {
            ScriptError::new(
                ScriptErrorKind::Output,
                format!("{function} returned {}: {error}", output.type_name()),
            )
        })
    }
}

fn unavailable(name: &str) -> Result<(), Box<EvalAltResult>> {
    Err(format!("{name} is not available to a Script").into())
}

/// Whether arrays and maps nest more than `levels` deep in `value`.
pub(super) fn nests_deeper(value: &Dynamic, levels: usize) -> bool {
    let deeper = |inner: &Dynamic| match levels.checked_sub(1) {
        Some(left) => nests_deeper(inner, left),
        None => true,
    };
    if let Some(array) = value.read_lock::<Array>() {
        array.iter().any(deeper)
    } else if let Some(map) = value.read_lock::<Map>() {
        map.values().any(deeper)
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Called apart from Rhai, which refuses the same texts, but only once they are made.
    #[test]
    fn a_text_past_the_size_limit_is_refused_before_it_is_made() {
        let mut engine = Engine::new();
        engine.set_max_string_size(100);
        let sixty = || ImmutableString::from("a".repeat(60));
        for (find, with, fits) in [
            ("", "b", false),
            ("a", "bb", false),
            ("a", "b", true),
            ("aa", "bbb", true),
            ("x", "bbb", true),
        ] {
            let mut text = sixty();
            let done = replace(&engine, &mut text, find, with).is_ok();
            assert_eq!(done, fits, "{find:?} with {with:?}");
        }
        let map = |names: &[&str]| -> Map {
            (names.iter())
                .map(|name| ((*name).into(), sixty().into()))
                .collect()
        };
        assert!(to_json(&engine, map(&["a"])).is_ok());
        assert!(to_json(&engine, map(&["a", "b"])).is_err());
    }
}
