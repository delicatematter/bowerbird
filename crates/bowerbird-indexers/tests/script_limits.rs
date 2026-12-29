use std::time::{Duration, Instant};

use bowerbird_core::{Size, Span};
use bowerbird_indexers::script::{ScriptError, ScriptErrorKind, ScriptHost, ScriptLimits};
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
    assert_eq!(error.message, "ran longer than 1 sec", "{error:?}");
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

/// Bowerbird's own versions of these measure first, and answer as Rhai's do.
#[test]
fn replace_and_to_json_answer_as_rhais_own() {
    let host = host();
    let within = r#"fn main(x) { let s = "aba"; s.replace("a", "cc"); s.replace('b', 'd');
        s.replace("x", 'y'); let none = ""; none.replace("", "x");
        [s, none, #{ a: 1 }.to_json()] }"#;
    let made = run(&host, within, json!(null)).unwrap();
    assert_eq!(made, json!(["ccdcc", "", r#"{"a":1}"#]));
}

/// Rhai looks at the clock every 1,024 operations, and each of these may work long.
#[test]
fn a_host_function_stops_once_the_time_is_over() {
    let mut host = ScriptHost::new(ScriptLimits {
        max_wall_time: Span::from_seconds(0),
        ..ScriptLimits::default()
    });
    bowerbird_indexers::register_host_functions(host.engine_mut());
    for call in [
        r#"json(#{ body: "{}" })"#,
        r#"html(#{ body: "<p>" })"#,
        r#"regex_match("a", "a")"#,
        r#"regex_captures("a", "a")"#,
    ] {
        limit_error(&host, &format!("fn main(x) {{ {call} }}"));
    }
}

#[test]
fn a_regex_past_its_length_is_refused() {
    let mut host = host();
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let matches = |length: usize| {
        let source = "fn main(x) { regex_match(x, x) }";
        run(&host, source, json!("a".repeat(length)))
    };
    assert_eq!(matches(4_096).unwrap(), json!(true));
    let error = matches(4_097).expect_err("too long");
    assert!(error.message.contains("bad regex"), "{error:?}");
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

#[test]
fn oversized_input_is_refused_before_the_script_runs() {
    let host = ScriptHost::new(ScriptLimits {
        max_array_size: 3,
        ..ScriptLimits::default()
    });
    let error = run(&host, "fn main(x) { x }", json!([1, 2, 3, 4])).expect_err("must refuse");
    assert_eq!(error.kind, ScriptErrorKind::Input, "{error:?}");
}

/// Each nests a value once per turn, for as long as its limits let it.
const NESTS: [&str; 4] = [
    "loop { let n = #{}; n.a = m; m = n; }",
    r#"loop { let n = #{}; n["a"] = m; m = n; }"#,
    "loop { m = [m]; }",
    "loop { m = held(m); }",
];

#[test]
fn a_value_nested_without_end_is_stopped() {
    for nest in NESTS {
        limit_error(
            &host(),
            &format!("fn held(p) {{ || p }} fn main(x) {{ let m = 0; {nest} }}"),
        );
    }
}

#[test]
fn a_returned_or_thrown_value_nested_too_deep_is_refused() {
    let nested = |levels: usize, end: &str| {
        format!("fn main(x) {{ let m = 0; for i in 0..{levels} {{ m = [m]; }} {end} }}")
    };
    let error = limit_error(&host(), &nested(129, "m"));
    assert_eq!(
        error.message, "main returned a value nested deeper than 128",
        "{error:?}"
    );
    run(&host(), &nested(128, "m"), json!(null)).expect("128 levels are read");
    limit_error(&host(), &nested(1_000, "m"));

    let thrown = run(&host(), &nested(1_000, "throw m"), json!(null)).expect_err("it threw");
    assert_eq!(thrown.kind, ScriptErrorKind::Runtime);
    assert_eq!(thrown.thrown, None);
}

#[test]
fn a_script_neither_sleeps_nor_reads_the_clock() {
    for (name, given) in [("sleep", "6"), ("sleep", "6.0"), ("timestamp", "")] {
        let call = format!("{name}({given})");
        let started = Instant::now();
        let error =
            run(&host(), &format!("fn main(x) {{ {call} }}"), json!(null)).expect_err("refused");
        assert!(
            error.message.contains("is not available to a script"),
            "{error:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(1), "{call}");
    }
}
