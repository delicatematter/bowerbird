//! Holds the guide for agents (`docs/agents.md`) to the registry: every tool is in its table,
//! under the class and the scope the code gives it.

use std::collections::BTreeMap;

use bowerbird_core::token_scope::OPERATIONS;
use bowerbird_core::{TokenScope, ToolClass};

const GUIDE: &str = include_str!("../../../docs/agents.md");

/// The first three cells of each table row in `section`.
fn rows(section: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let (_, after) = GUIDE.split_once(section).expect("the guide's section");
    let section = after.split("\n## ").next().unwrap_or_default();
    section.lines().filter_map(|line| {
        let mut cells = line.strip_prefix("| ")?.split(" | ");
        Some((cells.next()?, cells.next()?, cells.next()?))
    })
}

#[test]
fn the_guide_lists_every_tool_under_its_class_and_scope() {
    let (_dir, app) = crate::test_app();
    let coded: BTreeMap<&str, (&str, &str)> = (app.registry.iter())
        .map(|spec| {
            let scope = spec.scope.map_or("none", TokenScope::as_str);
            (spec.name, (spec.class.name(), scope))
        })
        .collect();
    let plain = |cell: &'static str| cell.strip_prefix('`')?.strip_suffix('`');
    let tools: Vec<(&str, (&str, &str))> = rows("\n## Every tool\n")
        .filter_map(|(name, class, scope)| Some((plain(name)?, (class, plain(scope)?))))
        .collect();
    let listed: BTreeMap<&str, (&str, &str)> = tools.iter().copied().collect();
    assert_eq!(tools.len(), listed.len(), "a tool is listed twice");
    let differ: Vec<_> = (coded.keys().chain(listed.keys()))
        .filter(|name| coded.get(*name) != listed.get(*name))
        .map(|name| {
            format!(
                "{name}: code {:?}, guide {:?}",
                coded.get(name),
                listed.get(name)
            )
        })
        .collect();
    assert!(differ.is_empty(), "docs/agents.md differs: {differ:#?}");

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (class, _) in coded.values() {
        *counts.entry(class).or_default() += 1;
    }
    let counted: BTreeMap<&str, usize> = rows("\n## Every tool\n")
        .filter_map(|(class, count, _)| Some((class, count.parse().ok()?)))
        .collect();
    assert_eq!(counted, counts, "the guide's count of each class");
}

/// A client may run a read without asking, so none can be of a class that changes something.
#[test]
fn a_read_only_tool_is_of_a_class_that_reads() {
    let (_dir, app) = crate::test_app();
    let wrong: Vec<&str> = (app.registry.iter())
        .filter(|spec| match spec.class {
            ToolClass::Read => !spec.read_only,
            // The folder check writes test files.
            ToolClass::LiveRead => !spec.read_only && spec.name != "media_path_check",
            _ => spec.read_only,
        })
        .map(|spec| spec.name)
        .collect();
    assert!(wrong.is_empty(), "READ_ONLY and CLASS disagree: {wrong:?}");
}

#[test]
fn every_operation_has_one_scope() {
    let (_dir, app) = crate::test_app();
    let without: Vec<&str> = (app.registry.iter())
        .filter(|spec| spec.scope.is_none())
        .map(|spec| spec.name)
        .collect();
    assert!(
        without.is_empty(),
        "give each a scope in token_scope::OPERATIONS: {without:?}"
    );
    let mut listed: Vec<&str> = (OPERATIONS.iter())
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    let gone: Vec<&&str> = (listed.iter())
        .filter(|name| app.registry.get(name).is_none())
        .collect();
    assert!(gone.is_empty(), "no longer operations: {gone:?}");
    let all = listed.len();
    listed.sort_unstable();
    listed.dedup();
    assert_eq!(listed.len(), all, "an operation has two scopes");
}

/// A token with `read` alone changes nothing and spends nothing.
#[test]
fn an_operation_of_the_scope_read_only_reads() {
    let (_dir, app) = crate::test_app();
    let wrong: Vec<&str> = (app.registry.iter())
        .filter(|spec| spec.scope == Some(TokenScope::Read))
        .filter(|spec| !matches!(spec.class, ToolClass::Read | ToolClass::LiveRead))
        .map(|spec| spec.name)
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}
