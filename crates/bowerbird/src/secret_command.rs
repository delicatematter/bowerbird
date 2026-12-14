//! `bowerbird secret set|rm|ls`: Secrets on the machine, with `serve` running or not.
//! The value comes only from standard input, so it never sits on a command line.

use std::io::{BufRead as _, IsTerminal as _, Read as _};

use anyhow::Context as _;
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use clap::{Arg, ArgMatches, Command};
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
use zeroize::Zeroizing;

use crate::Folders;

pub(crate) fn command() -> Command {
    let name = || Arg::new("name").required(true).value_name("NAME");
    Command::new("secret")
        .about("Sets, removes or lists Secrets in the secrets folder")
        .subcommand_required(true)
        .subcommand(
            Command::new("set")
                .about("Seals the value on standard input as the Secret NAME")
                .arg(name()),
        )
        .subcommand(
            Command::new("rm")
                .about("Removes the Secret NAME")
                .arg(name()),
        )
        .subcommand(Command::new("ls").about("Lists every Secret's name"))
}

/// Blocks on file I/O and standard input.
pub(crate) fn run(folders: &Folders, args: &ArgMatches) -> anyhow::Result<()> {
    // Before the value is in memory.
    bowerbird_secrets::forbid_core_dumps().context("turning core dumps off")?;
    // No settings here, only `log_opened`'s warnings to show on stderr.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .try_init();
    let secrets = Secrets::open(&folders.key, &folders.secrets)?;
    secrets.log_opened();
    let name = |args: &ArgMatches| -> anyhow::Result<SecretName> {
        let raw = args.get_one::<String>("name").cloned().unwrap_or_default();
        SecretName::try_new(raw).map_err(anyhow::Error::msg)
    };
    match args.subcommand() {
        Some(("set", args)) => {
            let name = name(args)?;
            let value = read_value(&name)?;
            anyhow::ensure!(!value.is_empty(), "no value on standard input");
            secrets.set_blocking(&name, &value)?;
        }
        Some(("rm", args)) => secrets.delete_blocking(&name(args)?)?,
        Some(("ls", _)) => {
            for name in secrets.names() {
                println!("{name}");
            }
        }
        _ => anyhow::bail!("bowerbird secret set|rm|ls"),
    }
    Ok(())
}

/// One line typed with echo off, or all of a pipe. `Plaintext::new` then drops trailing
/// line endings, as it does for a value from the page.
fn read_value(name: &SecretName) -> anyhow::Result<Plaintext> {
    let stdin = std::io::stdin();
    // Room up front: a String that grows leaves its old copy unwiped.
    let mut value = Zeroizing::new(String::with_capacity(4096));
    if !stdin.is_terminal() {
        stdin
            .lock()
            .read_to_string(&mut value)
            .context("reading standard input")?;
        return Ok(Plaintext::new(std::mem::take(&mut *value)));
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
    Ok(Plaintext::new(std::mem::take(&mut *value)))
}
