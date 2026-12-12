//! The CLI surface. Besides `serve` and `mcp`, every registered operation is a subcommand,
//! generated from its input schema: top-level properties become `--flags`, anything
//! nested goes through `--json`. A secret input (`writeOnly` in the schema) is never a
//! flag, which `ps` and shell history would show: it comes from `--<input>-stdin` or
//! `BOWERBIRD_<INPUT>`.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, anyhow, bail};
use bowerbird_core::date::PlaygroundClock;
use bowerbird_core::{CallContext, Caller, OperationSpec, Registry};
use bowerbird_observability::{Observability, ObservabilitySettings};
use bowerbird_settings::{DEFAULT_FILE, Settings};
use clap::{Arg, ArgAction, ArgMatches, Command};
use serde_json::{Map, Value, json};

use crate::serve::ServeSettings;

const SERVE: &str = "serve";
const MCP: &str = "mcp";
const BACKUP_CHECK: &str = "backup-check";
const PATH: &str = "path";
const JSON: &str = "json";
const SERVER: &str = "server";
const SETTINGS: &str = "settings";
const SET: &str = "set";
const SETTINGS_ENV: &str = "BOWERBIRD_SETTINGS";
const SETTINGS_SCHEMA: &str = "settings-schema";
const PLAYGROUND_CLOCK: &str = "playground-clock";
/// The Token `--server` calls send.
const TOKEN_ENV: &str = "BOWERBIRD_TOKEN";
/// Flags every operation subcommand already has, so no input property may become one.
const RESERVED_FLAGS: [&str; 5] = ["help", JSON, SERVER, SETTINGS, SET];
const RESERVED_SUBCOMMANDS: [&str; 4] = ["help", SERVE, MCP, BACKUP_CHECK];
const RESERVED_ENV: [&str; 3] = [SETTINGS_ENV, SERVER_ENV, TOKEN_ENV];
const SERVER_ENV: &str = "BOWERBIRD_SERVER";

pub async fn run() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let (file, flags) = settings_args(&args);
    // Before anything reads the time. Clap accepts the flag on `serve` alone.
    if let Some(clock) = playground_clock(&args)? {
        bowerbird_core::date::set_playground_clock(clock);
    }
    // Claiming a section resolves its secrets, which reads files: all of it is blocking.
    let loaded =
        tokio::task::spawn_blocking(move || Loaded::new(Settings::load(file.as_deref(), &flags)?))
            .await?;
    let Loaded {
        observability,
        serve: serve_settings,
        app:
            crate::App {
                registry,
                auth,
                events,
                engine,
                housekeeping,
                store,
            },
    } = match loaded {
        Ok(loaded) => loaded,
        // The schema depends only on types, so defaults serve it: an agent needs it to
        // repair the file that just failed.
        Err(error) => {
            let Ok(Ok(defaults)) =
                tokio::task::spawn_blocking(|| Loaded::new(Settings::defaults()?)).await
            else {
                return Err(error);
            };
            let wanted = command(&defaults.app.registry)
                .ok()
                .and_then(|command| command.try_get_matches_from(&args).ok())
                .and_then(|matches| matches.subcommand_name().map(str::to_owned));
            if wanted.as_deref() != Some(SETTINGS_SCHEMA) {
                return Err(error);
            }
            defaults
        }
    };
    // Lives until `run` returns: dropping it flushes pending error reports.
    let observability = Observability::init(&observability)?;
    let matches = command(&registry)?.get_matches_from(args);
    let registry = Arc::new(registry);
    let Some((subcommand, sub)) = matches.subcommand() else {
        bail!("no subcommand");
    };
    match subcommand {
        SERVE => {
            if let Some(clock) = bowerbird_core::date::playground_clock() {
                tracing::warn!(
                    rate = clock.rate,
                    since = clock.since,
                    "Playground clock: time runs fast; never for a real library"
                );
            }
            crate::serve::serve(
                registry,
                auth,
                store,
                &events,
                &crate::serve::Workers {
                    engine,
                    housekeeping,
                },
                serve_settings,
                &observability,
            )
            .await
        }
        MCP => Ok(bowerbird_mcp::McpServer::new(registry)
            .serve_stdio()
            .await?),
        BACKUP_CHECK => {
            let path = sub
                .get_one::<PathBuf>(PATH)
                .cloned()
                .context("a path is required")?;
            let known = store.known_migrations();
            let checked =
                tokio::task::spawn_blocking(move || bowerbird_store::backup::check(&path, &known))
                    .await??;
            println!("{}", serde_json::to_string_pretty(&checked)?);
            Ok(())
        }
        operation => {
            let name = operation.replace('-', "_");
            let spec = registry
                .get(&name)
                .with_context(|| format!("no operation named {name}"))?;
            let args = arguments(spec, sub).await?;
            let output = match sub.get_one::<String>(SERVER) {
                Some(server) => call_remote(server, &name, &args).await?,
                None => {
                    let context = CallContext {
                        caller: Caller::Local,
                    };
                    // Same envelope REST returns, so `--server` doesn't change what a failure looks like.
                    registry
                        .call(context, &name, args)
                        .await
                        .map_err(|error| anyhow!("{}", json!({ "error": error })))?
                }
            };
            println!("{}", serde_json::to_string_pretty(&output)?);
            Ok(())
        }
    }
}

