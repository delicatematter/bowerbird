//! Starting the built binary's `serve` the way an operator does.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::io::BufRead;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

const WITHIN: Duration = Duration::from_secs(20);

/// A `settings.yaml` in `dir` keeping the data there, served on a port the system picks,
/// plus the `more` lines.
pub fn write_settings(dir: &Path, more: &str) {
    std::fs::write(
        dir.join("settings.yaml"),
        format!(
            "paths: {{data_dir: '{}'}}\nserve: {{listen: '127.0.0.1:0'}}\n{more}",
            dir.display()
        ),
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
    let mut child = Command::new(env!("CARGO_BIN_EXE_bowerbird"))
        .arg("--settings")
        .arg(dir.join("settings.yaml"))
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

fn serving_address(line: &str) -> Option<String> {
    let logged: Value = serde_json::from_str(line).ok()?;
    if logged["fields"]["message"] != "serving" {
        return None;
    }
    logged["fields"]["listen"].as_str().map(str::to_owned)
}
