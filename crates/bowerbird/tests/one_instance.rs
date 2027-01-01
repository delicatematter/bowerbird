//! One Bowerbird runs on a config folder at a time (BEHAVIORS 9.38), through the built binary.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use crate::common;
use common::{FOLDERS, serve, write_settings};

/// Ends its process, by PID, however the test ends.
struct Running {
    child: Child,
    url: String,
    _serving: common::Serving,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bowerbird"))
}

async fn start(dir: &Path) -> Running {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (child, url, _serving) = serve(binary(), dir, &log).await;
    Running {
        child,
        url,
        _serving,
    }
}

/// A `serve` that is meant to end at once; killed by PID if it does not.
fn start_refused(dir: &Path) -> Output {
    let mut command = binary();
    for folder in FOLDERS {
        command
            .arg(format!("--{folder}-folder"))
            .arg(dir.join(folder));
    }
    let child = command
        .args(["--listen", "127.0.0.1:0"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(20)) {
        Ok(output) => output.unwrap(),
        Err(_) => {
            let _ = Command::new("kill").arg(pid.to_string()).status();
            panic!("the second start did not end");
        }
    }
}

async fn answers(running: &Running) -> bool {
    let health = format!("{}/health", running.url);
    reqwest::get(health)
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// Every file of the config folder with its bytes.
fn config_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir.join("config"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read(entry.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[tokio::test]
async fn a_second_serve_on_one_folder_ends_naming_it_and_the_first_keeps_answering() {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let first = start(dir.path()).await;
    let before = config_files(dir.path());

    let second = start_refused(dir.path());

    assert!(!second.status.success(), "{:?}", second.status);
    let log = String::from_utf8_lossy(&second.stderr);
    let state = dir.path().join("config");
    assert!(log.contains(&state.display().to_string()), "{log}");
    assert_eq!(log.trim().lines().count(), 1, "{log}");
    assert!(answers(&first).await);
    let names = |files: &[(String, Vec<u8>)]| files.iter().map(|f| f.0.clone()).collect::<Vec<_>>();
    assert_eq!(
        names(&config_files(dir.path())),
        names(&before),
        "the second made a file"
    );
}

#[tokio::test]
async fn a_refused_serve_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let lock = std::fs::File::create(dir.path().join("config/bowerbird.lock")).unwrap();
    lock.lock().unwrap();
    let before = config_files(dir.path());

    let second = start_refused(dir.path());

    assert!(!second.status.success(), "{:?}", second.status);
    assert_eq!(config_files(dir.path()), before);
}

#[tokio::test]
async fn a_serve_killed_without_a_clean_end_leaves_nothing_that_stops_the_next() {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let mut first = start(dir.path()).await;
    first.child.kill().unwrap();
    first.child.wait().unwrap();

    let next = start(dir.path()).await;

    assert!(answers(&next).await);
}

#[tokio::test]
async fn two_config_folders_run_side_by_side() {
    let one = tempfile::tempdir().unwrap();
    let two = tempfile::tempdir().unwrap();
    write_settings(one.path(), "");
    write_settings(two.path(), "");
    let first = start(one.path()).await;
    let second = start(two.path()).await;

    assert!(answers(&first).await);
    assert!(answers(&second).await);
}
