//! `bowerbird secret set|rm|ls`: Secrets on the machine, with `serve` running or not.
//! The value comes only from standard input, so it never sits on a command line.

use std::io::{BufRead as _, IsTerminal as _, Read as _};

use anyhow::Context as _;
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
use zeroize::Zeroizing;

use crate::Folders;
use crate::arguments::SecretCommand;

/// Blocks on file I/O and standard input.
pub(crate) fn run(folders: &Folders, command: SecretCommand) -> anyhow::Result<()> {
    // Before the value is in memory.
    bowerbird_secrets::forbid_core_dumps().context("turning core dumps off")?;
    // No settings here, only `log_opened`'s warnings to show on stderr.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .try_init();
    if folders.is_new_install()? {
        folders.make_secrets()?;
    }
    let secrets = Secrets::open(&folders.key, &folders.secrets())?;
    secrets.log_opened();
    let named = |name: String| SecretName::try_new(name).map_err(anyhow::Error::msg);
    match command {
        SecretCommand::Set { name } => {
            let name = named(name)?;
            let value = read_value(&name)?;
            anyhow::ensure!(!value.is_empty(), "no value on standard input");
            secrets.set_blocking(&name, &value)?;
        }
        SecretCommand::Remove { name } => secrets.delete_blocking(&named(name)?)?,
        SecretCommand::List => {
            for name in secrets.names() {
                println!("{name}");
            }
        }
    }
    Ok(())
}

/// One line typed with echo off, or all of a pipe, checked as a value from the page is.
fn read_value(name: &SecretName) -> anyhow::Result<Plaintext> {
    let stdin = std::io::stdin();
    // Room up front: a String that grows leaves its old copy unwiped.
    let mut value = Zeroizing::new(String::with_capacity(4096));
    if !stdin.is_terminal() {
        stdin
            .lock()
            .read_to_string(&mut value)
            .context("reading standard input")?;
        return Ok(Plaintext::entered(std::mem::take(&mut *value))?);
    }
    eprint!("{name}: ");
    let before = tcgetattr(&stdin).context("reading the terminal's mode")?;
    let mut quiet = before.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    tcsetattr(&stdin, OptionalActions::Now, &quiet).context("turning echo off")?;
    let read = stdin.lock().read_line(&mut value);
    let restored = tcsetattr(&stdin, OptionalActions::Now, &before);
    eprintln!();
    read.context("reading standard input")?;
    restored.context("turning echo back on")?;
    Ok(Plaintext::entered(std::mem::take(&mut *value))?)
}
