//! A test waits for a condition, never for a length of time: a sleep is too short on a
//! loaded machine and too long everywhere else (#306). `bowerbird_stubs::wait::until` is
//! the one wait; the worker's own pace is `Bowerbird::rounds` in stubs_flow.rs, and timers
//! a test drives use a fake clock.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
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

#[test]
fn no_test_sleeps() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for entry in fs::read_dir(workspace.join("crates")).unwrap() {
        let crate_dir = entry.unwrap().path();
        for part in ["src", "tests"] {
            if crate_dir.join(part).is_dir() {
                rust_files(&crate_dir.join(part), &mut files);
            }
        }
    }
    let mut slept = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(&workspace)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if relative.ends_with("tests/no_sleeps.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let Some(code) = test_code(&relative, &text) else {
            continue;
        };
        for line in code.lines().filter(|line| line.contains("sleep(")) {
            slept.push(format!("{relative}: {}", line.trim()));
        }
    }
    assert!(
        slept.is_empty(),
        "wait with bowerbird_stubs::wait::until instead: {slept:#?}"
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
