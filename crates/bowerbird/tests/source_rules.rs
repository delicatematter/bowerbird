//! Rules about the workspace's own source that clippy cannot state.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn walk(dir: &Path, keep: fn(&Path) -> bool, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, keep, found);
        } else if keep(&path) {
            found.push(path);
        }
    }
}

/// Each text file in `files`, by its path from the workspace, with its text.
fn with_text(files: Vec<PathBuf>) -> Vec<(String, String)> {
    let workspace = workspace();
    files
        .into_iter()
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            let relative = path.strip_prefix(&workspace).unwrap();
            Some((relative.to_string_lossy().into_owned(), text))
        })
        .collect()
}

/// Each `.rs` file under `crates/*/<part>`, by its path from the workspace, with its text.
fn sources(parts: &[&str]) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(workspace().join("crates")).unwrap() {
        let crate_dir = entry.unwrap().path();
        for part in parts {
            if crate_dir.join(part).is_dir() {
                walk(
                    &crate_dir.join(part),
                    |path| path.extension().is_some_and(|e| e == "rs"),
                    &mut files,
                );
            }
        }
    }
    with_text(files)
}

/// Each file under `ui/src`, by its path from the workspace, with its text.
fn ui_sources() -> Vec<(String, String)> {
    let mut files = Vec::new();
    walk(&workspace().join("ui/src"), |_| true, &mut files);
    with_text(files)
}

/// Where a file's `mod tests` starts, the last thing in a file. A test module by another
/// name, or with an attribute between `#[cfg(test)]` and `mod tests {`, is missed.
fn tests_start(text: &str) -> Option<usize> {
    let (mut previous, mut at) = ("", 0);
    for line in text.split_inclusive('\n') {
        if line.trim() == "mod tests {" && previous.starts_with("#[cfg(test)]") {
            return Some(at);
        }
        previous = line;
        at += line.len();
    }
    None
}

/// The test code in a file: all of it under `tests/`, else its `mod tests`.
fn test_code(relative: &str, text: &str) -> Option<String> {
    if relative.contains("/tests/") {
        return Some(text.to_owned());
    }
    tests_start(text).map(|start| text[start..].to_owned())
}

/// A test waits for a condition, never for a length of time: a sleep is too short on a
/// loaded machine and too long everywhere else. Poll the condition on an interval
/// with a deadline, or drive timers with a fake clock.
#[test]
fn no_test_sleeps() {
    let mut slept = Vec::new();
    for (relative, text) in sources(&["src", "tests"]) {
        if relative.ends_with("tests/source_rules.rs") {
            continue;
        }
        let Some(code) = test_code(&relative, &text) else {
            continue;
        };
        for line in code.lines().filter(|line| line.contains("sleep(")) {
            slept.push(format!("{relative}: {}", line.trim()));
        }
    }
    assert!(
        slept.is_empty(),
        "wait for a condition or a fake clock instead: {slept:#?}"
    );
}

/// Each test file that is a program of its own beside its crate's `tests/main.rs`, and why:
/// every program links the workspace again (docs/architecture/build.md).
const OWN_PROGRAM: &[(&str, &str)] = &[
    (
        "crates/bowerbird-compare/tests/refused.rs",
        "sets the process's log subscriber",
    ),
    (
        "crates/bowerbird-engine/tests/debug_lines.rs",
        "sets the process's log subscriber",
    ),
    (
        "crates/bowerbird-engine/tests/kept_files.rs",
        "its sparse files fill CI's disk",
    ),
    (
        "crates/bowerbird-indexers/tests/deluge_live.rs",
        "run by hand",
    ),
    (
        "crates/bowerbird-indexers/tests/rtorrent_live.rs",
        "run by hand",
    ),
    (
        "crates/bowerbird-indexers/tests/example_key.rs",
        "sets the process's log subscriber",
    ),
    (
        "crates/bowerbird-indexers/tests/example_token.rs",
        "sets the process's log subscriber",
    ),
    (
        "crates/bowerbird-indexers/tests/qbittorrent_live.rs",
        "run by hand",
    ),
    (
        "crates/bowerbird-indexers/tests/transmission_live.rs",
        "run by hand",
    ),
    (
        "crates/bowerbird-metadata/tests/tmdb_live.rs",
        "run by hand",
    ),
    (
        "crates/bowerbird-relay/tests/soak.rs",
        "load that other tests should not share, also run by hand",
    ),
    (
        "crates/bowerbird/tests/panic.rs",
        "sets the process's panic hook",
    ),
    (
        "crates/bowerbird/tests/refused_config.rs",
        "sets the process's log subscriber",
    ),
];

/// Each crate folder with test files, with its manifest and those files' names, `main` left out.
fn test_crates() -> Vec<(String, String, Vec<String>)> {
    let mut crates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (relative, _) in sources(&["tests"]) {
        let (folder, file) = relative.split_once("/tests/").unwrap();
        let names = crates.entry(folder.to_owned()).or_default();
        // A file in a folder, like `common/`, is no program.
        if let Some(name) = file.strip_suffix(".rs").filter(|name| !name.contains('/'))
            && name != "main"
        {
            names.push(name.to_owned());
        }
    }
    let manifest =
        |folder: &str| fs::read_to_string(workspace().join(folder).join("Cargo.toml")).unwrap();
    (crates.into_iter())
        .map(|(folder, names)| {
            let manifest = manifest(&folder);
            (folder, manifest, names)
        })
        .collect()
}

fn is_own_program(manifest: &str, name: &str) -> bool {
    manifest.contains(&format!("path = \"tests/{name}.rs\""))
}

/// With `autotests = false`, cargo never builds a file in `tests/` that nothing names, and its
/// tests pass by not running.
#[test]
fn every_test_file_runs() {
    let mut unnamed = Vec::new();
    for (folder, manifest, names) in test_crates() {
        if !manifest.contains("autotests = false") {
            continue;
        }
        let main = fs::read_to_string(workspace().join(&folder).join("tests/main.rs"));
        let main = main.unwrap_or_default();
        for name in names {
            let module = format!("mod {name};");
            if !main.lines().any(|line| line == module) && !is_own_program(&manifest, &name) {
                unnamed.push(format!("{folder}/tests/{name}.rs"));
            }
        }
    }
    assert!(
        unnamed.is_empty(),
        "add `mod <name>;` to the crate's tests/main.rs: {unnamed:#?}"
    );
}

#[test]
fn a_test_program_of_its_own_says_why() {
    let mut own = Vec::new();
    for (folder, manifest, names) in test_crates() {
        let one_program = manifest.contains("autotests = false");
        assert!(
            one_program || names.len() < 2,
            "{folder}: set `autotests = false` and name its test files in tests/main.rs"
        );
        for name in names.iter().filter(|name| is_own_program(&manifest, name)) {
            own.push(format!("{folder}/tests/{name}.rs"));
        }
    }
    own.sort();
    let mut listed: Vec<&str> = OWN_PROGRAM.iter().map(|(file, _)| *file).collect();
    listed.sort_unstable();
    assert_eq!(
        own, listed,
        "make it a module of the crate's tests/main.rs, or list it in OWN_PROGRAM with why"
    );
}

/// The engine test files with a `call`, `try_call` or `tick` of their own, from before `Rig`
/// had them. A file leaves this list when it moves to `Rig`; none joins it.
const OWN_CALLS: &[&str] = &[
    "adopted.rs",
    "change_of_match.rs",
    "choosing.rs",
    "fetched_again.rs",
    "kept_files.rs",
    "library_doctor.rs",
    "library_search.rs",
    "moving.rs",
    "out_rule.rs",
    "profile_searches.rs",
    "rate_wait.rs",
    "readings.rs",
    "season_packs.rs",
    "want_life.rs",
];

/// Whether `code` defines a function that `Rig` has.
fn defines_a_rig_call(code: &str) -> bool {
    (code.lines().map(str::trim_start).filter_map(|line| {
        let line = line.strip_prefix("async ").unwrap_or(line);
        fn_name(line).filter(|_| line.starts_with("fn "))
    }))
    .any(|name| ["call", "try_call", "tick"].contains(&name))
}

/// One setup for the engine's tests: `tests/common/rig.rs` (docs/conventions/tests.md).
#[test]
fn engine_tests_call_through_the_shared_rig() {
    let mut own = Vec::new();
    for (relative, text) in sources(&["tests"]) {
        let file = relative.strip_prefix("crates/bowerbird-engine/tests/");
        if let Some(file) = file.filter(|file| !file.starts_with("common/"))
            && defines_a_rig_call(&text)
        {
            own.push(file.to_owned());
        }
    }
    own.sort();
    assert_eq!(
        own, OWN_CALLS,
        "use Rig's call, try_call and tick; a file that no longer has its own leaves OWN_CALLS"
    );
}

