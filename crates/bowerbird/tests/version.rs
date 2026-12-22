//! #2577: the version is baked in by the compiler; the environment a binary runs in has no say.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::process::Command;
use std::sync::{Arc, Mutex};

use bowerbird_core::build;
use serde_json::{Value, json};

use crate::common;
use common::{serve, write_settings};

/// The names a build is handed its version and commit under, at run time instead.
fn with_other_version(mut command: Command) -> Command {
    command
        .env("BOWERBIRD_VERSION", "9.9.9")
        .env("BOWERBIRD_COMMIT", "feedface");
    command
}

#[tokio::test]
async fn the_built_binary_states_its_built_in_version_whatever_its_environment() {
    // This process states what the binary under test was compiled with.
    build::stamp(
        option_env!("BOWERBIRD_VERSION"),
        option_env!("BOWERBIRD_COMMIT"),
    );
    let version = with_other_version(Command::new(env!("CARGO_BIN_EXE_bowerbird")))
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success(), "{version:?}");
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        format!("bowerbird {}", build::identity())
    );

    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut child, url, _) = serve(
        with_other_version(Command::new(env!("CARGO_BIN_EXE_bowerbird"))),
        dir.path(),
        &log,
    )
    .await;
    let http = reqwest::Client::new();
    let setup: Value = (http.post(format!("{url}/auth/setup")))
        .json(&json!({"email": "root@root.local", "password": "root horse"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let info: Value = (http.post(format!("{url}/api/v1/operations/system_info")))
        .bearer_auth(setup["session"].as_str().unwrap())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(info["version"], build::version(), "{info}");
    assert_eq!(info["commit"], build::commit(), "{info}");
}
