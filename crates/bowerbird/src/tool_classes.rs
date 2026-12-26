//! Holds the guide for agents (`docs/agents.md`) to the registry: every tool is in its table,
//! under the class the code gives it.

use std::collections::BTreeMap;

use bowerbird_core::ToolClass;

const GUIDE: &str = include_str!("../../../docs/agents.md");

/// The first two cells of each table row in `section`.
fn rows(section: &str) -> impl Iterator<Item = (&str, &str)> {
    let (_, after) = GUIDE.split_once(section).expect("the guide's section");
    let section = after.split("\n## ").next().unwrap_or_default();
    section.lines().filter_map(|line| {
        let mut cells = line.strip_prefix("| ")?.split(" | ");
        Some((cells.next()?, cells.next()?))
    })
}

#[test]
fn the_guide_lists_every_tool_under_its_class() {
    let (_dir, app) = crate::test_app();
    let coded: BTreeMap<&str, &str> = (app.registry.iter())
        .map(|spec| (spec.name, spec.class.name()))
        .collect();
    let tools: Vec<(&str, &str)> = rows("\n## Every tool\n")
        .filter_map(|(name, class)| Some((name.strip_prefix('`')?.strip_suffix('`')?, class)))
        .collect();
    let listed: BTreeMap<&str, &str> = tools.iter().copied().collect();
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
    for class in coded.values() {
        *counts.entry(class).or_default() += 1;
    }
    let counted: BTreeMap<&str, usize> = rows("\n## Every tool\n")
        .filter_map(|(class, count)| Some((class, count.parse().ok()?)))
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