#[test]
fn rig_calls_are_found() {
    for code in [
        "    async fn call(&self, name: &str) -> Value {",
        "    async fn call(\n        &self,",
        "fn tick(engine: &Engine) {",
        "async fn try_call(",
    ] {
        assert!(defines_a_rig_call(code), "{code}");
    }
    for code in [
        "    async fn call_as(&self) {",
        "    rig.call(\"title_read\", input).await;",
        "// fn call(",
        "    fn ticks() {",
    ] {
        assert!(!defines_a_rig_call(code), "{code}");
    }
}

/// Packages that drive a browser, or stand in for one or for its DOM, by a part of the name.
const BROWSERS: &[&str] = &[
    "cypress",
    "happy-dom",
    "jsdom",
    "linkedom",
    "playwright",
    "puppeteer",
    "react-test-renderer",
    "selenium",
    "testing-library",
    "webdriver",
];

/// What a frontend test names that only a page needs.
fn page_parts(code: &str) -> Vec<&str> {
    let page = ["\"react\"", "\"react-dom", ".tsx\""];
    (code.lines().map(str::trim))
        .filter(|line| {
            line.starts_with("import ") || line.contains("from \"") || line.contains("import(")
        })
        .filter(|line| (page.iter().chain(BROWSERS)).any(|part| line.contains(part)))
        .collect()
}

/// Frontend tests check logic, with no browser, page or DOM (docs/conventions/tests.md).
#[test]
fn no_frontend_test_has_a_browser() {
    let workspace = workspace();
    let manifest = fs::read_to_string(workspace.join("ui/package.json")).unwrap();
    let packages = packages_in(&serde_json::from_str(&manifest).unwrap());
    let mut found: Vec<String> = (packages.into_iter())
        .filter(|name| BROWSERS.iter().any(|browser| name.contains(browser)))
        .map(|name| format!("ui/package.json: {name}"))
        .collect();
    let mut tests = Vec::new();
    walk(
        &workspace.join("ui/scripts"),
        |path| path.to_string_lossy().ends_with(".test.ts"),
        &mut tests,
    );
    assert!(!tests.is_empty(), "the frontend tests moved");
    for (relative, text) in with_text(tests) {
        for line in page_parts(&text) {
            found.push(format!("{relative}: {line}"));
        }
    }
    assert!(
        found.is_empty(),
        "move the logic to a plain .ts file and test that: {found:#?}"
    );
}

#[test]
fn page_parts_are_found() {
    let code = r#"import { useState } from "react";
        import { renderToString } from "react-dom/server";
        const page = await import("../src/pages/Library.tsx");
        import { JSDOM } from "jsdom";
        import { tree } from "../src/tree.ts";
        assert.equal(text, "react");"#;
    assert_eq!(page_parts(code).len(), 4, "{:?}", page_parts(code));
}

/// Every test function in the workspace's crates, by name. A heuristic: any `fn` after
/// `#[test]` or `#[tokio::test]`, with other attributes or comments between.
fn test_names() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (_, text) in sources(&["src", "tests"]) {
        let mut attributed = false;
        let mut open_attribute = 0usize;
        for line in text.lines().map(str::trim) {
            if open_attribute > 0 || line.starts_with("#[") {
                if open_attribute == 0 {
                    attributed |= line == "#[test]" || line.starts_with("#[tokio::test");
                }
                let depth = open_attribute + line.matches('[').count();
                open_attribute = depth.saturating_sub(line.matches(']').count());
            } else if let Some(name) = fn_name(line) {
                if attributed {
                    names.insert(name.to_owned());
                }
                attributed = false;
            } else if !line.is_empty() && !line.starts_with("//") {
                attributed = false;
            }
        }
    }
    names
}

fn fn_name(line: &str) -> Option<&str> {
    let rest = line.split_once("fn ")?.1;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    Some(&rest[..end])
}

/// What is wrong with each statement of BEHAVIORS.md: none names a test, or a test or
/// file it names is not in the workspace. A statement no test can hold yet says
/// `Waits on #<issue>`; a struck one (`- ~~**n.n**`) needs neither.
fn behavior_faults(
    text: &str,
    tests: &BTreeSet<String>,
    exists: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut faults = Vec::new();
    let mut statements: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("- **") {
            let number = rest.split_once("**").map_or(rest, |(n, _)| n);
            statements.push((number.to_owned(), Vec::new()));
        } else if line.starts_with("- ~~**") {
            statements.push((String::new(), Vec::new()));
        } else if let (Some(item), Some((_, lines))) =
            (line.strip_prefix("  - "), statements.last_mut())
        {
            lines.push(item);
        }
    }
    let mut seen = BTreeSet::new();
    for (number, lines) in statements.iter().filter(|(n, _)| !n.is_empty()) {
        if !seen.insert(number) {
            faults.push(format!("{number}: numbered twice"));
        }
        let waits = lines.iter().any(|line| {
            line.strip_prefix("Waits on #").is_some_and(|rest| {
                rest.split(|c: char| !c.is_ascii_digit())
                    .next()
                    .is_some_and(|n| !n.is_empty())
            })
        });
        let named: Vec<&str> = lines
            .iter()
            .filter_map(|line| line.strip_prefix("Tests: "))
            .flat_map(|line| line.split('`').skip(1).step_by(2))
            .collect();
        if named.is_empty() && !waits {
            faults.push(format!("{number}: names no test and waits on no issue"));
        }
        for name in named {
            let found = if name.contains('/') {
                exists(name)
            } else {
                tests.contains(name)
            };
            if !found {
                faults.push(format!("{number}: no test `{name}` in the workspace"));
            }
        }
    }
    faults
}

/// BEHAVIORS.md ties each statement to the tests that hold it.
#[test]
fn every_behavior_names_tests_that_exist() {
    let workspace = workspace();
    let text = fs::read_to_string(workspace.join("BEHAVIORS.md")).unwrap();
    let faults = behavior_faults(&text, &test_names(), |path| workspace.join(path).is_file());
    assert!(faults.is_empty(), "BEHAVIORS.md: {faults:#?}");
}

#[test]
fn behavior_faults_are_found() {
    let tests = BTreeSet::from(["a_test".to_owned()]);
    let text = "- **1.1** Held.\n  - Tests: `a_test`; `ui/x.test.ts`\n\
        - **1.2** Waits.\n  - Waits on #14: a local run\n\
        - ~~**1.3** Struck.~~\n\
        - **1.4** Untested.\n  - Code: `a_test`\n\
        - **1.5** Renamed.\n  - Tests: `a_tset`\n\
        - **1.6** No number.\n  - Waits on #\n\
        - **1.1** Twice.\n  - Tests: `a_test`\n";
    assert_eq!(
        behavior_faults(text, &tests, |path| path == "ui/x.test.ts"),
        [
            "1.4: names no test and waits on no issue",
            "1.5: no test `a_tset` in the workspace",
            "1.6: names no test and waits on no issue",
            "1.1: numbered twice",
        ]
    );
    assert!(test_names().contains("behavior_faults_are_found"));
}

/// The crates a `Cargo.toml` names in any dependency table, target ones too, but our own.
fn crates_in(manifest: &toml::Table, found: &mut BTreeSet<String>) {
    for (key, value) in manifest {
        let Some(table) = value.as_table() else {
            continue;
        };
        if key.ends_with("dependencies") {
            found.extend(table.iter().map(|(name, entry)| {
                let renamed = entry.get("package").and_then(toml::Value::as_str);
                renamed.unwrap_or(name).to_owned()
            }));
        } else {
            crates_in(table, found);
        }
    }
    found.retain(|name| name != "bowerbird" && !name.starts_with("bowerbird-"));
}

/// Whether `code` uses the crate `name`: `name::` or `use name`, outside a comment. A local
/// module of the same name counts too.
fn uses_crate(code: &str, name: &str) -> bool {
    let lines = code.lines().map(str::trim_start);
    let mut lines = lines.filter(|line| !line.starts_with("//"));
    lines.any(|line| {
        line.match_indices(name).any(|(at, _)| {
            let (before, after) = (&line[..at], &line[at + name.len()..]);
            let part_of_path = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
            let starts = !before.ends_with(part_of_path) || before.ends_with(" ::");
            let imported = before.ends_with("use ") && after.starts_with([';', ' ']);
            starts && (after.starts_with("::") || imported)
        })
    })
}

/// The names in any dependency table of `manifest`, our own crates' too, as code spells them.
fn names_in(manifest: &toml::Table) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (key, value) in manifest {
        let Some(table) = value.as_table() else {
            continue;
        };
        if key.ends_with("dependencies") {
            names.extend(table.keys().map(|name| name.replace('-', "_")));
        } else {
            names.append(&mut names_in(table));
        }
    }
    names
}

