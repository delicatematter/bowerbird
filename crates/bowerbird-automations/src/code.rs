//! The script that conditions and actions make. Nothing reads a script back into them.

use bowerbird_core::Tag;
use bowerbird_core::condition::{Condition, RuleFact, RuleMatch, RuleTest};

use crate::automation_config::{Actions, Automation};

/// Its `code` is not read.
pub fn generate(automation: &Automation) -> String {
    let conditions = &automation.conditions;
    let actions = actions(&automation.actions);
    let tests: Vec<String> = conditions.iter().map(condition).collect();
    let of_held = |one: &Condition| one.fact.is_of_what_is_held();
    let mut title = String::new();
    if !automation.actions.tag_add_facts.is_empty() || !conditions.iter().all(of_held) {
        title.push_str("    let title = event.title;\n");
    }
    if conditions.iter().any(of_held) {
        title.push_str("    let item = event.season ?? event.title;\n");
    }
    if tests.is_empty() {
        return format!("fn run(event) {{\n{title}    {actions}\n}}\n");
    }
    let joint = match automation.combine.0 {
        RuleMatch::All => "\n        && ",
        RuleMatch::Any => "\n        || ",
    };
    let tests = tests.join(joint);
    format!(
        "fn run(event) {{\n{title}    if {tests} {{\n        return {actions};\n    }}\n    []\n}}\n"
    )
}

/// What it removes comes first: a Tag it also gets from a fact stays.
fn actions(actions: &Actions) -> String {
    let named = |function: &str, tags: &[Tag]| -> Vec<String> {
        (tags.iter())
            .map(|tag| format!("{function}({})", text(tag.as_str())))
            .collect()
    };
    let mut listed = named("tag_remove", &actions.tag_remove);
    listed.extend(named("tag_add", &actions.tag_add));
    listed.extend((actions.tag_add_facts.iter()).map(|fact| format!("tag_add(title.{fact})")));
    listed.extend(actions.cleanup_mark.then(|| "cleanup_mark()".to_owned()));
    listed.extend(actions.webhook_send.then(|| "webhook_send()".to_owned()));
    format!("[{}]", listed.join(", "))
}

fn condition(condition: &Condition) -> String {
    let fact = condition.fact;
    let of_held = fact.is_of_what_is_held();
    let numeric = of_held || matches!(fact, RuleFact::Year | RuleFact::Votes | RuleFact::Rating);
    let of = if of_held { "item" } else { "title" };
    let values: Vec<String> = (condition.canonical().iter())
        .map(|value| match fact {
            // Rhai compares a decimal fact with a decimal.
            RuleFact::Rating | RuleFact::SizeGb if !value.contains('.') => format!("{value}.0"),
            _ if fact.is_yes_or_no() => (value == "yes").to_string(),
            _ if numeric => value.trim_start_matches('+').to_owned(),
            _ => text(value),
        })
        .collect();
    let list = format!("[{}]", values.join(", "));
    let first = values.first().map_or("", String::as_str);
    let not = |test: String, is_not: bool| if is_not { format!("!{test}") } else { test };
    let is_not = condition.test == RuleTest::IsNot;
    match (fact, condition.test) {
        (RuleFact::Kind, RuleTest::Is | RuleTest::IsNot) if values.len() == 1 => {
            format!("title.kind {} {first}", if is_not { "!=" } else { "==" })
        }
        (RuleFact::List, _) => not(format!("on_list(title.list, {list})"), is_not),
        (RuleFact::Tag, RuleTest::Contains) => format!("tag_has(title.tags, {list})"),
        (RuleFact::Tag, _) => not(format!("has_tag(title.tags, {list})"), is_not),
        (RuleFact::GenreOrKeyword, RuleTest::IsNot) => {
            format!("(no_match(title.genre, {list}) && no_match(title.keyword, {list}))")
        }
        (RuleFact::GenreOrKeyword, test) => {
            let function = if test == RuleTest::Contains {
                "has_part"
            } else {
                "matches"
            };
            format!("({function}(title.genre, {list}) || {function}(title.keyword, {list}))")
        }
        (_, RuleTest::Is) => format!("matches({of}.{fact}, {list})"),
        (_, RuleTest::IsNot) => format!("no_match({of}.{fact}, {list})"),
        (_, RuleTest::Contains) => format!("has_part({of}.{fact}, {list})"),
        (_, RuleTest::From) => format!("{of}.{fact} >= {first}"),
        (_, RuleTest::To) => format!("{of}.{fact} <= {first}"),
    }
}

/// `text` as a Rhai string: no line break or quote of it ends the string.
fn text(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}
