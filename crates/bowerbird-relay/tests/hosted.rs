//! The relay's binary, started as the hosted image starts it.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]
use crate::common;

use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};

use common::TempDir;

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn config(dir: &Path) -> PathBuf {
    let shown = dir.display();
    let upstream = |name: &str| {
        format!(
            "[[upstream]]\nname = \"{name}\"\nbase = \"http://127.0.0.1:9\"\n\
             key_file = \"{shown}/{name}.key\"\nattach = {{ mode = \"bearer\" }}\n\
             paths = [{{ prefix = \"/movie/\" }}]\nlifetime_secs = 60\ncalls_per_second = 1.0\n"
        )
    };
    let text = format!(
        "listen = \"127.0.0.1:0\"\nmetrics_listen = \"127.0.0.1:0\"\n\
         cache_dir = \"{shown}/cache\"\nmin_version = \"0.1.0\"\n{}{}",
        upstream("tmdb"),
        upstream("tvdb")
    );
    let path = dir.join("relay.toml");
    std::fs::write(&path, text).unwrap();
    path
}

fn relay(arguments: &[&str]) -> (Running, BufReader<ChildStderr>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bowerbird-relay"))
        .args(arguments)
        .env("TMDB_TOKEN", "made-up-tmdb")
        .env("TVDB_KEY", "made-up-tvdb")
        .env("RELAY_TEST_MARK", "stays")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let said = BufReader::new(child.stderr.take().unwrap());
    (Running(child), said)
}

/// The environment the process was started with. A Mac has no `/proc`; its `ps` shows the same.
fn shown(process: &Running) -> String {
    let id = process.0.id().to_string();
    if let Ok(environment) = std::fs::read(format!("/proc/{id}/environ")) {
        return String::from_utf8_lossy(&environment).into_owned();
    }
    let out = Command::new("ps")
        .args(["eww", "-p", &id])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn hosted_writes_the_keys_to_private_files_and_serves_without_them_in_its_environment() {
    let dir = TempDir::new();
    let config = config(&dir.0);
    // One left by an earlier start, readable by all.
    let old = dir.0.join("tmdb.key");
    std::fs::write(&old, "older").unwrap();
    std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();

    let (process, said) = relay(&["hosted", config.to_str().unwrap()]);
    let mut lines = said.lines().map(Result::unwrap);
    assert!(lines.any(|line| line.contains("listening on")), "it serves");

    for (name, key) in [("tmdb", "made-up-tmdb"), ("tvdb", "made-up-tvdb")] {
        let file = dir.0.join(format!("{name}.key"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), key);
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
    let shown = shown(&process);
    assert!(
        shown.contains("RELAY_TEST_MARK=stays"),
        "it is shown: {shown}"
    );
    assert!(!shown.contains("made-up"), "{shown}");
}

#[test]
fn without_hosted_a_key_in_the_environment_is_ignored() {
    let dir = TempDir::new();
    let config = config(&dir.0);
    let (mut process, said) = relay(&[config.to_str().unwrap()]);
    assert!(!process.0.wait().unwrap().success());
    let said: String = said.lines().map(Result::unwrap).collect();
    assert!(said.contains("cannot read key_file"), "{said}");
    assert!(!dir.0.join("tmdb.key").exists());
}

#[test]
fn hosted_without_a_key_names_it_and_does_not_serve() {
    let dir = TempDir::new();
    let config = config(&dir.0);
    let out = Command::new(env!("CARGO_BIN_EXE_bowerbird-relay"))
        .args(["hosted", config.to_str().unwrap()])
        .env("TMDB_TOKEN", "made-up-tmdb")
        .env("TVDB_KEY", " ")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("TVDB_KEY is not set"), "{said}");
}