/// A crate no code uses is a risk for nothing: each one a member declares is in its code, and
/// each one the workspace declares is in a member's manifest.
#[test]
fn no_declared_crate_is_unused() {
    let read = |path: PathBuf| -> toml::Table {
        toml::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    };
    let workspace = workspace();
    let mut declared = BTreeSet::new();
    let mut unused = Vec::new();
    for entry in fs::read_dir(workspace.join("crates")).unwrap() {
        let folder = entry.unwrap().path();
        if !folder.join("Cargo.toml").is_file() {
            continue;
        }
        let own = folder.file_name().unwrap().to_string_lossy().into_owned();
        let mut files = Vec::new();
        walk(
            &folder,
            |path| path.extension().is_some_and(|e| e == "rs"),
            &mut files,
        );
        let code = with_text(files);
        let mut names = names_in(&read(folder.join("Cargo.toml")));
        for name in &names {
            // A crate that depends on itself turns a feature on for its tests.
            let itself = *name == own.replace('-', "_");
            if !itself && !code.iter().any(|(_, text)| uses_crate(text, name)) {
                unused.push(format!("{own}: {name}"));
            }
        }
        declared.append(&mut names);
    }
    let workspaces = names_in(&read(workspace.join("Cargo.toml")));
    let unnamed = workspaces.difference(&declared);
    unused.extend(unnamed.map(|name| format!("the workspace: {name}")));
    assert!(
        unused.is_empty(),
        "declared, but no code uses it: {unused:#?}"
    );
}

#[test]
fn crate_uses_are_found() {
    for code in [
        "use sha2::Digest;",
        "    let hash = sha2::Sha256::new();",
        "use sha2;",
        "pub use sha2 as hashes;",
        "#[derive(sha2::Digest)]",
        "use {hmac::Mac, sha2::Digest};",
        "type A = ::sha2::Sha256;",
    ] {
        assert!(uses_crate(code, "sha2"), "{code}");
    }
    for code in [
        "// sha2::Sha256 hashes it",
        "/// [`sha2::Sha256`]",
        "let sha2 = 1;",
        "use crate::sha2::Digest;",
        "my_sha2::hash()",
        "use sha256::Digest;",
        "// use sha2;",
    ] {
        assert!(!uses_crate(code, "sha2"), "{code}");
    }
    let manifest = "[dependencies]\naws-lc-rs = \"1\"\n[dev-dependencies]\nbowerbird-core = \"1\"\n\
        [target.'cfg(unix)'.build-dependencies]\nshort = { package = \"long\", version = \"1\" }\n";
    assert_eq!(
        names_in(&toml::from_str(manifest).unwrap()),
        ["aws_lc_rs", "bowerbird_core", "short"]
            .map(str::to_owned)
            .into()
    );
}

/// The packages a `package.json` names in any dependency table.
fn packages_in(manifest: &serde_json::Value) -> BTreeSet<String> {
    let tables = manifest.as_object().unwrap().iter();
    tables
        .filter(|(key, _)| key.to_lowercase().ends_with("dependencies"))
        .filter_map(|(_, table)| table.as_object())
        .flat_map(|table| table.keys().cloned())
        .collect()
}

/// What is wrong with the table under `## <heading>`: a declared dependency without a row, a
/// row for one no manifest declares, a second row, or a row with an empty cell.
fn dependency_faults(doc: &str, heading: &str, declared: &BTreeSet<String>) -> Vec<String> {
    let mut faults = Vec::new();
    let mut rows = BTreeSet::new();
    let section = doc
        .split("\n## ")
        .find_map(|section| section.strip_prefix(heading)?.strip_prefix('\n'));
    for line in section.unwrap_or_default().lines() {
        let Some((name, rest)) = line
            .strip_prefix("| `")
            .and_then(|line| line.split_once('`'))
        else {
            continue;
        };
        let cells: Vec<&str> = rest.split('|').map(str::trim).collect();
        if cells.len() != 5 || cells[1..4].iter().any(|cell| cell.is_empty()) {
            faults.push(format!("{name}: its row does not fill every column"));
        }
        if !declared.contains(name) {
            faults.push(format!("{name}: has a row, but no manifest declares it"));
        }
        if !rows.insert(name.to_owned()) {
            faults.push(format!("{name}: has two rows"));
        }
    }
    let missing = declared.difference(&rows);
    faults.extend(missing.map(|name| format!("{name}: has no row")));
    faults
}

/// Invariant 11: every direct dependency is written down with why it is worth its risk.
#[test]
fn every_dependency_is_justified() {
    let workspace = workspace();
    let mut manifests = vec![workspace.join("Cargo.toml")];
    for entry in fs::read_dir(workspace.join("crates")).unwrap() {
        manifests.push(entry.unwrap().path().join("Cargo.toml"));
    }
    let mut crates = BTreeSet::new();
    for path in manifests.iter().filter(|path| path.is_file()) {
        let text = fs::read_to_string(path).unwrap();
        crates_in(&toml::from_str(&text).unwrap(), &mut crates);
    }
    let mut packages = BTreeSet::new();
    for path in ["ui/package.json", "deploy/relay/package.json"] {
        let text = fs::read_to_string(workspace.join(path)).unwrap();
        packages.append(&mut packages_in(&serde_json::from_str(&text).unwrap()));
    }
    let doc = fs::read_to_string(workspace.join("docs/dependencies.md")).unwrap();
    let mut faults = dependency_faults(&doc, "Rust crates", &crates);
    faults.append(&mut dependency_faults(&doc, "npm packages", &packages));
    assert!(faults.is_empty(), "docs/dependencies.md: {faults:#?}");
}

#[test]
fn dependency_faults_are_found() {
    let mut crates = BTreeSet::new();
    let manifest = "[dependencies]\nkept = \"1\"\nbowerbird-core.workspace = true\n\
        [dev-dependencies]\nshort = { package = \"renamed\", version = \"1\" }\n\
        [workspace.dependencies]\nbare = \"1\"\n\
        [target.'cfg(unix)'.build-dependencies]\nmissing = \"1\"\n";
    crates_in(&toml::from_str(manifest).unwrap(), &mut crates);
    let package = serde_json::json!({
        "name": "ui", "dependencies": {"react": "1"}, "devDependencies": {"vite": "1"}
    });
    assert_eq!(
        packages_in(&package),
        BTreeSet::from(["react".to_owned(), "vite".to_owned()])
    );
    let doc = "# D\n\n## Rust crates\n\n| Crate | For | Why | Risk |\n|---|---|---|---|\n\
        | `kept` | a | b | c |\n| `renamed` | a | b | c |\n| `kept` | a | b | c |\n\
        | `bare` | a |  | c |\n| `gone` | a | b | c |\n\n## Other\n\n| `missing` | a | b | c |\n";
    assert_eq!(
        dependency_faults(doc, "Rust crates", &crates),
        [
            "kept: has two rows",
            "bare: its row does not fill every column",
            "gone: has a row, but no manifest declares it",
            "missing: has no row",
        ]
    );
}

#[test]
fn test_code_is_found() {
    let module = "fn product() {}\n#[cfg(test)]\nmod tests {\n    fn t() { sleep(); }\n}\n";
    let found = test_code("crates/x/src/x.rs", module).unwrap();
    assert!(found.contains("sleep("), "{found}");
    assert!(!found.contains("product"), "{found}");
    assert!(
        test_code("crates/x/src/x.rs", "fn product() { sleep(); }").is_none(),
        "product code is not test code"
    );
    assert!(
        test_code("crates/x/tests/x.rs", "sleep();").is_some(),
        "everything under tests/ is"
    );
}

/// Every place outside `mode.rs` that asks which mode Bowerbird runs in, with how many times
/// and why.
const MODE_ASKED: &[(&str, usize, &str)] = &[
    (
        "crates/bowerbird-engine/src/cleaning_up.rs",
        2,
        "nothing is queued for cleanup in shadow, and a task queued before a restart is refused",
    ),
    (
        "crates/bowerbird-engine/src/cross_seed.rs",
        1,
        "no cross-seed is looked for or added in shadow",
    ),
    (
        "crates/bowerbird-engine/src/engine.rs",
        5,
        "start probes no media path; remove_title and keep_file refuse to delete files; follow_room starts no job; \
         the Fetch arm: in shadow a pick is recorded and waits, in active one goes back to Search",
    ),
    (
        "crates/bowerbird-engine/src/moving.rs",
        2,
        "Move to is refused in shadow, at the plan and at each file's task queued before a restart",
    ),
    (
        "crates/bowerbird-engine/src/title_update.rs",
        1,
        "deleting a season's files is refused, plan too",
    ),
    (
        "crates/bowerbird-library/src/media_path_storage.rs",
        1,
        "read_only_media_paths answers none",
    ),
    (
        "ui/src/onboarding.ts",
        1,
        "setup's import turns shadow on with a Radarr or Sonarr, and off without",
    ),
    (
        "crates/bowerbird/src/main.rs",
        1,
        "the Compare poller runs only in shadow",
    ),
    (
        "ui/src/nav.ts",
        1,
        "in shadow the header says so and shows Compare in place of Activity, /compare is a page, setup's last step explains it, and \
         Settings leaves it only through Switch to active",
    ),
    (
        "ui/src/client-switch.tsx",
        1,
        "the question before another download client is chosen says that nothing is queued again in shadow",
    ),
];

