//! The key's start-up rule, through the built binary: a key present is loaded; an empty,
//! writable key folder gets one while no Secret exists; anything else refuses by name.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::io::BufRead as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FOLDERS: [&str; 4] = ["state", "secrets", "cache", "key"];
const MADE: &str = "made a key for Secrets";
/// `serve` makes it before it binds, so every first start leaves one Secret.
const SIGNING_KEY: &str = "session-signing-key.age";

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
        self.path("key").join("key.txt")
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
        let mut child = self
            .command()
            .env("BOWERBIRD_SERVE__LISTEN", "127.0.0.1:0")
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

    fn signing_key(&self) -> PathBuf {
        self.path("secrets").join(SIGNING_KEY)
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
    let key = std::fs::read_to_string(folders.key()).unwrap();
    let signing = std::fs::read(folders.signing_key()).unwrap();

    let again = folders.start();
    assert!(again.served, "{}", again.log);
    assert!(!again.log.contains(MADE), "{}", again.log);
    assert_eq!(std::fs::read_to_string(folders.key()).unwrap(), key);
    assert_eq!(std::fs::read(folders.signing_key()).unwrap(), signing);
}

/// #686
#[test]
fn a_config_key_left_out_at_start_is_logged() {
    let folders = Folders::new();
    let profiles = folders.path("state").join("config").join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("hd.yaml"),
        "levels: [{resolution: 1080p}]\nrenamed_key: 1\n",
    )
    .unwrap();
    let started = folders.start();
    assert!(started.served, "{}", started.log);
    let line = started
        .log
        .lines()
        .find(|line| line.contains("unknown key; left out"));
    assert!(
        line.is_some_and(|line| line.contains("profiles/hd.yaml") && line.contains("renamed_key")),
        "{}",
        started.log
    );
}

#[test]
fn help_touches_no_folder() {
    let folders = Folders::new();
    let help = folders.command().arg("--help").output().unwrap();
    assert!(help.status.success(), "{help:?}");
    assert!(!folders.key().exists(), "--help made a key");
}

/// A Secret's file is standard age: the `age` CLI opens it with the key file.
#[test]
fn the_age_cli_opens_a_secret() {
    let folders = Folders::new();
    let started = folders.start();
    assert!(started.served, "{}", started.log);
    let file = folders.signing_key();
    let bytes = std::fs::read(&file).unwrap();
    assert!(
        bytes.starts_with(b"age-encryption.org/v1\n"),
        "not binary age"
    );
    let opened = Command::new("age")
        .arg("-d")
        .arg("-i")
        .arg(folders.key())
        .arg(&file)
        .output()
        .expect("the age CLI");
    assert!(opened.status.success(), "{opened:?}");
    // 32 bytes, base64url without padding.
    assert_eq!(opened.stdout.len(), 43, "{opened:?}");
}

#[test]
fn secrets_without_their_key_refuse_naming_both_and_make_no_key() {
    let folders = Folders::new();
    assert!(folders.start().served);
    let file = folders.signing_key();
    let moved = folders.media_path.join("key.txt.moved");
    std::fs::rename(folders.key(), &moved).unwrap();

    refused(&folders.start(), &[&folders.key(), &file]);
    assert!(!folders.key().exists(), "made a key over Secrets");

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
