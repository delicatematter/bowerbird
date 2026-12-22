//! A saved setting that needs a restart runs the built binary again in place, under the
//! limits a hardened container sets, as far as an unprivileged test can set them. image.yml
//! runs the same check on the published image (docs/architecture/ci.md).
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::common;
use common::{Serving, serve, serves_again, write_settings};

const SAVE: &str = "/api/v1/operations/settings_save";

struct Bowerbird {
    child: Child,
    serving: Serving,
    log: Arc<Mutex<Vec<String>>>,
    url: String,
    http: reqwest::Client,
}

impl Drop for Bowerbird {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Bowerbird {
    async fn start(binary: &Path, dir: &Path) -> Self {
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let (child, url, serving) = serve(hardened(binary), dir, &log).await;
        Self {
            child,
            serving,
            log,
            url,
            http: reqwest::Client::new(),
        }
    }

    async fn post(&self, path: &str, session: Option<&str>, body: Value) -> (StatusCode, Value) {
        let mut request = self.http.post(format!("{}{path}", self.url)).json(&body);
        if let Some(session) = session {
            request = request.bearer_auth(session);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    async fn setup(&self) -> String {
        let person = json!({"email": "test@example.com", "password": "first horse"});
        let (status, body) = self.post("/auth/setup", None, person).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["session"].as_str().unwrap().to_owned()
    }

    /// `system_info`'s mode, asked with `session`.
    async fn mode(&self, session: &str) -> String {
        let info = "/api/v1/operations/system_info";
        let (status, body) = self.post(info, Some(session), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["mode"].as_str().unwrap().to_owned()
    }

    async fn save_shadow(&self, session: &str) {
        let input = json!({"values": {"server.mode": "shadow"}});
        let (status, body) = self.post(SAVE, Some(session), input).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["errors"], json!([]), "{body}");
        assert_eq!(body["restarting"], true, "{body}");
    }
}

/// `binary` with no new privileges and no inheritable capabilities. `setpriv` execs, so the
/// PID is Bowerbird's.
#[cfg(target_os = "linux")]
fn hardened(binary: &Path) -> Command {
    let mut command = Command::new("setpriv");
    command
        .args(["--no-new-privs", "--inh-caps=-all", "--"])
        .arg(binary);
    command
}

/// No `setpriv` off Linux.
#[cfg(not(target_os = "linux"))]
fn hardened(binary: &Path) -> Command {
    Command::new(binary)
}

/// A copy of the built binary in `dir`, so its mode can change under one test alone.
fn own_binary(dir: &Path) -> PathBuf {
    let binary = dir.join("bowerbird");
    std::fs::copy(env!("CARGO_BIN_EXE_bowerbird"), &binary).unwrap();
    set_mode(&binary, 0o755);
    binary
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// This user cannot write `/`.
fn assert_root_read_only() {
    let probe = Path::new("/bowerbird-probe");
    let wrote = std::fs::write(probe, b"");
    let _ = std::fs::remove_file(probe);
    assert!(wrote.is_err(), "this user can write the root filesystem");
}

#[tokio::test]
async fn a_save_that_needs_a_restart_runs_the_same_process_again() {
    assert_root_read_only();
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let binary = Path::new(env!("CARGO_BIN_EXE_bowerbird"));
    let mut bowerbird = Bowerbird::start(binary, dir.path()).await;
    let pid = bowerbird.child.id();
    let session = bowerbird.setup().await;
    assert_eq!(bowerbird.mode(&session).await, "active");

    bowerbird.save_shadow(&session).await;
    bowerbird.url = serves_again(&mut bowerbird.serving)
        .await
        .unwrap_or_else(|| panic!("the process exited instead of running itself again"));

    assert!(bowerbird.child.try_wait().unwrap().is_none());
    assert_eq!(bowerbird.child.id(), pid);
    assert_eq!(
        bowerbird.mode(&session).await,
        "shadow",
        "the saved value, with the Session from before"
    );
}

/// A binary that can no longer be run is the nearest stand-in for a container without `/proc`.
#[tokio::test]
async fn a_refused_restart_exits_saying_why_and_the_next_start_runs_the_saved_value() {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let binary = own_binary(dir.path());
    let mut bowerbird = Bowerbird::start(&binary, dir.path()).await;
    let session = bowerbird.setup().await;

    set_mode(&binary, 0o644);
    bowerbird.save_shadow(&session).await;
    // The channel closes once the process's stderr does, after its last line is kept.
    let next = serves_again(&mut bowerbird.serving).await;
    assert_eq!(next, None, "the process served again");
    let status = bowerbird.child.wait().unwrap();
    assert!(!status.success(), "{status}");
    let last = bowerbird.log.lock().unwrap().last().cloned().unwrap();
    assert!(
        last.starts_with("Error: restarting ") && last.contains("os error 13"),
        "{last}"
    );

    set_mode(&binary, 0o755);
    let again = Bowerbird::start(&binary, dir.path()).await;
    assert_eq!(
        again.mode(&session).await,
        "shadow",
        "the saved value, with the Session from before"
    );
}