/// How often `code` asks the mode, in Rust or, for `ui/`, as the word `"shadow"`.
fn mode_asks(relative: &str, code: &str) -> usize {
    let asks: &[&str] = if relative.starts_with("ui/") {
        &["\"shadow\""]
    } else {
        &["is_shadow()", "Mode::Shadow", "Mode::Active"]
    };
    asks.iter().map(|ask| code.matches(ask).count()).sum()
}

/// Invariant 7: Shadow is one switch, and no feature has a Shadow variant. A new place that
/// asks the mode fails here until it joins `MODE_ASKED`, a change a reviewer sees.
#[test]
fn the_mode_is_asked_only_where_listed() {
    let mut found = Vec::new();
    for (relative, text) in sources(&["src"]) {
        if relative == "crates/bowerbird-core/src/mode.rs" {
            continue;
        }
        let product = tests_start(&text).map_or(text.as_str(), |start| &text[..start]);
        let asks = mode_asks(&relative, product);
        if asks > 0 {
            found.push((relative, asks));
        }
    }
    for (relative, text) in ui_sources() {
        // Generated types name the words, and component library samples hold them; neither asks.
        if relative == "ui/src/types.ts" || relative.starts_with("ui/src/library/") {
            continue;
        }
        let asks = mode_asks(&relative, &text);
        if asks > 0 {
            found.push((relative, asks));
        }
    }
    let mut differs = Vec::new();
    for (relative, asks) in &found {
        let listed = MODE_ASKED.iter().find(|(file, _, _)| file == relative);
        if listed.map(|(_, count, _)| count) != Some(asks) {
            differs.push(format!("{relative}: asks {asks}, listed {listed:?}"));
        }
    }
    for (file, count, _) in MODE_ASKED {
        if !found.iter().any(|(relative, _)| relative == file) {
            differs.push(format!("{file}: asks 0, listed {count}"));
        }
    }
    assert!(
        differs.is_empty(),
        "the mode is asked outside MODE_ASKED (invariant 7): {differs:#?}"
    );
}

/// Each call that takes a secret out of the type that hides it: the file, how many, and where the
/// value goes. None goes into a log line, an error, an Event or a `Debug`.
const SECRETS_EXPOSED: &[(&str, usize, &str)] = &[
    (
        "crates/bowerbird-auth/src/jwt.rs",
        1,
        "the signature check of a provider's or proxy's token",
    ),
    (
        "crates/bowerbird-auth/src/oidc.rs",
        5,
        "the OIDC provider's token call, the browser's own copy",
    ),
    (
        "crates/bowerbird-auth/src/operations.rs",
        1,
        "token_add's one answer",
    ),
    (
        "crates/bowerbird-auth/src/password.rs",
        3,
        "its length and Argon2",
    ),
    (
        "crates/bowerbird-auth/src/routes.rs",
        2,
        "the answers of a sign-in and of MCP login",
    ),
    (
        "crates/bowerbird-auth/src/session.rs",
        2,
        "the signing key, and the check of a Session or Token",
    ),
    (
        "crates/bowerbird-automations/src/webhook_key.rs",
        1,
        "the key that signs webhooks",
    ),
    (
        "crates/bowerbird-compare/src/compare_settings.rs",
        1,
        "Radarr's and Sonarr's own key type",
    ),
    (
        "crates/bowerbird-compare/src/import/arr.rs",
        2,
        "Radarr's and Sonarr's header",
    ),
    (
        "crates/bowerbird-compare/src/import/source_list.rs",
        5,
        "whether two list addresses are the same",
    ),
    (
        "crates/bowerbird-http/src/http_client.rs",
        1,
        "the address of a download link",
    ),
    (
        "crates/bowerbird-indexers/src/client_download_id.rs",
        2,
        "a magnet link's hash",
    ),
    (
        "crates/bowerbird-indexers/src/deluge/client.rs",
        4,
        "requests to Deluge, a magnet link's hash",
    ),
    (
        "crates/bowerbird-indexers/src/prowlarr.rs",
        1,
        "Prowlarr's header",
    ),
    (
        "crates/bowerbird-indexers/src/same_site.rs",
        2,
        "a feed's address held against another's",
    ),
    (
        "crates/bowerbird-indexers/src/qbittorrent/client.rs",
        7,
        "requests to qBittorrent, a magnet link's hash",
    ),
    (
        "crates/bowerbird-indexers/src/rtorrent/client.rs",
        4,
        "requests to rTorrent, a magnet link's hash",
    ),
    (
        "crates/bowerbird-indexers/src/script_protocol.rs",
        3,
        "an Adapter's Access, a link's host and hashes",
    ),
    (
        "crates/bowerbird-indexers/src/transmission/client.rs",
        3,
        "requests to Transmission, a magnet link's hash",
    ),
    (
        "crates/bowerbird-lists/src/read.rs",
        2,
        "Plex's and Trakt's headers",
    ),
    (
        "crates/bowerbird-metadata/src/tmdb/client.rs",
        1,
        "TMDB's key",
    ),
    (
        "crates/bowerbird-metadata/src/tvdb/client.rs",
        4,
        "TVDB's sign-in and its bearer",
    ),
    (
        "crates/bowerbird-relay/src/relay.rs",
        1,
        "the search for a key in an answer",
    ),
    (
        "crates/bowerbird-relay/src/upstream.rs",
        4,
        "TMDB's and TVDB's keys and sign-in",
    ),
    ("crates/bowerbird-secrets/src/secrets.rs", 2, "sealing"),
    (
        "crates/bowerbird/src/client_test.rs",
        3,
        "a hash of the refused sign-in",
    ),
    (
        "crates/bowerbird/src/events/jellyfin_sink.rs",
        1,
        "Jellyfin's header",
    ),
    ("crates/bowerbird/src/events/plex.rs", 1, "Plex's header"),
    ("crates/bowerbird/src/webhooks.rs", 1, "a webhook's header"),
];

/// Names that hold a secret's value in Rust code, alone or after `_`.
const SECRET_FIELDS: &[&str] = &[
    "password",
    "passphrase",
    "passkey",
    "api_key",
    "apikey",
    "private_key",
    "secret",
    "token",
    "bearer",
    "jwt",
    "cookie",
    "verifier",
];

/// Lines [`plain_secrets`] finds that hold no secret, or cannot use the type, and why.
const NOT_SECRET: &[(&str, &str, &str)] = &[
    (
        "crates/bowerbird-core/src/event.rs",
        "secret: String",
        "a Secret's name",
    ),
    (
        "crates/bowerbird-core/src/event.rs",
        "token: String",
        "what a Token is called",
    ),
    (
        "crates/bowerbird-indexers/src/adapter_config.rs",
        "session_cookie: Option<String>",
        "a cookie's name",
    ),
    (
        "crates/bowerbird-compare/src/import/source_list.rs",
        "token: &str",
        "a part of a list's address, never kept",
    ),
    (
        "crates/bowerbird-profiles/src/parser/language.rs",
        "token: &str",
        "a word of a release name",
    ),
    (
        "crates/bowerbird-auth/src/oidc.rs",
        "password: String",
        "form-encoded, straight into the request",
    ),
    (
        "crates/bowerbird-upstream/src/tvdb.rs",
        "token: String",
        "without Debug; the client moves it into Plaintext",
    ),
];

/// The calls that take a value out of `Plaintext`, `TokenValue` or a filled link.
fn exposures(code: &str) -> usize {
    [".expose()", "::expose)", "::serialize_exposed"]
        .iter()
        .map(|call| code.matches(call).count())
        .sum()
}

