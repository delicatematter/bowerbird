//! The command line: `bowerbird [--log-level LEVEL] [--<name>-folder FOLDER]...` starts it,
//! and `bowerbird secret set|rm|ls` works on Secrets.

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;

use crate::folders::{self, Folders};

/// The one setting with a flag (#1348).
pub(crate) const LOG_LEVEL: &str = "log-level";
const LOG_LEVEL_HELP: &str =
    "debug, info, warn, error or fatal; wins over BOWERBIRD_SERVER__LOG_LEVEL and settings.yaml";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Arguments {
    pub(crate) folders: Folders,
    pub(crate) log_level: Option<String>,
    /// `None` starts Bowerbird.
    pub(crate) secret: Option<SecretCommand>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SecretCommand {
    Set { name: String },
    Remove { name: String },
    List,
}

/// Why there are no [`Arguments`].
#[derive(Debug, PartialEq, Eq)]
enum Stop {
    /// Help or the version, for standard output.
    Asked(String),
    /// For standard error.
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Start,
    Secret,
    Set,
    Remove,
    List,
}

impl Command {
    /// As typed, with what follows it.
    fn usage(self) -> (&'static str, &'static str) {
        match self {
            Self::Start => ("bowerbird", "[OPTIONS] [COMMAND]"),
            Self::Secret => ("bowerbird secret", "[OPTIONS] <COMMAND>"),
            Self::Set => ("bowerbird secret set", "[OPTIONS] <NAME>"),
            Self::Remove => ("bowerbird secret rm", "[OPTIONS] <NAME>"),
            Self::List => ("bowerbird secret ls", "[OPTIONS]"),
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Start => "Finds, fetches and files media: serves REST, MCP and the UI over HTTP.",
            Self::Secret => "Sets, removes or lists Secrets in the secrets folder",
            Self::Set => "Seals the value on standard input as the Secret NAME",
            Self::Remove => "Removes the Secret NAME",
            Self::List => "Lists every Secret's name",
        }
    }

    fn subcommands(self) -> &'static [(&'static str, Command)] {
        match self {
            Self::Start => &[("secret", Self::Secret)],
            Self::Secret => &[("set", Self::Set), ("rm", Self::Remove), ("ls", Self::List)],
            Self::Set | Self::Remove | Self::List => &[],
        }
    }

    fn subcommand(self, word: &OsStr) -> Option<Command> {
        let mut subcommands = self.subcommands().iter();
        let found = subcommands.find(|(name, _)| word == OsStr::new(name));
        found.map(|(_, command)| *command)
    }

    fn help(self) -> String {
        let (path, rest) = self.usage();
        let mut help = format!("{}\n\nUsage: {path} {rest}\n", self.about());
        if !self.subcommands().is_empty() {
            help.push_str("\nCommands:\n");
            for (name, command) in self.subcommands() {
                help.push_str(&format!("  {name:<6}  {}\n", command.about()));
            }
            help.push_str("  help    Prints this, or the help of a command\n");
        }
        help.push_str("\nOptions:\n");
        let mut option = |flag: &str, about: &str| {
            help.push_str(&format!("  {flag:<29}  {about}\n"));
        };
        if self == Self::Start {
            option(&format!("    --{LOG_LEVEL} <LEVEL>"), LOG_LEVEL_HELP);
        }
        for (flag, default, about) in folders::FLAGS {
            let about = format!("{about} [default: {default}]");
            option(&format!("    --{flag} <FOLDER>"), &about);
        }
        option("-h, --help", "Print help");
        if self == Self::Start {
            option("-V, --version", "Print version");
        }
        help
    }

    fn refuse(self, why: impl std::fmt::Display) -> Stop {
        let (path, rest) = self.usage();
        Stop::Refused(format!(
            "error: {why}\n\nUsage: {path} {rest}\n\nFor more information, try '--help'.\n"
        ))
    }
}

