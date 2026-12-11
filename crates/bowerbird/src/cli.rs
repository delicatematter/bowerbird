//! The CLI surface. Besides `serve` and `mcp`, every registered operation is a subcommand,
//! generated from its input schema: top-level properties become `--flags`, anything
//! nested goes through `--json`.

use std::sync::Arc;

use anyhow::{Context as _, anyhow, bail};
use bowerbird_core::{CallContext, Caller, OperationSpec, Registry};
use clap::{Arg, ArgMatches, Command};
use serde_json::{Map, Value, json};

const SERVE: &str = "serve";
const MCP: &str = "mcp";

pub async fn run(registry: Registry) -> anyhow::Result<()> {
    let matches = command(&registry).get_matches();
    let registry = Arc::new(registry);
    let Some((subcommand, sub)) = matches.subcommand() else {
        bail!("no subcommand");
    };
    match subcommand {
        SERVE => {
            let listen = sub
                .get_one::<String>("listen")
                .context("--listen has a default")?;
            crate::serve::serve(registry, listen).await
        }
        MCP => Ok(bowerbird_mcp::McpServer::new(registry)
            .serve_stdio()
            .await?),
        operation => {
            let name = operation.replace('-', "_");
            let spec = registry
                .get(&name)
                .with_context(|| format!("no operation named {name}"))?;
            let args = arguments(spec, sub)?;
            let output = match sub.get_one::<String>("server") {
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

fn command(registry: &Registry) -> Command {
    let mut command = Command::new("bowerbird")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Finds, fetches and files media.")
        .subcommand_required(true)
        .subcommand(
            Command::new(SERVE)
                .about("Serve REST and MCP over HTTP")
                .arg(
                    Arg::new("listen")
                        .long("listen")
                        .env("BOWERBIRD_LISTEN")
                        .default_value("127.0.0.1:7979"),
                ),
        )
        .subcommand(Command::new(MCP).about("Serve MCP over stdio"));
    for spec in registry.iter() {
        command = command.subcommand(operation_command(spec));
    }
    command
}

fn operation_command(spec: &OperationSpec) -> Command {
    let mut command = Command::new(spec.name.replace('_', "-"))
        .about(spec.description)
        .arg(
            Arg::new("json")
                .long("json")
                .value_name("OBJECT")
                .help("Arguments as one JSON object; flags override its fields"),
        )
        .arg(
            Arg::new("server")
                .long("server")
                .env("BOWERBIRD_SERVER")
                .help("Call the operation on a running server (base URL) instead of in-process"),
        );
    for (name, schema) in properties(spec) {
        let help = schema
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        command = command.arg(
            Arg::new(name.clone())
                .long(name.replace('_', "-"))
                .help(help),
        );
    }
    command
}

fn properties(spec: &OperationSpec) -> impl Iterator<Item = (&String, &Value)> {
    spec.input_schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

fn arguments(spec: &OperationSpec, matches: &ArgMatches) -> anyhow::Result<Value> {
    let mut object = match matches.get_one::<String>("json") {
        Some(json) => match serde_json::from_str(json).context("--json")? {
            Value::Object(object) => object,
            _ => bail!("--json must be a JSON object"),
        },
        None => Map::new(),
    };
    for (name, schema) in properties(spec) {
        if let Some(raw) = matches.get_one::<String>(name) {
            object.insert(name.clone(), flag_value(schema, raw));
        }
    }
    Ok(Value::Object(object))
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
    let response = bowerbird_http::client_builder()?
        .build()?
        .post(&url)
        .json(args)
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
    fn every_operation_is_a_subcommand() {
        let registry = crate::registry().unwrap();
        command(&registry).debug_assert();
        let matches = command(&registry).get_matches_from(["bowerbird", "system-info"]);
        assert_eq!(matches.subcommand_name(), Some("system-info"));
    }
}