/// The fields, parameters and variables named as a secret with a type that prints its value.
fn plain_secrets(code: &str) -> Vec<&str> {
    let secret = |name: &str| {
        (SECRET_FIELDS.iter()).any(|field| {
            (name.strip_suffix(field))
                .is_some_and(|before| before.is_empty() || before.ends_with('_'))
        })
    };
    let plain = |typed: &str| {
        let typed = typed.trim_start().trim_start_matches("Option<");
        let typed = typed
            .strip_prefix('&')
            .map_or(typed, |typed| match typed.strip_prefix('\'') {
                Some(lifetime) => lifetime.split_once(' ').map_or("", |(_, typed)| typed),
                None => typed,
            });
        ["String", "str", "[u8]", "Vec<u8>"].iter().any(|plain| {
            (typed.strip_prefix(plain))
                .is_some_and(|after| !after.starts_with(char::is_alphanumeric))
        })
    };
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (code.lines())
        .filter(|line| !line.trim_start().starts_with("//"))
        .filter(|line| {
            line.match_indices(": ").any(|(at, _)| {
                let name = &line[line[..at]
                    .rfind(|c| !is_name(c))
                    .map_or(0, |before| before + 1)..at];
                secret(name) && plain(&line[at + 2..])
            })
        })
        .collect()
}

/// The product code of each source file: without its test module, and without the files and the
/// `testing` modules only tests build.
fn product_sources() -> Vec<(String, String)> {
    let all = sources(&["src"]);
    let mut only_tests = BTreeSet::new();
    let mut product = Vec::new();
    for (relative, text) in &all {
        let (mut in_test, mut at, mut end) = (false, 0, text.len());
        let mut in_attribute = false;
        for line in text.split_inclusive('\n') {
            let code = line.trim();
            if code.starts_with("#[cfg(test)]") || code.starts_with("#[cfg(any(test,") {
                (in_test, end) = (true, at);
            } else if in_test && (in_attribute || code.starts_with("#[")) {
                in_attribute = !code.ends_with(']');
            } else if in_test {
                let module = code.split_once("mod ").map_or("", |(_, name)| name);
                if module.ends_with('{') {
                    break;
                }
                if let Some(name) = module.strip_suffix(';') {
                    let own = relative.trim_end_matches(".rs");
                    let folder = (["/lib", "/main", "/mod"].iter())
                        .find_map(|root| own.strip_suffix(root))
                        .unwrap_or(own);
                    only_tests.insert(format!("{folder}/{name}.rs"));
                }
                (in_test, end) = (false, text.len());
            }
            at += line.len();
        }
        product.push((relative.clone(), text[..end].to_owned()));
    }
    product.retain(|(relative, _)| !only_tests.contains(relative));
    product
}

/// A new call fails here until it is listed, a change a reviewer sees.
#[test]
fn secrets_are_exposed_only_where_listed() {
    let found: BTreeSet<(String, usize)> = (product_sources().into_iter())
        .map(|(relative, code)| (relative, exposures(&code)))
        .filter(|(_, count)| *count > 0)
        .collect();
    let listed: BTreeSet<(String, usize)> = (SECRETS_EXPOSED.iter())
        .map(|(file, count, _)| ((*file).to_owned(), *count))
        .collect();
    let unlisted: Vec<_> = found.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&found).collect();
    assert!(
        unlisted.is_empty() && gone.is_empty(),
        "SECRETS_EXPOSED differs: found {unlisted:#?}, listed {gone:#?}"
    );
}

#[test]
fn no_secret_is_held_as_plain_text() {
    let mut plain = Vec::new();
    let mut used = BTreeSet::new();
    for (relative, code) in product_sources() {
        for line in plain_secrets(&code) {
            match NOT_SECRET
                .iter()
                .position(|(file, part, _)| *file == relative && line.contains(part))
            {
                Some(at) => {
                    used.insert(at);
                }
                None => plain.push(format!("{relative}: {}", line.trim())),
            }
        }
    }
    assert!(
        plain.is_empty(),
        "hold it as Plaintext, Password or TokenValue: {plain:#?}"
    );
    assert_eq!(
        used.len(),
        NOT_SECRET.len(),
        "NOT_SECRET lists a line that is gone"
    );
}

#[test]
fn plain_secrets_and_exposures_are_found() {
    let code = "    pub password: String,\n    site_token: Option<&'a str>,\nfn f(name: &str, jwt: &str) {\n    \
        key: Vec<u8>, private_key: Vec<u8>,\n";
    assert_eq!(plain_secrets(code).len(), 4);
    let fine = "    password: Plaintext,\n    token: TokenValue,\n    // password: String\n    \
        password_min: String,\n    monkeytoken: String,\n    secret: SecretName,\n";
    assert_eq!(plain_secrets(fine), Vec::<&str>::new());
    assert_eq!(
        exposures("key.expose(); keys.map(Plaintext::expose); exposed()"),
        2
    );
}

const ALLOW: &str = "clippy::disallowed_methods";

/// Where product code may call them, and why.
const GUARDS: &[&str] = &[
    // Media files.
    "crates/bowerbird-library/src/files.rs",
    // Bowerbird's own folders.
    "crates/bowerbird-core/src/confined.rs",
    // The rename into the Library, after the Guard's `destination`, and hardlinking.
    "crates/bowerbird-files/src/placer/placement.rs",
    // The relay binary's own cache and traffic count; it has no Library.
    "crates/bowerbird-relay/src/store/files.rs",
    "crates/bowerbird-relay/src/limit.rs",
];

/// `Files` works on the disk alone: what the records say comes to it as input, never through the
/// store or a function it is given.
#[test]
fn files_knows_no_database() {
    const FILES: &str = "crates/bowerbird-library/src/files.rs";
    let sources = sources(&["src"]);
    let (_, text) = (sources.iter())
        .find(|(relative, _)| relative == FILES)
        .expect("files.rs moved");
    let code = &text[..tests_start(text).unwrap_or(text.len())];
    for refused in [
        "rusqlite",
        "Connection",
        "store::",
        "Store",
        "media_file::",
        "want::",
        "dyn Fn",
    ] {
        assert!(!code.contains(refused), "{FILES} names {refused}");
    }
}

const REFUSED: &[&str] = &[
    "remove_file",
    "remove_dir",
    "remove_dir_all",
    "rename",
    "copy",
    "hard_link",
];

/// Clippy refuses the std and tokio functions that delete, rename or copy onto a path
/// (clippy.toml), so every such call goes through `bowerbird_library::Files` or
/// `bowerbird_core::confined`. An `#[allow]` is the way around it; this keeps the allows
/// to those modules and to tests (docs/architecture/file-safety.md).
#[test]
fn removals_are_allowed_only_in_the_guards_and_tests() {
    let mut stray = Vec::new();
    for (relative, text) in sources(&["src"]) {
        if GUARDS.contains(&relative.as_str()) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !line.contains(ALLOW) {
                continue;
            }
            // Only on a test module: the attribute, however rustfmt wraps it, then
            // `mod tests {`.
            let end = (at..lines.len())
                .find(|&i| lines[i].trim_end().ends_with(")]"))
                .unwrap_or(at);
            if lines.get(end + 1).map(|l| l.trim()) != Some("mod tests {") {
                stray.push(format!("{relative}:{}", at + 1));
            }
        }
    }
    assert!(stray.is_empty(), "allowed outside the guards: {stray:?}");

    let clippy = fs::read_to_string(workspace().join("clippy.toml")).unwrap();
    for runtime in ["std", "tokio"] {
        for function in REFUSED {
            let entry = format!("path = \"{runtime}::fs::{function}\"");
            assert!(clippy.contains(&entry), "clippy.toml lost {entry}");
        }
    }
}

/// On a Mac an SMB share refuses std's own sync, so what calls it cannot write there.
#[test]
fn every_sync_goes_through_disk() {
    let mut stray = Vec::new();
    for (relative, text) in sources(&["src"]) {
        let calls = [".sync_all(", ".sync_data("];
        if relative != "crates/bowerbird-core/src/disk.rs"
            && calls.iter().any(|call| text.contains(call))
        {
            stray.push(relative);
        }
    }
    assert!(
        stray.is_empty(),
        "use bowerbird_core::disk::sync: {stray:?}"
    );
}

/// Lines that can reach an Indexer's host outside its Rate limit. `self.send(` is
/// `ScriptProtocol::send`, which takes the turn; `Client::new(` is refused unless it is
/// `HttpClient::new(`.
fn unlimited_sends(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in code.lines() {
        let receiver = |at: usize| {
            line[..at]
                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                .next()
                .unwrap_or("")
        };
        let sends = line
            .match_indices(".send(")
            .any(|(at, _)| receiver(at) != "self");
        let client = ["Client::new(", "Client::builder("].iter().any(|refused| {
            line.match_indices(refused)
                .any(|(at, _)| !receiver(at).ends_with("Http"))
        });
        let other = [
            ".request(",
            "reqwest::Client",
            "reqwest::get(",
            "client_builder(",
        ]
        .iter()
        .any(|refused| line.contains(refused));
        if sends || client || other {
            found.push(line.trim().to_owned());
        }
    }
    found
}

