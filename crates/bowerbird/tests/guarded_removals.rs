//! Clippy refuses the std and tokio functions that delete, rename or copy onto a path
//! (clippy.toml), so every such call goes through `bowerbird_library::guard` or
//! `bowerbird_core::confined`. An `#[allow]` is the way around it; this test keeps the
//! allows to those modules and to tests (#279, docs/architecture/file-safety.md).
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::fs;
use std::path::{Path, PathBuf};

const ALLOW: &str = "clippy::disallowed_methods";

/// Where product code may call them, and why.
const GUARDS: &[&str] = &[
    // The Guard: Library files.
    "crates/bowerbird-library/src/guard.rs",
    // Bowerbird's own folders.
    "crates/bowerbird-core/src/confined.rs",
    // The rename into the Library, after the Guard's `destination`, and hardlinking.
    "crates/bowerbird-placer/src/placement.rs",
    // Not the product: stands in for qBittorrent deleting its own files.
    "crates/bowerbird-stubs/src/qbittorrent.rs",
];

const REFUSED: &[&str] = &[
    "remove_file",
    "remove_dir",
    "remove_dir_all",
    "rename",
    "copy",
    "hard_link",
];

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

#[test]
fn removals_are_allowed_only_in_the_guards_and_tests() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for entry in fs::read_dir(workspace.join("crates")).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    let mut stray = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(&workspace)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if GUARDS.contains(&relative.as_str()) {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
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

    let clippy = fs::read_to_string(workspace.join("clippy.toml")).unwrap();
    for runtime in ["std", "tokio"] {
        for function in REFUSED {
            let entry = format!("path = \"{runtime}::fs::{function}\"");
            assert!(clippy.contains(&entry), "clippy.toml lost {entry}");
        }
    }
}
