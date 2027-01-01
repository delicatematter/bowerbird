//! The key's start-up rule and `bowerbird secret`, through the built binary: a key present
//! is loaded; an empty, writable key folder gets one while no Secret exists; anything else
//! refuses by name.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::io::{BufRead as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const FOLDERS: [&str; 3] = ["config", "cache", "key"];
const MADE: &str = "made a key for secrets";
/// `serve` makes it before it binds, so every first start leaves one Secret.
const SIGNING_KEY: &str = "auth.session_signing_key.sealed";

struct Folders {
    _dir: tempfile::TempDir,
    media_path: PathBuf,
}

/// How a start ended, with everything it logged until then.
struct Started {
    served: bool,
    log: String,
}

impl Folders {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().to_owned();
        for folder in FOLDERS {
            std::fs::create_dir_all(media_path.join(folder)).unwrap();
        }
        Self {
            _dir: dir,
            media_path,
        }
    }

    fn path(&self, folder: &str) -> PathBuf {
        self.media_path.join(folder)
    }

    fn key(&self) -> PathBuf {
        self.path("key").join("key")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_bowerbird"));
        for folder in FOLDERS {
            command
                .arg(format!("--{folder}-folder"))
                .arg(self.path(folder));
        }
        command
    }

    /// `serve` until it is serving, then stopped; or until it refuses.
    fn start(&self) -> Started {
        self.start_with(&[])
    }

    fn start_with(&self, environment: &[(&str, &str)]) -> Started {
        let mut child = self
            .command()
            .env("BOWERBIRD_SERVER__LISTEN", "127.0.0.1:0")
            .envs(environment.iter().copied())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = String::new();
        let mut served = false;
        for line in std::io::BufReader::new(child.stderr.take().unwrap())
            .lines()
            .map_while(Result::ok)
        {
            log.push_str(&line);
            log.push('\n');
            if line.contains("\"serving\"") {
                served = true;
                break;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Started { served, log }
    }

    /// `bowerbird secret <args>` with `input` on standard input.
    fn secret(&self, args: &[&str], input: &str) -> Output {
        let mut child = self
            .command()
            .arg("secret")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        drop(stdin);
        child.wait_with_output().unwrap()
    }

    fn signing_key(&self) -> PathBuf {
        self.path("config/secrets").join(SIGNING_KEY)
    }
}

fn refused(started: &Started, names: &[&Path]) {
    assert!(!started.served, "started: {}", started.log);
    for name in names {
        let name = name.display().to_string();
        assert!(
            started.log.contains(&name),
            "does not name {name}: {}",
            started.log
        );
    }
}

#[test]
fn a_fresh_start_makes_the_key_once_and_a_restart_loads_it() {
    let folders = Folders::new();
    let first = folders.start();
    assert!(first.served, "{}", first.log);
    assert!(first.log.contains(MADE), "{}", first.log);
    let mode = std::fs::metadata(folders.key())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let key = std::fs::read(folders.key()).unwrap();
    let signing = std::fs::read(folders.signing_key()).unwrap();

    let again = folders.start();
    assert!(again.served, "{}", again.log);
    assert!(!again.log.contains(MADE), "{}", again.log);
    assert_eq!(std::fs::read(folders.key()).unwrap(), key);
    assert_eq!(std::fs::read(folders.signing_key()).unwrap(), signing);
}

#[test]
fn a_variable_no_setting_has_refuses_the_start() {
    let folders = Folders::new();
    let started = folders.start_with(&[("BOWERBIRD_SERVER__LISTENS", "127.0.0.1:0")]);
    assert!(!started.served, "{}", started.log);
    let named = started.log.contains("BOWERBIRD_SERVER__LISTENS");
    assert!(named, "{}", started.log);
}

#[test]
fn help_touches_no_folder() {
    let folders = Folders::new();
    let help = folders.command().arg("--help").output().unwrap();
    assert!(help.status.success(), "{help:?}");
    assert!(!folders.key().exists(), "--help made a key");
}

/// `bowerbird secret` seals, lists and removes with the instance's key; the value comes
/// from standard input with the trailing line ending dropped.
#[test]
fn the_secret_command_sets_lists_and_removes() {
    let folders = Folders::new();
    assert!(folders.start().served);
    let secret = |args: &[&str], input: &str| folders.secret(args, input);
    let set = secret(&["set", "tracker.x.api_key"], "from a pipe\n");
    assert!(set.status.success(), "{set:?}");
    let listed = secret(&["ls"], "");
    assert_eq!(
        String::from_utf8(listed.stdout).unwrap(),
        "auth.session_signing_key\ntracker.x.api_key\nwebhook.signing_key\n"
    );
    let secrets =
        bowerbird_secrets::Secrets::open(&folders.path("key"), &folders.path("config/secrets"))
            .unwrap();
    let name = bowerbird_secrets::SecretName::try_new("tracker.x.api_key").unwrap();
    assert!(secrets.peek(&name).unwrap().expose() == "from a pipe");

    let empty = secret(&["set", "y"], "\n");
    assert!(!empty.status.success(), "an empty value was set");
    let removed = secret(&["rm", "tracker.x.api_key"], "");
    assert!(removed.status.success(), "{removed:?}");
    assert!(!secrets.is_set(&name));
    assert!(folders.start().served, "the key still opens the rest");
}

#[test]
fn a_secret_set_before_the_first_start_is_kept_by_it() {
    let folders = Folders::new();
    let set = folders.secret(&["set", "tmdb.api_key"], "early\n");
    assert!(set.status.success(), "{set:?}");
    let first = folders.start();
    assert!(first.served, "{}", first.log);
    let listed = folders.secret(&["ls"], "");
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.contains("tmdb.api_key"), "{listed}");
}

