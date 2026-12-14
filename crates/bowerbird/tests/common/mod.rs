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
/// plus the `more` lines.
pub fn write_settings(dir: &Path, more: &str) {
    for folder in FOLDERS {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    std::fs::write(
        dir.join("state/settings.yaml"),
        format!("serve: {{listen: '127.0.0.1:0'}}\n{more}"),
    )
    .unwrap();
}

/// The server's address, read from its log: port 0, as a free port picked here could be
/// taken before Bowerbird binds it.
pub async fn serve(
    dir: &Path,
    envs: &[(&str, &str)],
    log: &Arc<Mutex<Vec<String>>>,
) -> (Child, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bowerbird"));
    for folder in FOLDERS {
        command
            .arg(format!("--{folder}-folder"))
            .arg(dir.join(folder));
    }
    let mut child = command
        .envs(envs.iter().copied())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (listening, listen) = tokio::sync::oneshot::channel();
    let stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    let kept = Arc::clone(log);
    std::thread::spawn(move || {
        let mut listening = Some(listening);
        for line in stderr.lines().map_while(Result::ok) {
            match serving_address(&line) {
                Some(address) if listening.is_some() => {
                    let _ = listening.take().unwrap().send(address);
                }
                _ => eprintln!("{line}"),
            }
            kept.lock().unwrap().push(line);
        }
    });
    let address = match tokio::time::timeout(WITHIN, listen).await {
        Ok(Ok(address)) => address,
        Ok(Err(_)) => panic!("Bowerbird exited before serving; its log is above"),
        Err(_) => panic!("Bowerbird not serving after {WITHIN:?}"),
    };
    (child, format!("http://{address}"))
}

/// The address a `serving` log line names.
pub fn serving_address(line: &str) -> Option<String> {
    let logged: Value = serde_json::from_str(line).ok()?;
    if logged["fields"]["message"] != "serving" {
        return None;
    }
    logged["fields"]["listen"].as_str().map(str::to_owned)
}