/// Invariant 4: every request to an Indexer's host waits its turn. `HttpClient::send`
/// stays public for the download clients and Jellyfin, so this keeps it, and
/// every other unlimited way out, out of `bowerbird-indexers`.
#[test]
fn indexer_requests_go_through_the_rate_limit() {
    let mut stray = Vec::new();
    for (relative, text) in sources(&["src"]) {
        // The download client is local, not a Tracker: no Tracker's limit applies.
        if !relative.starts_with("crates/bowerbird-indexers/")
            || ["qbittorrent", "transmission", "deluge", "rtorrent"]
                .iter()
                .any(|client| {
                    relative.starts_with(&format!("crates/bowerbird-indexers/src/{client}"))
                })
        {
            continue;
        }
        let product = tests_start(&text).map_or(text.as_str(), |start| &text[..start]);
        for line in unlimited_sends(product) {
            stray.push(format!("{relative}: {line}"));
        }
    }
    assert!(
        stray.is_empty(),
        "send through send_in_turn, send_limited or fetch_link: {stray:#?}"
    );
}

/// Downloads are torrents through a client listed here. A heuristic: an `impl` split across
/// lines is missed (BEHAVIORS.md 10.3).
#[test]
fn every_download_client_is_a_torrent_client() {
    let mut clients = Vec::new();
    for (relative, text) in sources(&["src"]) {
        if relative == "crates/bowerbird-core/src/fake.rs" {
            continue;
        }
        let product = tests_start(&text).map_or(text.as_str(), |start| &text[..start]);
        for line in product.lines() {
            if line.trim_start().starts_with("impl") && line.contains("DownloadClient for ") {
                clients.push(format!("{relative}: {}", line.trim()));
            }
        }
    }
    // The disk lists files in an order of its own.
    clients.sort();
    assert_eq!(
        clients,
        [
            "crates/bowerbird-indexers/src/deluge/client.rs: impl DownloadClient for Deluge {",
            "crates/bowerbird-indexers/src/qbittorrent/client.rs: impl DownloadClient for Qbittorrent {",
            "crates/bowerbird-indexers/src/rtorrent/client.rs: impl DownloadClient for RTorrent {",
            "crates/bowerbird-indexers/src/transmission/client.rs: impl DownloadClient for Transmission {",
        ]
    );
    let protocol = fs::read_to_string(
        workspace().join("crates/bowerbird-core/src/plugin/indexer_protocol.rs"),
    )
    .unwrap();
    let (_, body) = protocol.split_once("pub enum FetchedLink {").unwrap();
    let (body, _) = body.split_once('}').unwrap();
    let variants: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .collect();
    assert_eq!(variants, ["Torrent(TorrentFile),", "Magnet(FilledLink),"]);
}

/// Each struct, by file, with a field whose type is a settings section: a copy taken at
/// start, which a save that applies at once cannot reach. A `Live<S>` field is no copy.
const SECTION_COPIED: &[(&str, &str)] = &[
    // Built from one value and rebuilt at the first use after a save (settings.md).
    ("crates/bowerbird-indexers/src/deluge/client.rs", "Deluge"),
    (
        "crates/bowerbird-indexers/src/qbittorrent/client.rs",
        "Qbittorrent",
    ),
    (
        "crates/bowerbird-indexers/src/rtorrent/client.rs",
        "RTorrent",
    ),
    (
        "crates/bowerbird-indexers/src/transmission/client.rs",
        "Transmission",
    ),
];

/// Whether `line` names `word` whole, not inside a longer name.
fn names_whole(line: &str, word: &str) -> bool {
    let part_of_name = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + word.len()..].chars().next();
        !before.is_some_and(part_of_name) && !after.is_some_and(part_of_name)
    })
}

/// The structs in `code` with a field whose type names one of `types`.
fn holders(code: &str, types: &BTreeSet<String>) -> Vec<String> {
    // `Live<S>` is read at use, not a copy.
    let holds = |line: &str| {
        (types.iter())
            .any(|name| names_whole(line, name) && !line.contains(&format!("Live<{name}>")))
    };
    let mut found = Vec::new();
    let mut inside: Option<(String, i64)> = None;
    for line in code.lines() {
        let line = line.trim();
        if let Some((name, depth)) = &mut inside {
            if *depth == 1 && holds(line) && !found.contains(name) {
                found.push(name.clone());
            }
            *depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
            if *depth <= 0 {
                inside = None;
            }
            continue;
        }
        let Some((_, rest)) = line.split_once("struct ") else {
            continue;
        };
        if !(line.starts_with("struct ") || line.starts_with("pub")) {
            continue;
        }
        let name: String = (rest.chars())
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if line.ends_with('{') {
            inside = Some((name, 1));
        } else if holds(&rest[name.len()..]) {
            found.push(name);
        }
    }
    found
}

/// A component reads its section through `Live<S>` at use, or rebuilds on a change, so a
/// save applies at once (docs/architecture/settings.md). A struct with a field whose type
/// is a section fails here until it joins `SECTION_COPIED`.
#[test]
fn no_section_is_copied_at_start() {
    let product: Vec<(String, String)> = sources(&["src"])
        .into_iter()
        .map(|(relative, text)| {
            let end = tests_start(&text).unwrap_or(text.len());
            (relative, text[..end].to_owned())
        })
        .collect();
    let types: BTreeSet<String> = (product.iter())
        .flat_map(|(_, code)| code.lines())
        .filter_map(|line| line.split_once("SettingsSection for ")?.1.split(' ').next())
        // A section is `<Area>Settings`; a test's own section may be named otherwise.
        .filter(|name| name.ends_with("Settings"))
        .map(str::to_owned)
        .collect();
    assert!(types.contains("ServerSettings"), "{types:?}");
    let mut found = Vec::new();
    for (relative, code) in &product {
        for name in holders(code, &types) {
            found.push((relative.clone(), name));
        }
    }
    found.sort();
    let mut listed: Vec<(String, String)> = (SECTION_COPIED.iter())
        .map(|(file, name)| ((*file).to_owned(), (*name).to_owned()))
        .collect();
    listed.sort();
    assert_eq!(found, listed, "a struct copies a settings section");
}

#[test]
fn section_holders_are_found() {
    let types = BTreeSet::from(["TmdbSettings".to_owned()]);
    let code = "pub struct Held {
            settings: TmdbSettings,
            inner: Inner,
        }
        struct Wrapped(Arc<TmdbSettings>);
        pub(crate) struct Other {
            settings: OtherTmdbSettings,
        }
        struct Reads {
            settings: Live<TmdbSettings>,
        }
        fn new(settings: TmdbSettings) -> Self {
            Self { settings }
        }";
    assert_eq!(holders(code, &types), ["Held", "Wrapped"]);
}

#[test]
fn unlimited_sends_are_found() {
    let code = "let a = self.send(&request, kind, jar).await;
        let b = (self.send(&request)).await;
        self.http.send_in_turn(turn, &key, builder).await;
        self.http.request_unfollowed(method, url);
        self.http.send(builder).await;
        builder.send().await;
            .send(request)
        self.http.request(Method::GET, url);
        let client = reqwest::Client::new();
        let http = HttpClient::new().unwrap();
        let client = Client::builder().build();
        reqwest::get(url).await;";
    assert_eq!(
        unlimited_sends(code),
        [
            "self.http.send(builder).await;",
            "builder.send().await;",
            ".send(request)",
            "self.http.request(Method::GET, url);",
            "let client = reqwest::Client::new();",
            "let client = Client::builder().build();",
            "reqwest::get(url).await;",
        ]
    );
}

/// The lines of `code` holding a string that starts with "must": a command, where a refusal
/// says what its field takes.
fn commanding(code: &str) -> Vec<&str> {
    (code.lines().map(str::trim))
        .filter(|line| !line.starts_with("//"))
        .filter(|line| line.contains("\"must ") || line.contains("\"Must "))
        .collect()
}

/// A refusal says what its field takes, with its bound, in the voice of a Field's `expects`
/// ("a whole number, at least 0"), never "must be".
#[test]
fn a_refusal_says_what_its_field_takes() {
    let mut found = Vec::new();
    for (relative, text) in sources(&["src"]) {
        let product = tests_start(&text).map_or(text.as_str(), |start| &text[..start]);
        for line in commanding(product) {
            found.push(format!("{relative}: {line}"));
        }
    }
    assert!(
        found.is_empty(),
        "say what the field takes, like \"an absolute path, like /media/films\": {found:#?}"
    );
}

#[test]
fn commanding_refusals_are_found() {
    let code = r#"ValidationError::new("path", "must be absolute");
        format!("must be from 1 to {MAX_PAGES}"),
        // "must be" in a comment
        ValidationError::new("path", "an absolute path, like /media/films");"#;
    assert_eq!(
        commanding(code),
        [
            r#"ValidationError::new("path", "must be absolute");"#,
            r#"format!("must be from 1 to {MAX_PAGES}"),"#,
        ]
    );
}

