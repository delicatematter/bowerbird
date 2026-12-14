use std::time::{Duration, Instant};

use bowerbird_core::{CallContext, Caller, Operation, Registry, Size, Span};
use bowerbird_script::{ScriptCheck, ScriptError, ScriptErrorKind, ScriptHost, ScriptLimits};
use serde::Deserialize;
use serde_json::{Value, json};

fn host() -> ScriptHost {
    ScriptHost::new(ScriptLimits::default())
}

fn run(host: &ScriptHost, source: &str, input: Value) -> Result<Value, ScriptError> {
    let script = host.compile(source)?;
    host.call(&script, "main", &input)
}

#[allow(
    clippy::expect_used,
    reason = "clippy does not see a helper as test code"
)]
fn limit_error(host: &ScriptHost, source: &str) -> ScriptError {
    let error = run(host, source, json!(null)).expect_err("the script must be stopped");
    assert_eq!(error.kind, ScriptErrorKind::Limit, "{error:?}");
    error
}

#[derive(Debug, Deserialize, PartialEq)]
struct Record {
    title: String,
    size: i64,
    seeders: i64,
}

#[test]
fn turns_a_json_blob_into_records() {
    let host = host();
    let script = host
        .compile(
            r#"
            fn main(response) {
                let records = [];
                for item in response.results {
                    if item.seeders > 0 {
                        records.push(#{ title: item.name, size: item.bytes, seeders: item.seeders });
                    }
                }
                records
            }
            "#,
        )
        .unwrap();
    let blob = json!({"results": [
        {"name": "Film.2024.1080p", "bytes": 1_000_000, "seeders": 12},
        {"name": "Film.2024.720p", "bytes": 500_000, "seeders": 0},
    ]});
    let records: Vec<Record> = host.call(&script, "main", &blob).unwrap();
    assert_eq!(
        records,
        [Record {
            title: "Film.2024.1080p".into(),
            size: 1_000_000,
            seeders: 12
        }]
    );
}

#[test]
fn compiled_once_called_many_times() {
    let host = host();
    let script = host.compile("fn main(x) { x * 2 }").unwrap();
    for n in 0..3_i64 {
        let doubled: i64 = host.call(&script, "main", &n).unwrap();
        assert_eq!(doubled, n * 2, "each call is independent");
    }
}

#[test]
fn runaway_loop_hits_the_operation_limit() {
    let host = ScriptHost::new(ScriptLimits {
        max_operations: 10_000,
        ..ScriptLimits::default()
    });
    let error = limit_error(&host, "fn main(x) { loop {} }");
    assert!(error.hint.is_some(), "an agent needs a hint: {error:?}");
    assert!(
        !error.message.contains("ran longer"),
        "not the wall-time limit: {error:?}"
    );
}

#[test]
fn wall_time_stops_a_script_under_the_operation_limit() {
    let host = ScriptHost::new(ScriptLimits {
        max_operations: u64::MAX,
        max_wall_time: Span::from_seconds(1),
        ..ScriptLimits::default()
    });
    let started = Instant::now();
    let error = limit_error(&host, "fn main(x) { loop {} }");
    assert_eq!(error.message, "ran longer than 1s", "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the deadline must stop the loop promptly"
    );
}

#[test]
fn deep_recursion_hits_the_call_depth_limit() {
    limit_error(&host(), "fn down(n) { down(n + 1) } fn main(x) { down(0) }");
}

#[test]
fn growing_a_string_hits_the_size_limit() {
    let host = ScriptHost::new(ScriptLimits {
        max_string_size: Size::from_bytes(100),
        ..ScriptLimits::default()
    });
    limit_error(
        &host,
        r#"fn main(x) { let s = ""; loop { s += "aaaaaaaaaa"; } }"#,
    );
}

#[test]
fn growing_an_array_hits_the_size_limit() {
    let host = ScriptHost::new(ScriptLimits {
        max_array_size: 100,
        ..ScriptLimits::default()
    });
    limit_error(&host, "fn main(x) { let a = []; loop { a.push(1); } }");
}

#[test]
fn returning_an_oversized_map_hits_the_size_limit() {
    let host = ScriptHost::new(ScriptLimits {
        max_map_size: 100,
        ..ScriptLimits::default()
    });
    limit_error(
        &host,
        "fn main(x) { let m = #{}; let i = 0; while i < 1000 { m[`k${i}`] = i; i += 1; } m }",
    );
}

#[test]
fn syntax_error_has_line_and_column() {
    let error = host()
        .compile("fn main(x) {\n    let y = ;\n}")
        .expect_err("must not compile");
    assert_eq!(error.kind, ScriptErrorKind::Syntax, "{error:?}");
    assert_eq!(error.line, Some(2), "{error:?}");
    assert!(error.column.is_some(), "{error:?}");
}

#[test]
fn runtime_error_points_inside_the_failing_function() {
    let error = run(
        &host(),
        "fn helper(x) {\n    x.missing_method()\n}\nfn main(x) { helper(x) }",
        json!(1),
    )
    .expect_err("must fail");
    assert_eq!(error.kind, ScriptErrorKind::Runtime, "{error:?}");
    assert_eq!(error.line, Some(2), "{error:?}");
    assert!(error.to_string().starts_with("line 2, column "), "{error}");
}

#[test]
fn missing_entry_function_says_so() {
    let error = run(&host(), "fn other(x) { x }", json!(1)).expect_err("must fail");
    assert_eq!(error.kind, ScriptErrorKind::MissingFunction, "{error:?}");
}

#[test]
fn wrong_output_shape_is_an_output_error() {
    let host = host();
    let script = host.compile(r#"fn main(x) { "not a number" }"#).unwrap();
    let error = host
        .call::<_, i64>(&script, "main", &1)
        .expect_err("must fail");
    assert_eq!(error.kind, ScriptErrorKind::Output, "{error:?}");
}

#[test]
fn no_module_imports() {
    let error = run(
        &host(),
        r#"fn main(x) { import "/etc/passwd" as p; 1 }"#,
        json!(1),
    )
    .expect_err("imports must fail");
    assert_ne!(error.kind, ScriptErrorKind::MissingFunction, "{error:?}");
}

#[test]
fn no_eval() {
    host()
        .compile(r#"fn main(x) { eval("1") }"#)
        .expect_err("eval is disabled");
}

#[tokio::test]
async fn script_check_reports_instead_of_failing() {
    let mut registry = Registry::default();
    bowerbird_script::register(&mut registry, &std::sync::Arc::new(host())).unwrap();

    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let ok = registry
        .call(
            context.clone(),
            ScriptCheck::NAME,
            json!({"source": "fn main(x) { x + 1 }", "call": {"function": "main", "input": 41}}),
        )
        .await
        .unwrap();
    assert!(ok.get("error").is_none(), "{ok}");
    assert_eq!(ok["output"], json!(42), "{ok}");
    assert_eq!(ok["functions"][0]["name"], json!("main"), "{ok}");

    let broken = registry
        .call(
            context,
            ScriptCheck::NAME,
            json!({"source": "fn main(x) {"}),
        )
        .await
        .unwrap();
    assert_eq!(broken["error"]["kind"], json!("syntax"), "{broken}");
    assert!(broken["error"]["line"].is_number(), "{broken}");
}

#[test]
fn oversized_input_is_refused_before_the_script_runs() {
    let host = ScriptHost::new(ScriptLimits {
        max_array_size: 3,
        ..ScriptLimits::default()
    });
    let error = run(&host, "fn main(x) { x }", json!([1, 2, 3, 4])).expect_err("must refuse");
    assert_eq!(error.kind, ScriptErrorKind::Input, "{error:?}");
}