/// Else every secret would be gone with nothing said.
#[test]
fn a_database_without_its_secrets_folder_refuses_naming_it() {
    let folders = Folders::new();
    assert!(folders.start().served);
    let secrets = folders.path("config/secrets");
    std::fs::rename(&secrets, folders.media_path.join("moved")).unwrap();
    refused(&folders.start(), &[&secrets]);
    assert!(!folders.secret(&["ls"], "").status.success());
    assert!(!secrets.exists(), "made an empty one");
}

#[test]
fn secrets_without_their_key_refuse_naming_both_and_make_no_key() {
    let folders = Folders::new();
    assert!(folders.start().served);
    let file = folders.signing_key();
    let moved = folders.media_path.join("key.moved");
    std::fs::rename(folders.key(), &moved).unwrap();

    refused(&folders.start(), &[&folders.key(), &file]);
    assert!(!folders.key().exists(), "made a key over secrets");

    // Another key does not open them either.
    let other = Folders::new();
    assert!(other.start().served);
    std::fs::copy(other.key(), folders.key()).unwrap();
    refused(&folders.start(), &[&folders.key(), &file]);

    // Nor does a key it cannot read.
    std::fs::rename(&moved, folders.key()).unwrap();
    assert!(folders.start().served, "its own key opens them");
    if !is_media_path() {
        let unreadable = std::fs::Permissions::from_mode(0o000);
        std::fs::set_permissions(folders.key(), unreadable).unwrap();
        refused(&folders.start(), &[&folders.key(), &file]);
    }
}

#[test]
fn no_key_and_no_usable_key_folder_refuses_naming_it() {
    let folders = Folders::new();
    std::fs::remove_dir(folders.path("key")).unwrap();
    refused(&folders.start(), &[&folders.path("key")]);

    std::fs::create_dir(folders.path("key")).unwrap();
    std::fs::write(folders.path("key").join("other"), "").unwrap();
    refused(&folders.start(), &[&folders.path("key")]);
    std::fs::remove_file(folders.path("key").join("other")).unwrap();
    std::fs::create_dir(folders.path("key").join("lost+found")).unwrap();

    if !is_media_path() {
        let read_only = std::fs::Permissions::from_mode(0o555);
        std::fs::set_permissions(folders.path("key"), read_only).unwrap();
        refused(&folders.start(), &[&folders.path("key")]);
        assert!(!folders.key().exists());
    }
}

/// Media path ignores file modes.
fn is_media_path() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|output| output.stdout.trim_ascii() == b"0")
}
