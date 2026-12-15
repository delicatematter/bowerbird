use std::fmt::Display;
use std::io;

use crate::plugin::container_reader::Unchecked;

/// Who must act when a finished Download's file fails to read: the one place a Processor
/// and Verify sort their read errors. The Matcher reads names only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blame {
    /// The bytes are wrong: cut short, damaged, not what the name says. Another Release may
    /// do better, so this one is refused, or an archive is left unread.
    Release,
    /// Bowerbird cannot read the file at all: not where the client says, a permission, the
    /// disk. Every other Release would fail the same way, so the Part needs help.
    Person,
}

impl Blame {
    /// A read that failed. A decoder reports damaged bytes as `InvalidInput` too (flate2's
    /// corrupt deflate stream); opening a real path almost never does.
    pub fn of_io(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::InvalidData
            | io::ErrorKind::InvalidInput => Self::Release,
            _ => Self::Person,
        }
    }

    /// A video the ContainerReader did not read.
    pub fn of_unchecked(why: Unchecked) -> Self {
        match why {
            Unchecked::CannotOpen => Self::Person,
            Unchecked::Disc
            | Unchecked::Container
            | Unchecked::Unreadable
            | Unchecked::Empty
            | Unchecked::CutShort => Self::Release,
        }
    }
}

/// A step's reason for a Download's file Bowerbird cannot read: `error` names the path, as
/// "reading <path>: <io error>".
pub fn cannot_read(error: &dyn Display) -> String {
    format!(
        "{error}; check the download client's path mapping, that its downloads folder is \
         mounted where Bowerbird runs, and that Bowerbird may read it"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blame_table() {
        use io::ErrorKind::*;
        for (kind, want) in [
            (NotFound, Blame::Person),
            (PermissionDenied, Blame::Person),
            (Other, Blame::Person),
            (Interrupted, Blame::Person),
            (UnexpectedEof, Blame::Release),
            (InvalidData, Blame::Release),
            (InvalidInput, Blame::Release),
        ] {
            assert_eq!(Blame::of_io(&io::Error::from(kind)), want, "{kind:?}");
        }
        // EIO, as a share that dropped gives it.
        assert_eq!(
            Blame::of_io(&io::Error::from_raw_os_error(5)),
            Blame::Person
        );
    }
}