pub(crate) struct Loaded {
    observability: ObservabilitySettings,
    serve: ServeSettings,
    pub(crate) app: crate::App,
}

impl Loaded {
    pub(crate) fn new(mut settings: Settings) -> anyhow::Result<Self> {
        Ok(Self {
            observability: settings.section()?,
            serve: settings.section()?,
            app: crate::app(settings)?,
        })
    }
}

/// `--settings` and `--set`, read before clap: settings decide which operations exist, and
/// those decide the full command. Clap parses them again for help and validation.
fn settings_args(args: &[String]) -> (Option<PathBuf>, Vec<String>) {
    let mut file = std::env::var_os(SETTINGS_ENV).map(PathBuf::from);
    let mut flags = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        let Some(rest) = arg.strip_prefix("--") else {
            continue;
        };
        let (name, inline) = match rest.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (rest, None),
        };
        if name != SETTINGS && name != SET {
            continue;
        }
        let Some(value) = inline.or_else(|| args.next().cloned()) else {
            continue;
        };
        if name == SETTINGS {
            file = Some(PathBuf::from(value));
        } else {
            flags.push(value);
        }
    }
    (file, flags)
}

/// The first word after the binary that is not a global flag or its value.
fn subcommand(args: &[String]) -> Option<&str> {
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.strip_prefix("--") {
            Some(name) if name == SETTINGS || name == SET => {
                args.next();
            }
            Some(_) => {}
            None => return Some(arg),
        }
    }
    None
}

/// Only on `serve`: any other subcommand would open the real store on the fast clock
/// before clap refused the flag.
fn playground_clock(args: &[String]) -> anyhow::Result<Option<PlaygroundClock>> {
    let flag = format!("--{PLAYGROUND_CLOCK}");
    if subcommand(args) != Some(SERVE) {
        return Ok(None);
    }
    let mut args = args.iter().take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let value = match arg.strip_prefix(&flag) {
            Some("") => args.next().map(String::as_str),
            Some(rest) if rest.starts_with('=') => rest.strip_prefix('='),
            _ => continue,
        };
        let value = value.with_context(|| format!("{flag} takes RATE@SINCE"))?;
        return Ok(Some(
            value.parse().map_err(|error| anyhow!("{flag}: {error}"))?,
        ));
    }
    Ok(None)
}

fn command(registry: &Registry) -> anyhow::Result<Command> {
    let mut command = Command::new("bowerbird")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Finds, fetches and files media.")
        .subcommand_required(true)
        .arg(
            Arg::new(SETTINGS)
                .long(SETTINGS)
                .global(true)
                .env(SETTINGS_ENV)
                .value_name("FILE")
                .help(format!(
                    "Settings file [default: {DEFAULT_FILE} if present]"
                )),
        )
        .arg(
            Arg::new(SET)
                .long(SET)
                .global(true)
                .action(ArgAction::Append)
                .value_name("KEY=VALUE")
                .help("Override one setting, e.g. serve.listen=0.0.0.0:7979; wins over the file and BOWERBIRD_<SECTION>__<KEY>"),
        )
        .subcommand(
            Command::new(SERVE)
                .about("Serve REST and MCP over HTTP")
                .arg(
                    Arg::new(PLAYGROUND_CLOCK)
                        .long(PLAYGROUND_CLOCK)
                        .value_name("RATE@SINCE")
                        .hide(true)
                        .help("Playground only: time runs RATE times real time from SINCE (Unix seconds), SQL's included; give the Stubs the same"),
                ),
        )
        .subcommand(Command::new(MCP).about("Serve MCP over stdio"))
        .subcommand(
            Command::new(BACKUP_CHECK)
                .about(
                    "Check a Backup before restoring it: opens it read-only, checks its \
                     integrity and that this binary can run its schema, and counts what it holds",
                )
                .arg(
                    Arg::new(PATH)
                        .required(true)
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("A Backup's folder, or its bowerbird.db"),
                ),
        );
    for spec in registry.iter() {
        command = command.subcommand(operation_command(spec)?);
    }
    Ok(command)
}