/// The lines of `code` with a binary unit inside a string.
fn binary_units(code: &str) -> Vec<&str> {
    (code.lines().map(str::trim))
        .filter(|line| !line.starts_with("//"))
        .filter(|line| {
            line.split_once('"').is_some_and(|(_, string)| {
                ["KiB", "MiB", "GiB", "TiB"]
                    .iter()
                    .any(|unit| string.contains(unit))
            })
        })
        .collect()
}

/// A served word writes a size as `Size::measured` does, in powers of 1,000 like every page.
/// `host_functions.rs` reads a Tracker's own `1.4 GiB`.
#[test]
fn a_served_size_is_in_powers_of_1000() {
    let mut found = Vec::new();
    for (relative, text) in sources(&["src"]) {
        if relative.ends_with("host_functions.rs") {
            continue;
        }
        let product = tests_start(&text).map_or(text.as_str(), |start| &text[..start]);
        for line in binary_units(product) {
            found.push(format!("{relative}: {line}"));
        }
    }
    assert!(found.is_empty(), "write it with Size::measured: {found:#?}");
}

#[test]
fn binary_units_are_found() {
    let code = r#"#[error("{host} answered more than {} KiB", .limit / 1024)]
        format!("the {} MiB read", BUDGET >> 20),
        // a 4 GiB file in a comment
        format!("more than {}", Size::measured(limit)),"#;
    assert_eq!(
        binary_units(code),
        [
            r#"#[error("{host} answered more than {} KiB", .limit / 1024)]"#,
            r#"format!("the {} MiB read", BUDGET >> 20),"#,
        ]
    );
}

/// The project's relay address is one constant; every other place names the constant.
#[test]
fn the_project_relay_address_is_spelled_once() {
    let address = bowerbird_metadata::PROJECT_RELAY;
    let mut code = sources(&["src", "tests"]);
    code.extend(ui_sources());
    let spelled: Vec<(&str, usize)> = (code.iter())
        .map(|(relative, text)| (relative.as_str(), text.matches(address).count()))
        .filter(|(_, count)| *count > 0)
        .collect();
    assert_eq!(
        spelled,
        [("crates/bowerbird-metadata/src/metadata_settings.rs", 1)],
        "{address} spelled outside its constant"
    );
}

/// A person edits only the workspace's `X.Y.0`; `.github/version.sh` counts the rest,
/// and every place that states a version reads `bowerbird_core::build::version()`.
#[test]
fn the_version_is_the_workspaces_x_y_0_and_stated_from_one_constant() {
    let manifest = fs::read_to_string(workspace().join("Cargo.toml")).unwrap();
    let package = manifest.split("[workspace.package]").nth(1).unwrap();
    let version = package
        .lines()
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("version = "))
        .unwrap()
        .trim_matches('"');
    let parts: Vec<&str> = version.split('.').collect();
    assert!(
        parts.len() == 3 && parts.iter().all(|p| p.parse::<u64>().is_ok()) && parts[2] == "0",
        "the workspace version is X.Y.0, not {version}"
    );

    let mut own = Vec::new();
    for entry in fs::read_dir(workspace().join("crates")).unwrap() {
        let manifest = entry.unwrap().path().join("Cargo.toml");
        let Ok(text) = fs::read_to_string(&manifest) else {
            continue;
        };
        if !text.lines().any(|line| line == "version.workspace = true") {
            own.push(manifest.display().to_string());
        }
    }
    assert!(own.is_empty(), "sets its own version: {own:#?}");

    // Split, or this file would name itself.
    let cargos = concat!("CARGO_PKG", "_VERSION");
    let stated: Vec<String> = sources(&["src", "tests", "benches"])
        .into_iter()
        .filter(|(relative, text)| {
            text.contains(cargos)
                && !relative.ends_with("bowerbird-upstream/src/metadata_types/build.rs")
        })
        .map(|(relative, _)| relative)
        .collect();
    assert!(
        stated.is_empty(),
        "state bowerbird_core::build::version(): {stated:#?}"
    );
}

/// The stamp is read in a binary's own crate only and handed down at start, so a merge
/// rebuilds the crates it changed, not all of them.
#[test]
fn every_binary_stamps_and_only_its_own_crate_reads_the_stamp() {
    // Split, or this file would name itself.
    let names = [
        concat!("BOWERBIRD", "_VERSION"),
        concat!("BOWERBIRD", "_COMMIT"),
    ];
    let files = sources(&["src", "tests", "benches"]);
    // Without the stamp a binary silently states `X.Y.0+unstamped`.
    let unstamped: Vec<&String> = files
        .iter()
        .filter(|(relative, text)| {
            (relative.ends_with("/src/main.rs") || relative.contains("/src/bin/"))
                && !(text.contains("build::stamp(")
                    && names
                        .iter()
                        .all(|name| text.contains(&format!("option_env!(\"{name}\")"))))
        })
        .map(|(relative, _)| relative)
        .collect();
    assert!(
        unstamped.is_empty(),
        "call build::stamp(option_env!(..)) first in main: {unstamped:#?}"
    );
    let readers: Vec<String> = files
        .into_iter()
        .filter(|(relative, text)| {
            !relative.starts_with("crates/bowerbird/")
                && relative != "crates/bowerbird-relay/src/main.rs"
                && names.iter().any(|name| {
                    text.lines()
                        .any(|line| line.contains(name) && line.contains("env!"))
                })
        })
        .map(|(relative, _)| relative)
        .collect();
    assert!(
        readers.is_empty(),
        "read the stamp at build time; bowerbird_core::build hands it down: {readers:#?}"
    );
}

/// No detail of a private server or a person is in the tree. Each entry names a file
/// and the one text a rule may find there.
const ALLOWED_SERVER_TEXT: &[(&str, &str)] = &[
    // The runner image's own user.
    (".github/workflows/ci-image.yml", "/home/runner"),
    // This file spells the patterns it checks.
    ("crates/bowerbird/tests/source_rules.rs", ""),
    // Made-up leaks for the check on commit messages.
    (".github/leak-check-test.sh", ""),
    // Sample addresses of the private and special blocks they refuse.
    ("crates/bowerbird-core/src/address_filter.rs", ""),
    ("crates/bowerbird-http/src/off_hosts.rs", ""),
    // The local setup's own Docker network.
    ("local/compose.yaml", "172.31.79."),
    // The packages' contact, which a deb must have.
    ("deploy/linux/nfpm.yaml", "noreply@bowerbird.sh"),
    // The public fingerprint of the key behind the packages.
    (
        "deploy/linux/rekey.sh",
        "03509942658A152152446CDD6FE828CAF7320FA5",
    ),
    (
        "docs/release.md",
        "03509942658A152152446CDD6FE828CAF7320FA5",
    ),
];

/// Domains reserved for examples and tests (RFC 2606), plus the one the first sign-in creates
/// (`root@root.local`). An entry covers its subdomains.
const ALLOWED_EMAIL_DOMAINS: &[&str] = &[
    "example.com",
    "example.org",
    "example.net",
    "example",
    "test",
    "invalid",
    "root.local",
];

/// Build output, dependencies and lock files hold nothing of ours.
fn not_ours(p: &Path) -> bool {
    p.components().any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some("target" | "node_modules" | "dist")
        )
    }) || p.file_name().is_some_and(|f| {
        let f = f.to_string_lossy();
        f.ends_with(".lock") || f.contains("-lock.") || f == "pnpm-lock.yaml"
    })
}

fn server_text_files() -> Vec<(String, String)> {
    let mut files = Vec::new();
    let root = workspace();
    for entry in fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with('.') && name != ".github" {
            continue;
        }
        if not_ours(&path) {
            continue;
        }
        if path.is_dir() {
            walk(&path, |p| !not_ours(p), &mut files);
        } else {
            files.push(path);
        }
    }
    with_text(files)
}

fn is_private_address(a: [u8; 4]) -> bool {
    a[0] == 10
        || (a[0] == 192 && a[1] == 168)
        || (a[0] == 172 && (16..=31).contains(&a[1]))
        || (a[0] == 100 && (64..=127).contains(&a[1]))
        || (a[0] == 169 && a[1] == 254)
}

