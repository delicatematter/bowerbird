//! Starting the built binary's `serve` the way an operator does.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::io::BufRead;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

const WITHIN: Duration = Duration::from_secs(20);

pub const FOLDERS: [&str; 4] = ["state", "secrets", "cache", "key"];

/// The four folders under `dir`, with a `settings.yaml` serving on a port the system picks,
/// plus the `server` keys in `more`, as `, key: value`.
pub fn write_settings(dir: &Path, more: &str) {
    for folder in FOLDERS {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    bowerbird_settings::testing::write_settings(
        &dir.join("state"),
        &format!("server: {{listen: '127.0.0.1:0', mode: active{more}}}\n"),
    );
}

/// Each URL the process logs as `serving`, in order; closed once its stderr is.
pub type Serving = tokio::sync::mpsc::UnboundedReceiver<String>;

/// Runs `command` on the four folders under `dir` and waits for the URL it serves on, read
/// from its log: port 0, as a free port picked here could be taken before Bowerbird binds it.
pub async fn serve(
    mut command: Command,
    dir: &Path,
    log: &Arc<Mutex<Vec<String>>>,
) -> (Child, String, Serving) {
    for folder in FOLDERS {
        command
            .arg(format!("--{folder}-folder"))
            .arg(dir.join(folder));
    }
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (sender, mut serving) = tokio::sync::mpsc::unbounded_channel();
    let stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    let kept = Arc::clone(log);
    std::thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            match serving_address(&line) {
                Some(address) => {
                    let _ = sender.send(format!("http://{address}"));
                }
                None => eprintln!("{line}"),
            }
            kept.lock().unwrap().push(line);
        }
    });
    let url = serves_again(&mut serving)
        .await
        .unwrap_or_else(|| panic!("Bowerbird exited before serving; its log is above"));
    (child, url, serving)
}

/// The next URL served, or `None` once the process has exited.
pub async fn serves_again(serving: &mut Serving) -> Option<String> {
    match tokio::time::timeout(WITHIN, serving.recv()).await {
        Ok(url) => url,
        Err(_) => panic!("Bowerbird not serving after {WITHIN:?}"),
    }
}

/// The address a `serving` log line names.
fn serving_address(line: &str) -> Option<String> {
    let logged: Value = serde_json::from_str(line).ok()?;
    if logged["message"] != "serving" {
        return None;
    }
    logged["listen"].as_str().map(str::to_owned)
}
