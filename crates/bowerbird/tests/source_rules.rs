//! Rules about the workspace's own source that clippy cannot state.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::fs;
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Each `.rs` file under `crates/*/<part>`, by its path from the workspace, with its text.
fn sources(parts: &[&str]) -> Vec<(String, String)> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    let workspace = workspace();
    let mut files = Vec::new();
    for entry in fs::read_dir(workspace.join("crates")).unwrap() {
        let crate_dir = entry.unwrap().path();
        for part in parts {
            if crate_dir.join(part).is_dir() {
                walk(&crate_dir.join(part), &mut files);
            }
        }
    }
    files
        .into_iter()
        .map(|path| {
            let relative = path.strip_prefix(&workspace).unwrap();
            let relative = relative.to_string_lossy().into_owned();
            (relative, fs::read_to_string(&path).unwrap())
        })
        .collect()
}

/// The test code in a file: all of it under `tests/`, else its `mod tests`, which is the
/// last thing in a file. A test module by another name, or with an attribute between
/// `#[cfg(test)]` and `mod tests {`, is missed.
fn test_code(relative: &str, text: &str) -> Option<String> {
    if relative.contains("/tests/") {
        return Some(text.to_owned());
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = (1..lines.len())
        .find(|&i| lines[i].trim() == "mod tests {" && lines[i - 1].starts_with("#[cfg(test)]"))?;
    Some(lines[start..].join("\n"))
}

/// A test waits for a condition, never for a length of time: a sleep is too short on a
/// loaded machine and too long everywhere else (#306). Poll the condition on an interval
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

const ALLOW: &str = "clippy::disallowed_methods";

/// Where product code may call them, and why.
const GUARDS: &[&str] = &[
    // The Guard: Library files.
    "crates/bowerbird-library/src/guard.rs",
    // Bowerbird's own folders.
    "crates/bowerbird-core/src/confined.rs",
    // The rename into the Library, after the Guard's `destination`, and hardlinking.
    "crates/bowerbird-placer/src/placement.rs",
];

const REFUSED: &[&str] = &[
    "remove_file",
    "remove_dir",
    "remove_dir_all",
    "rename",
    "copy",
    "hard_link",
];

/// Clippy refuses the std and tokio functions that delete, rename or copy onto a path
/// (clippy.toml), so every such call goes through `bowerbird_library::guard` or
/// `bowerbird_core::confined`. An `#[allow]` is the way around it; this keeps the allows
/// to those modules and to tests (#279, docs/architecture/file-safety.md).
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