/// This process's arguments. Help, the version and a refusal are printed and end the process.
pub(crate) fn from_command_line() -> Arguments {
    let stop = match parse(std::env::args_os().skip(1)) {
        Ok(arguments) => return arguments,
        Err(stop) => stop,
    };
    // A closed pipe, as of `--help | head -1`, is no error.
    let code = match stop {
        Stop::Asked(text) => {
            let _ = std::io::stdout().write_all(text.as_bytes());
            0
        }
        Stop::Refused(text) => {
            let _ = std::io::stderr().write_all(text.as_bytes());
            2
        }
    };
    std::process::exit(code)
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Arguments, Stop> {
    let mut args = args.into_iter().peekable();
    let mut command = Command::Start;
    let mut paths = folders::FLAGS.map(|(_, default, _)| PathBuf::from(default));
    let mut log_level = None;
    let mut name = None;
    let mut given = Vec::new();
    let mut only_words = false;
    while let Some(arg) = args.next() {
        let shown = arg.display();
        if only_words || !is_flag(&arg) {
            if let Some(next) = command.subcommand(&arg).filter(|_| !only_words) {
                command = next;
                // A folder flag may stand on both sides of a command; the later one counts.
                given.clear();
            } else if arg == "help" && !only_words && !command.subcommands().is_empty() {
                return Err(help_of(command, args));
            } else if matches!(command, Command::Set | Command::Remove) && name.is_none() {
                let word = arg.to_str().map(str::to_owned);
                name = Some(word.ok_or_else(|| command.refuse("NAME is not UTF-8"))?);
            } else if only_words || command.subcommands().is_empty() {
                return Err(command.refuse(format!("unexpected argument '{shown}' found")));
            } else {
                return Err(command.refuse(format!("unrecognized subcommand '{shown}'")));
            }
            continue;
        }
        match arg.to_str() {
            Some("--") => {
                only_words = true;
                continue;
            }
            Some("-h" | "--help") => return Err(Stop::Asked(command.help())),
            Some("-V" | "--version") if command == Command::Start => {
                let version = bowerbird_core::build::identity();
                return Err(Stop::Asked(format!("bowerbird {version}\n")));
            }
            _ => {}
        }
        let (flag, inline) = split(&arg);
        let folder = folders::FLAGS
            .iter()
            .position(|(name, _, _)| flag.strip_prefix(b"--") == Some(name.as_bytes()));
        let is_level =
            command == Command::Start && flag.strip_prefix(b"--") == Some(LOG_LEVEL.as_bytes());
        if folder.is_none() && !is_level {
            let flag = OsStr::from_bytes(flag).display();
            return Err(command.refuse(format!("unexpected argument '{flag}' found")));
        }
        let flag = OsStr::from_bytes(flag).to_owned();
        let shown = flag.display();
        let value = match inline {
            Some(value) => Some(value.to_owned()),
            None => args.next_if(|next| !is_flag(next)),
        };
        // An empty folder would be the working directory.
        let value = value
            .filter(|value| is_level || !value.is_empty())
            .ok_or_else(|| command.refuse(format!("a value is required for '{shown}'")))?;
        if given.contains(&flag) {
            let why = format!("the argument '{shown}' cannot be used multiple times");
            return Err(command.refuse(why));
        }
        if let Some(path) = folder.and_then(|at| paths.get_mut(at)) {
            *path = PathBuf::from(value);
        } else {
            let level = value.into_string();
            log_level = Some(level.map_err(|_| command.refuse("LEVEL is not UTF-8"))?);
        }
        given.push(flag);
    }
    let secret = match (command, name) {
        (Command::Start, _) => None,
        (Command::Set, Some(name)) => Some(SecretCommand::Set { name }),
        (Command::Remove, Some(name)) => Some(SecretCommand::Remove { name }),
        (Command::List, _) => Some(SecretCommand::List),
        (Command::Secret, _) => return Err(command.refuse("a command is required: set, rm or ls")),
        (Command::Set | Command::Remove, None) => {
            return Err(command.refuse("NAME is required"));
        }
    };
    let [state, secrets, cache, key] = paths;
    Ok(Arguments {
        folders: Folders {
            state,
            secrets,
            cache,
            key,
        },
        log_level,
        secret,
    })
}

/// `-` alone is a word.
fn is_flag(arg: &OsStr) -> bool {
    arg.len() > 1 && arg.as_bytes().starts_with(b"-")
}

/// `--flag=value` in its two halves.
fn split(arg: &OsStr) -> (&[u8], Option<&OsStr>) {
    let bytes = arg.as_bytes();
    let mut halves = bytes.splitn(2, |byte| *byte == b'=');
    let flag = halves.next().unwrap_or(bytes);
    (flag, halves.next().map(OsStr::from_bytes))
}

/// `help secret set`: the help of the command the words after `help` name.
fn help_of(mut command: Command, words: impl Iterator<Item = OsString>) -> Stop {
    for word in words {
        match command.subcommand(&word) {
            Some(next) => command = next,
            None => {
                return command.refuse(format!("unrecognized subcommand '{}'", word.display()));
            }
        }
    }
    Stop::Asked(command.help())
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt as _;

    use super::*;

    fn read(line: &[&str]) -> Result<Arguments, Stop> {
        parse(line.iter().map(OsString::from))
    }

    fn refused(line: &[&str]) -> String {
        match read(line) {
            Err(Stop::Refused(why)) => why,
            other => panic!("{line:?} is not refused: {other:?}"),
        }
    }

    fn asked(line: &[&str]) -> String {
        match read(line) {
            Err(Stop::Asked(text)) => text,
            other => panic!("{line:?} prints nothing: {other:?}"),
        }
    }

    #[test]
    fn no_arguments_start_it_on_the_fixed_folders() {
        let arguments = read(&[]).unwrap();
        assert_eq!(arguments.folders.state, PathBuf::from("/state"));
        assert_eq!(arguments.folders.secrets, PathBuf::from("/secrets"));
        assert_eq!(arguments.folders.cache, PathBuf::from("/cache"));
        assert_eq!(arguments.folders.key, PathBuf::from("/key"));
        assert_eq!((arguments.log_level, arguments.secret), (None, None));
    }

    #[test]
    fn a_value_follows_its_flag_or_an_equals_sign() {
        for line in [
            &["--state-folder", "/a=b", "--log-level", "debug"][..],
            &["--log-level=debug", "--state-folder=/a=b"],
        ] {
            let arguments = read(line).unwrap();
            assert_eq!(arguments.folders.state, PathBuf::from("/a=b"), "{line:?}");
            assert_eq!(arguments.log_level.as_deref(), Some("debug"), "{line:?}");
        }
    }

    #[test]
    fn a_folder_need_not_be_utf_8() {
        let raw = OsString::from_vec(b"/a\xff".to_vec());
        let arguments = parse([OsString::from("--key-folder"), raw.clone()]).unwrap();
        assert_eq!(arguments.folders.key, PathBuf::from(raw));
        let joined = OsString::from_vec(b"--key-folder=/a\xff".to_vec());
        assert_eq!(parse([joined]).unwrap(), arguments);
    }

    #[test]
    fn the_secret_commands_take_folders_on_either_side() {
        let set = read(&[
            "--key-folder",
            "/k",
            "secret",
            "set",
            "a.b",
            "--state-folder=/s",
        ]);
        let set = set.unwrap();
        assert_eq!(set.folders.key, PathBuf::from("/k"));
        assert_eq!(set.folders.state, PathBuf::from("/s"));
        let name = || "a.b".to_owned();
        assert_eq!(set.secret, Some(SecretCommand::Set { name: name() }));
        let removed = read(&["secret", "rm", "a.b"]).unwrap().secret;
        assert_eq!(removed, Some(SecretCommand::Remove { name: name() }));
        let listed = read(&["secret", "ls"]).unwrap().secret;
        assert_eq!(listed, Some(SecretCommand::List));
        let twice = read(&["--key-folder=/a", "secret", "--key-folder=/b", "ls"]).unwrap();
        assert_eq!(
            twice.folders.key,
            PathBuf::from("/b"),
            "the later one counts"
        );
    }

    #[test]
    fn after_two_dashes_everything_is_a_word() {
        let set = read(&["secret", "set", "--", "--help"]).unwrap().secret;
        let name = "--help".to_owned();
        assert_eq!(set, Some(SecretCommand::Set { name }));
        assert!(
            refused(&["--", "secret"]).contains("'secret'"),
            "no command"
        );
    }

    #[test]
    fn what_it_does_not_know_is_refused_by_name() {
        for (line, why) in [
            (&["--bogus"][..], "'--bogus'"),
            (&["--bogus=1"], "'--bogus'"),
            (&["-x"], "'-x'"),
            (&["bogus"], "'bogus'"),
            (&["secret"], "set, rm or ls"),
            (&["secret", "bogus"], "'bogus'"),
            (&["secret", "set"], "NAME"),
            (&["secret", "set", "a", "b"], "'b'"),
            (&["secret", "ls", "a"], "'a'"),
            (&["secret", "--log-level", "info", "ls"], "'--log-level'"),
            (&["secret", "--version"], "'--version'"),
            (&["help", "bogus"], "'bogus'"),
            (&["--state-folder"], "'--state-folder'"),
            (&["--state-folder="], "'--state-folder'"),
            (
                &["--state-folder", "--log-level", "info"],
                "'--state-folder'",
            ),
            (&["--log-level=a", "--log-level=b"], "multiple times"),
        ] {
            let said = refused(line);
            assert!(said.contains(why), "{line:?}: {said}");
        }
    }

    #[test]
    fn help_names_every_flag_and_command() {
        let help = asked(&["--help"]);
        assert_eq!(asked(&["-h"]), help);
        assert_eq!(asked(&["help"]), help);
        for (flag, default, _) in folders::FLAGS {
            assert!(help.contains(&format!("--{flag} <FOLDER>")), "{help}");
            assert!(help.contains(&format!("[default: {default}]")), "{help}");
        }
        assert!(help.contains("--log-level <LEVEL>"), "{help}");
        let set = asked(&["secret", "set", "--help"]);
        assert_eq!(asked(&["help", "secret", "set"]), set);
        assert_eq!(asked(&["secret", "help", "set"]), set);
        assert!(
            set.contains("Usage: bowerbird secret set [OPTIONS] <NAME>"),
            "{set}"
        );
        assert!(!set.contains("--log-level"), "it belongs to a start: {set}");
    }

    #[test]
    fn the_version_is_the_builds() {
        let version = format!("bowerbird {}\n", bowerbird_core::build::identity());
        assert_eq!(asked(&["--version"]), version);
        assert_eq!(asked(&["-V"]), version);
    }
}