fn operation_command(spec: &OperationSpec) -> anyhow::Result<Command> {
    let subcommand = spec.name.replace('_', "-");
    if RESERVED_SUBCOMMANDS.contains(&subcommand.as_str()) {
        bail!(
            "operation {} collides with the CLI's {subcommand} subcommand; rename it",
            spec.name
        );
    }
    let mut command = Command::new(subcommand)
        .about(spec.description)
        .arg(
            Arg::new(JSON)
                .long(JSON)
                .value_name("OBJECT")
                .help("Arguments as one JSON object; flags override its fields"),
        )
        .arg(
            Arg::new(SERVER)
                .long(SERVER)
                .env(SERVER_ENV)
                .help("Call the operation on a running server (base URL) instead of in-process"),
        );
    for (name, schema) in properties(spec) {
        let flag = name.replace('_', "-");
        if RESERVED_FLAGS.contains(&flag.as_str()) {
            bail!(
                "operation {}: input {name} collides with the CLI's --{flag}; rename the input",
                spec.name
            );
        }
        let help = schema
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if is_secret(schema) {
            let env = secret_env(name);
            if RESERVED_ENV.contains(&env.as_str()) {
                bail!(
                    "operation {}: secret input {name} collides with the CLI's {env}; rename the input",
                    spec.name
                );
            }
            command = command.arg(
                Arg::new(name.clone())
                    .long(format!("{flag}-stdin"))
                    .action(ArgAction::SetTrue)
                    .help(format!("Read {name} from stdin, or set {env}. {help}")),
            );
        } else {
            command = command.arg(Arg::new(name.clone()).long(flag).help(help.to_owned()));
        }
    }
    Ok(command)
}

fn properties(spec: &OperationSpec) -> impl Iterator<Item = (&String, &Value)> {
    spec.input_schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

fn is_secret(schema: &Value) -> bool {
    schema.get("writeOnly") == Some(&Value::Bool(true))
}

fn secret_env(name: &str) -> String {
    format!("BOWERBIRD_{}", name.to_ascii_uppercase())
}

async fn arguments(spec: &OperationSpec, matches: &ArgMatches) -> anyhow::Result<Value> {
    let mut object = match matches.get_one::<String>("json") {
        Some(json) => match serde_json::from_str(json).context("--json")? {
            Value::Object(object) => object,
            _ => bail!("--json must be a JSON object"),
        },
        None => Map::new(),
    };
    for (name, schema) in properties(spec) {
        if is_secret(schema) {
            if object.contains_key(name) {
                bail!(
                    "{name} is secret: pass it with --{}-stdin or {}, not --json",
                    name.replace('_', "-"),
                    secret_env(name)
                );
            }
            let value = if matches.get_flag(name) {
                Some(read_stdin_line().await?)
            } else {
                std::env::var(secret_env(name)).ok()
            };
            if let Some(value) = value {
                object.insert(name.clone(), Value::String(value));
            }
        } else if let Some(raw) = matches.get_one::<String>(name) {
            object.insert(name.clone(), flag_value(schema, raw));
        }
    }
    Ok(Value::Object(object))
}

/// One line, without its line ending, so `echo secret |` works.
async fn read_stdin_line() -> anyhow::Result<String> {
    let line = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    })
    .await?
    .context("reading stdin")?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// A flag is a string unless its schema says otherwise, so `--name 5` stays `"5"`.
