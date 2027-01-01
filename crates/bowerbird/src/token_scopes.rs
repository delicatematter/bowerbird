//! What scopes let a caller call: each operation's own, and the second one some inputs need.

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, OperationError, OperationSpec, TokenScope, ToolClass,
};
use serde_json::{Value, json};

use TokenScope::{Delete, Manage, Read, Request};

fn token(scopes: impl IntoIterator<Item = TokenScope>) -> CallContext {
    CallContext {
        caller: Caller::Token {
            user: UserId::generate(),
            token: TokenId::generate(),
            scopes: scopes.into_iter().collect(),
        },
    }
}

fn person() -> CallContext {
    CallContext {
        caller: Caller::User(UserId::generate()),
    }
}

/// Those a scope lets a Token call: one of the class Person refuses every Token.
fn for_tokens(app: &crate::App) -> impl Iterator<Item = &OperationSpec> {
    (app.registry.iter()).filter(|spec| spec.class != ToolClass::Person)
}

/// No operation takes this input, so a call that passes the scope check runs nothing.
fn no_input() -> Value {
    json!({"no_such_field": true})
}

#[tokio::test]
async fn a_token_without_the_scope_is_refused() {
    let (_dir, app) = crate::test_app();
    for spec in for_tokens(&app) {
        let scope = spec.scope.expect("a scope");
        let others = (TokenScope::ALL.iter().copied()).filter(|other| *other != scope);
        let refused = (app
            .registry
            .call(token(others), spec.name, no_input())
            .await)
            .expect_err("no such input");
        assert_eq!(refused.kind, ErrorKind::Forbidden, "{}", spec.name);
        assert_eq!(refused.lacks, [scope], "{}", spec.name);
    }
}

#[tokio::test]
async fn a_token_with_only_the_scope_passes_the_check() {
    let (_dir, app) = crate::test_app();
    for spec in for_tokens(&app) {
        let scope = spec.scope.expect("a scope");
        let refused = (app
            .registry
            .call(token([scope]), spec.name, no_input())
            .await)
            .expect_err("no such input");
        assert_eq!(refused.kind, ErrorKind::InvalidInput, "{}", spec.name);
    }
}

/// A person's sign-in carries every scope.
#[tokio::test]
async fn a_person_passes_the_check_of_every_operation() {
    let (_dir, app) = crate::test_app();
    for spec in app.registry.iter() {
        let refused =
            (app.registry.call(person(), spec.name, no_input()).await).expect_err("no such input");
        assert_eq!(refused.kind, ErrorKind::InvalidInput, "{}", spec.name);
    }
}

/// An input that does what another operation is for needs that one's scope too. A plan is
/// enough to see it, and is refused alike.
#[tokio::test]
async fn an_input_that_does_more_needs_a_second_scope() {
    let (_dir, app) = crate::test_app();
    let title = "title_00000000000000000";
    let marking = |more: Value| {
        let mut item = json!({"name": "Old", "triggers": ["title.enumerated"]});
        (item.as_object_mut().expect("an object"))
            .extend(more.as_object().expect("an object").clone());
        json!({"plan": true, "config": [{"kind": "automation", "id": "old", "item": item}]})
    };
    let task = |kind: &str| {
        let change = match kind {
            "file.move" => json!({"kind": kind, "title_id": title, "media_path_id": "films"}),
            _ => json!({"kind": kind, "title_id": title}),
        };
        json!({"plan": true, "changes": [change]})
    };
    let cases = [
        (
            "title_update",
            json!({"title_id": title, "plan": true, "seasons_deleted": [1]}),
            Some(Delete),
        ),
        (
            "title_update",
            json!({"title_id": title, "plan": true, "media_path_id": "films"}),
            Some(Manage),
        ),
        (
            "title_update",
            json!({"title_id": title, "plan": true, "locked": true}),
            None,
        ),
        ("task_add", task("file.move"), Some(Manage)),
        ("task_add", task("title.remove"), Some(Delete)),
        ("task_add", task("title.set_locked"), None),
        (
            "settings_save",
            json!({"plan": true, "values": {"cleanup.free_space_below": "1 TB"}}),
            Some(Delete),
        ),
        (
            "settings_save",
            json!({"plan": true, "reset": ["cleanup.free_space_below"]}),
            Some(Delete),
        ),
        (
            "settings_save",
            json!({"plan": true, "values": {"pruning.keep_jobs": "30d"}}),
            None,
        ),
        (
            "settings_save",
            marking(json!({"actions": {"cleanup_mark": true}})),
            Some(Delete),
        ),
        (
            "settings_save",
            marking(json!({"code": "fn run(event) { [cleanup_mark()] }"})),
            Some(Delete),
        ),
        (
            "settings_save",
            marking(json!({"code": "fn run(event) { [Fn(\"cleanup_mark\").call()] }"})),
            Some(Delete),
        ),
        (
            "settings_save",
            marking(json!({"code": "fn run(event) { [#{action: \"cleanup_mark\"}] }"})),
            Some(Delete),
        ),
        (
            "settings_save",
            marking(json!({"code": "fn run(event) { [tag_add(\"old\")] }"})),
            None,
        ),
        (
            "release_rank",
            json!({"title_id": title, "search": true}),
            Some(Request),
        ),
        ("release_rank", json!({"title_id": title}), None),
    ];
    for (operation, input, second) in cases {
        let own = TokenScope::of(operation).expect("a scope");
        let lacks = |answer: Result<Value, OperationError>| {
            answer.err().map(|error| error.lacks).unwrap_or_default()
        };
        let call =
            |scopes: Vec<TokenScope>| (app.registry).call(token(scopes), operation, input.clone());
        let alone = lacks(call(vec![own]).await);
        assert_eq!(alone, Vec::from_iter(second), "{operation} {input}");
        let mut every = Vec::from_iter([own].into_iter().chain(second));
        every.sort_unstable();
        assert_eq!(lacks(call(every.clone()).await), [], "{operation} {input}");
        let other = lacks(call(vec![TokenScope::Metrics]).await);
        assert_eq!(other, every, "every missing scope is named at once");
    }
}

