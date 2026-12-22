//! `bowerbird-relay hosted <config>`: how the relay starts on Cloudflare, which can hand a
//! container its keys only as environment variables.
//!
//! It writes them to the config's key files and runs this binary again without them. Removing a
//! variable from a running process would leave it readable in `/proc/<pid>/environ`.

use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{Startup, StartupError};

/// The argument that asks for it. Without it a key in the environment is never read.
pub const MODE: &str = "hosted";

/// The Worker's secrets (`deploy/relay/wrangler.jsonc`), each with the upstream it is for.
const KEYS: [(&str, &str); 2] = [("TMDB_TOKEN", "tmdb"), ("TVDB_KEY", "tvdb")];

#[derive(Debug, thiserror::Error)]
pub enum HostedError {
    #[error("read config {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("config: {0}")]
    Config(#[from] StartupError),
    #[error("{0} is not set, or is empty")]
    NoKey(&'static str),
    #[error("the config has no upstream {0}")]
    NoUpstream(&'static str),
    #[error("write key_file of upstream {upstream}: {source}")]
    Write {
        upstream: &'static str,
        source: io::Error,
    },
    #[error("start the relay again: {0}")]
    Again(io::Error),
}

/// Returns only on failure: otherwise this process has become the relay.
pub fn start(config: &Path) -> HostedError {
    match write_keys(config, |name| std::env::var(name).ok()) {
        Ok(()) => HostedError::Again(run_again(config)),
        Err(error) => error,
    }
}

fn write_keys(path: &Path, variable: impl Fn(&str) -> Option<String>) -> Result<(), HostedError> {
    let text = fs::read_to_string(path).map_err(|source| HostedError::Read {
        path: path.to_owned(),
        source,
    })?;
    let config = Startup::from_toml(&text)?;
    for (name, upstream) in KEYS {
        let key = variable(name)
            .filter(|key| !key.trim().is_empty())
            .ok_or(HostedError::NoKey(name))?;
        let file = (config.upstreams.iter())
            .find(|configured| configured.name == upstream)
            .map(|configured| &configured.key_file)
            .ok_or(HostedError::NoUpstream(upstream))?;
        write_key(file, &key).map_err(|source| HostedError::Write { upstream, source })?;
    }
    Ok(())
}

fn write_key(file: &Path, key: &str) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(file)?;
    // `mode` is only for a new file: one already there keeps its own.
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(key.as_bytes())
}

fn run_again(config: &Path) -> io::Error {
    let binary = match std::env::current_exe() {
        Ok(binary) => binary,
        Err(error) => return error,
    };
    let mut relay = Command::new(binary);
    relay.arg(config);
    for (name, _) in KEYS {
        relay.env_remove(name);
    }
    relay.exec()
}