/// What a line holds that the server rules forbid, as the text found.
fn server_text(relative: &str, line: &str, in_tests: bool) -> Vec<String> {
    let mut found = Vec::new();
    let words = |is: fn(char) -> bool| line.split(move |c: char| !is(c)).filter(|w| !w.is_empty());
    for word in words(|c| c.is_ascii_digit() || c == '.') {
        let word = word.trim_matches('.');
        let parts: Vec<&str> = word.split('.').collect();
        if let [a, b, c, d] = parts[..]
            && let (Ok(a), Ok(b), Ok(c), Ok(d)) = (a.parse(), b.parse(), c.parse(), d.parse())
            && is_private_address([a, b, c, d])
        {
            found.push(word.to_owned());
        }
    }
    for home in ["/Users/", "/home/"] {
        let mut rest = line;
        while let Some(at) = rest.find(home) {
            let tail = &rest[at..];
            if tail[home.len()..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                let end = tail.find(|c: char| c.is_whitespace() || "\"'`)".contains(c));
                found.push(tail[..end.unwrap_or(tail.len())].to_owned());
            }
            rest = &rest[at + home.len()..];
        }
    }
    for word in words(|c| c.is_ascii_alphanumeric() || "@._%+-".contains(c)) {
        if let Some((local, domain)) = word.split_once('@')
            && !local.is_empty()
            && let Some((_, tld)) = domain.rsplit_once('.')
            && tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic())
            && !ALLOWED_EMAIL_DOMAINS.iter().any(|allowed| {
                let domain = domain.to_ascii_lowercase();
                domain == *allowed || domain.ends_with(&format!(".{allowed}"))
            })
        {
            found.push(word.to_owned());
        }
    }
    if !in_tests && !relative.contains("/fixtures/") {
        for word in words(|c| c.is_ascii_hexdigit()) {
            // A commit pinned after `@` (an action, a source reference) is not an info hash.
            let pinned = line.contains(&format!("@{word}"));
            if word.len() == 40 && !pinned {
                found.push(word.to_owned());
            }
        }
    }
    found
        .into_iter()
        .filter(|f| {
            !ALLOWED_SERVER_TEXT
                .iter()
                .any(|(file, text)| *file == relative && (text.is_empty() || f.starts_with(text)))
        })
        .collect()
}

#[test]
fn no_private_server_details_are_in_the_tree() {
    let mut faults = Vec::new();
    for (relative, text) in server_text_files() {
        let tests_from = if relative.contains("/tests/") {
            0
        } else {
            tests_start(&text).unwrap_or(text.len())
        };
        let mut at = 0;
        for (number, line) in text.lines().enumerate() {
            let in_tests = at >= tests_from;
            at += line.len() + 1;
            // Never the text found: CI's log is public.
            if !server_text(&relative, line, in_tests).is_empty() {
                faults.push(format!("{relative}:{}", number + 1));
            }
        }
    }
    assert!(
        faults.is_empty(),
        "a private address, home folder, email address or info hash:\n{}",
        faults.join("\n")
    );
}

#[test]
fn server_text_is_found() {
    let hash = "ab".repeat(20);
    let line = |text: &str| server_text("docs/x.md", text, false);
    assert_eq!(line("host 192.168.1.20 up"), ["192.168.1.20"]);
    assert_eq!(line("addr 100.101.2.3."), ["100.101.2.3"]);
    assert!(line("addr 8.8.8.8 and 172.32.0.1 and 1.2.3.4.5").is_empty());
    assert_eq!(line("see /Users/someone/src"), ["/Users/someone/src"]);
    assert!(line("a /home/ directory").is_empty());
    assert_eq!(line("write to a@mail.org now"), ["a@mail.org"]);
    assert!(line("ada@example.com and @scope/pkg and x@1.2.3 and a@b.test").is_empty());
    assert!(line(&format!("uses: actions/checkout@{hash}")).is_empty());
    assert_eq!(line(&format!("hash {hash}")), std::slice::from_ref(&hash));
    assert!(server_text("crates/x/tests/t.rs", &hash, true).is_empty());
    assert!(
        server_text(
            ".github/workflows/ci-image.yml",
            "-path /home/runner \\",
            false
        )
        .is_empty()
    );
}

/// Each color of a light diagram and the one that takes its place on a dark page.
const DARK: &[(&str, &str)] = &[
    ("#24292f", "#e6edf3"),
    ("#57606a", "#8b949e"),
    ("#1a7f37", "#3fb950"),
    ("#cf222e", "#f85149"),
];

/// The docs' drawings are SVG pairs in `docs/diagrams`. The light one is the source: its dark
/// one is written from it here, and a stale one fails. How they look: docs/architecture/README.md.
#[test]
fn every_diagram_is_a_light_and_dark_pair_a_doc_shows() {
    let workspace = workspace();
    let mut docs = Vec::new();
    walk(&workspace.join("docs"), |_| true, &mut docs);
    walk(
        &workspace.join("crates"),
        |p| !not_ours(p) && p.ends_with("README.md"),
        &mut docs,
    );
    docs.push(workspace.join("README.md"));
    docs.push(workspace.join("local/README.md"));
    let (diagrams, docs): (Vec<_>, Vec<_>) = with_text(docs)
        .into_iter()
        .partition(|(path, _)| path.ends_with(".svg"));
    let mut faults = Vec::new();
    for (path, _) in docs.iter().filter(|(_, text)| text.contains("```mermaid")) {
        faults.push(format!("{path}: draw it as an SVG pair, not in mermaid"));
    }
    for (path, text) in &diagrams {
        let name = path.rsplit('/').next().unwrap();
        if !docs.iter().any(|(_, doc)| doc.contains(name)) {
            faults.push(format!("{path}: no doc shows it"));
        }
        if let Some(stem) = path.strip_suffix("-dark.svg") {
            if !workspace.join(format!("{stem}-light.svg")).exists() {
                faults.push(format!("{path}: no light one to write it from"));
            }
            continue;
        }
        let Some(stem) = path.strip_suffix("-light.svg") else {
            faults.push(format!("{path}: name it <doc>-light.svg"));
            continue;
        };
        let dark = DARK
            .iter()
            .fold(text.clone(), |text, (from, to)| text.replace(from, to));
        let file = workspace.join(format!("{stem}-dark.svg"));
        if fs::read_to_string(&file).ok().as_ref() != Some(&dark) {
            fs::write(&file, dark).unwrap();
            faults.push(format!(
                "{stem}-dark.svg: was stale and is now rewritten; commit it"
            ));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// A doc's relative link names a file that exists, and its `#anchor` a heading of that file.
#[test]
fn every_link_between_docs_resolves() {
    let workspace = workspace();
    let mut docs = vec![];
    walk(
        &workspace.join("docs"),
        |p| p.extension().is_some_and(|e| e == "md"),
        &mut docs,
    );
    walk(
        &workspace.join("crates"),
        |p| !not_ours(p) && p.ends_with("README.md"),
        &mut docs,
    );
    for name in [
        "README.md",
        "BEHAVIORS.md",
        "INVARIANTS.md",
        "AGENTS.md",
        "local/README.md",
    ] {
        docs.push(workspace.join(name));
    }
    let mut faults = Vec::new();
    for (path, text) in with_text(docs) {
        let from = workspace.join(&path);
        for link in links(&text) {
            let (file, anchor) = link.split_once('#').unwrap_or((link, ""));
            let target = if file.is_empty() {
                from.clone()
            } else {
                from.parent().unwrap().join(file)
            };
            let ok = target.exists()
                && (anchor.is_empty()
                    || target.extension().is_none_or(|e| e != "md")
                    || anchors(&fs::read_to_string(&target).unwrap()).contains(anchor));
            if !ok {
                faults.push(format!("{path}: {link}"));
            }
        }
    }
    assert!(faults.is_empty(), "links that lead nowhere: {faults:#?}");
}

/// The relative targets of a page's links and pictures, outside code and comments.
fn links(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let (mut fenced, mut commented) = (false, false);
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        commented |= line.starts_with("<!--");
        let skipped = fenced || commented;
        commented &= !line.ends_with("-->");
        if skipped {
            continue;
        }
        for prose in line.split('`').step_by(2) {
            for (open, close) in [("](", ')'), ("srcset=\"", '"'), ("src=\"", '"')] {
                found.extend(prose.split(open).skip(1).filter_map(|rest| {
                    let link = rest.split(close).next()?;
                    let relative = !link.contains(':') && !link.contains(' ') && !link.is_empty();
                    relative.then_some(link)
                }));
            }
        }
    }
    found
}

/// A page's heading anchors, as GitHub makes them.
fn anchors(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for heading in text.lines().filter(|line| line.starts_with('#')) {
        let heading = heading.trim_start_matches('#').trim();
        // A link in a heading counts as its text.
        let mut plain = String::new();
        let mut rest = heading;
        while let Some((before, after)) = rest.split_once("](") {
            plain.push_str(before);
            rest = after.split_once(')').map_or("", |(_, rest)| rest);
        }
        plain.push_str(rest);
        let base: String = plain
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
                _ => None,
            })
            .collect();
        let mut anchor = base.clone();
        let mut again = 0;
        while !found.insert(anchor.clone()) {
            again += 1;
            anchor = format!("{base}-{again}");
        }
    }
    found
}