/// `was` puts a change onto the item as it is now: the marking code it keeps counts too.
#[tokio::test]
async fn turning_on_an_automation_that_marks_needs_delete() {
    let (_dir, app) = crate::test_app();
    let item = |code: &str, enabled: bool| json!({"name": "Old", "triggers": ["title.enumerated"], "code": code, "enabled": enabled});
    let save = |context: CallContext, change: Value| {
        let config = json!({"config": [change]});
        app.registry.call(context, "settings_save", config)
    };
    let marks = item("fn run(event) { [cleanup_mark()] }", false);
    let new = json!({"kind": "automation", "id": "old", "item": marks});
    let saved = save(person(), new).await.expect("saved");
    assert_eq!(saved["errors"], json!([]));

    let harmless = "fn run(event) { [] }";
    let turned_on = json!({
        "kind": "automation", "id": "old",
        "was": item(harmless, false), "item": item(harmless, true),
    });
    let refused = save(token([Manage]), turned_on).await.expect_err("refused");
    assert_eq!(refused.lacks, [Delete], "{refused}");
}

/// Whichever way its code marks.
#[tokio::test]
async fn a_person_saves_an_automation_that_marks() {
    let (_dir, app) = crate::test_app();
    let codes = [
        r#"fn run(event) { [Fn("cleanup_mark").call()] }"#,
        r#"fn run(event) { [#{action: "cleanup_mark"}] }"#,
    ];
    for (id, code) in ["one", "two"].into_iter().zip(codes) {
        let item = json!({"name": id, "triggers": ["title.enumerated"], "code": code});
        let config = json!({"config": [{"kind": "automation", "id": id, "item": item}]});
        let saved = (app.registry.call(person(), "settings_save", config).await).expect("saved");
        assert_eq!(saved["errors"], json!([]), "{code}");
    }
}

#[tokio::test]
async fn a_refused_call_is_an_event_with_what_it_lacked() {
    let (_dir, app) = crate::test_app();
    let agent = token([Read]);
    let by = agent.caller.to_string();
    let input = json!({"title_id": "title_00000000000000000"});
    let refused = app.registry.call(agent, "title_delete", input).await;
    let refused = refused.expect_err("refused");
    assert_eq!(refused.lacks, [Delete]);
    let listed = (app.registry.call(person(), "event_list", json!({})).await).expect("events");
    let event = &listed["items"][0];
    assert_eq!(event["name"], "token.refused", "{listed}");
    assert_eq!(event["by"], json!(by));
    assert_eq!(event["operation"], "title_delete");
    assert_eq!(event["scopes"], json!(["delete"]));
}

#[tokio::test]
async fn system_info_answers_the_callers_scopes() {
    let (_dir, app) = crate::test_app();
    let scopes = async |context| {
        (app.registry.call(context, "system_info", json!({})).await).expect("system_info")["scopes"]
            .clone()
    };
    assert_eq!(
        scopes(token([Request, Read])).await,
        json!(["read", "request"])
    );
    assert_eq!(scopes(person()).await, json!(TokenScope::ALL));
}