fn flag_value(schema: &Value, raw: &str) -> Value {
    let is_string = match schema.get("type") {
        Some(Value::String(t)) => t == "string",
        Some(Value::Array(types)) => types.iter().any(|t| t == "string"),
        _ => false,
    };
    if is_string {
        return Value::String(raw.to_owned());
    }
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

async fn call_remote(server: &str, name: &str, args: &Value) -> anyhow::Result<Value> {
    let url = format!(
        "{}{}/{name}",
        server.trim_end_matches('/'),
        bowerbird_rest::OPERATIONS_PATH
    );
    let mut request = bowerbird_http::client_builder()?
        .build()?
        .post(&url)
        .json(args);
    // An environment variable, not a flag: flags show up in `ps` and shell history.
    if let Ok(token) = std::env::var(TOKEN_ENV) {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .with_context(|| format!("POST {url}"))?;
    let status = response.status();
    if !status.is_success() {
        // Our errors are already the `{"error": …}` envelope; anything else (a proxy's
        // HTML, axum's plain-text 405) keeps the status so it stays diagnosable.
        let body = response.text().await.unwrap_or_default();
        if serde_json::from_str::<Value>(&body).is_ok_and(|value| value.get("error").is_some()) {
            bail!("{body}");
        }
        bail!("{status}: {body}");
    }
    response.json().await.context("reading response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_values_follow_the_schema_type() {
        assert_eq!(flag_value(&json!({"type": "string"}), "5"), json!("5"));
        assert_eq!(
            flag_value(&json!({"type": ["string", "null"]}), "true"),
            json!("true")
        );
        assert_eq!(flag_value(&json!({"type": "integer"}), "5"), json!(5));
        assert_eq!(flag_value(&json!({"type": "boolean"}), "true"), json!(true));
        assert_eq!(flag_value(&json!({}), "abc"), json!("abc"));
    }

    #[test]
    fn the_playground_clock_flag_counts_on_serve_alone() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            playground_clock(&args).map(|clock| clock.map(|clock| clock.rate))
        };
        let on_serve = [
            "bowerbird",
            "--set",
            "a=b",
            "serve",
            "--playground-clock=2@0",
        ];
        assert_eq!(parse(&on_serve).unwrap(), Some(2.0));
        let spaced = ["bowerbird", "serve", "--playground-clock", "3@0"];
        assert_eq!(parse(&spaced).unwrap(), Some(3.0));
        let elsewhere = ["bowerbird", "backup-check", "--playground-clock=2@0", "x"];
        assert_eq!(parse(&elsewhere).unwrap(), None);
        let longer = ["bowerbird", "serve", "--playground-clockX"];
        assert_eq!(parse(&longer).unwrap(), None);
        assert!(parse(&["bowerbird", "serve", "--playground-clock=0@0"]).is_err());
    }

    #[test]
    fn every_operation_is_a_subcommand() {
        let registry = crate::app(Settings::defaults().unwrap()).unwrap().registry;
        command(&registry).unwrap().debug_assert();
        let matches = command(&registry).unwrap().get_matches_from([
            "bowerbird",
            "system-info",
            "--set",
            "serve.listen=[::]:1",
        ]);
        assert_eq!(matches.subcommand_name(), Some("system-info"));
    }

    #[test]
    fn settings_args_are_read_before_clap() {
        let args: Vec<String> = ["bowerbird", "--set=a.b=1", "serve", "--settings", "x.yaml"]
            .map(String::from)
            .to_vec();
        let (file, flags) = settings_args(&args);
        assert_eq!(file, Some(PathBuf::from("x.yaml")));
        assert_eq!(flags, ["a.b=1"]);
    }

    #[test]
    fn inputs_may_not_shadow_built_in_flags() {
        use bowerbird_core::{Operation, OperationError};

        #[derive(serde::Deserialize, schemars::JsonSchema)]
        struct Input {
            #[expect(dead_code, reason = "only its schema matters")]
            json: String,
        }
        struct Shadow;
        impl Operation for Shadow {
            const NAME: &'static str = "shadow";
            const DESCRIPTION: &'static str = "";
            type Input = Input;
            type Output = ();
            async fn call(&self, _: CallContext, _: Input) -> Result<(), OperationError> {
                Ok(())
            }
        }
        let mut registry = Registry::default();
        registry.register(Shadow).unwrap();
        let error = command(&registry).unwrap_err().to_string();
        assert!(error.contains("--json"), "{error}");
    }

    #[tokio::test]
    async fn a_secret_input_is_refused_in_json() {
        use bowerbird_core::{Operation, OperationError};

        #[derive(serde::Deserialize, schemars::JsonSchema)]
        struct Input {
            #[expect(dead_code, reason = "only its schema matters")]
            #[schemars(extend("writeOnly" = true))]
            api_key: String,
        }
        struct Login;
        impl Operation for Login {
            const NAME: &'static str = "login";
            const DESCRIPTION: &'static str = "";
            type Input = Input;
            type Output = ();
            async fn call(&self, _: CallContext, _: Input) -> Result<(), OperationError> {
                Ok(())
            }
        }
        let mut registry = Registry::default();
        registry.register(Login).unwrap();
        let command = command(&registry).unwrap();
        assert!(
            command
                .clone()
                .try_get_matches_from(["bowerbird", "login", "--api-key", "x"])
                .is_err()
        );
        let matches =
            command.get_matches_from(["bowerbird", "login", "--json", r#"{"api_key": "x"}"#]);
        let spec = registry.get("login").unwrap();
        let error = arguments(spec, matches.subcommand_matches("login").unwrap())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("--api-key-stdin"), "{error}");
    }
}
