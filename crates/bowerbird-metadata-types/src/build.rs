//! Which Bowerbird, or which relay, this binary is: what `system_info`, `--version` and `/about` state.

use std::fmt;
use std::sync::OnceLock;

/// The version and commit this process states, with the strings built from them.
struct Build {
    version: String,
    commit: String,
    identity: String,
    user_agent: String,
}

impl Build {
    fn new(version: Option<&str>, commit: Option<&str>) -> Self {
        let version = match version {
            Some(version) if !version.is_empty() => version,
            _ => concat!(env!("CARGO_PKG_VERSION"), "+unstamped"),
        };
        let commit = commit.unwrap_or("unknown");
        Self {
            version: version.to_owned(),
            commit: commit.to_owned(),
            identity: format!("{version} ({commit})"),
            user_agent: format!(
                "bowerbird/{version} (+https://github.com/delicatematter/bowerbird)"
            ),
        }
    }
}

static BUILD: OnceLock<Build> = OnceLock::new();

/// Called once, first thing in a binary's `main`, with what CI handed the compiler as
/// `BOWERBIRD_VERSION` and `BOWERBIRD_COMMIT`. Only that binary's crate reads them at build time,
/// so a changed stamp recompiles it and nothing below it; nothing reads a version at run time.
/// Without a version it is `Cargo.toml`'s `X.Y.0` marked `+unstamped`, which orders as `X.Y.0`.
/// The commit is passed in rather than read from git: a dirty local tree would report a commit
/// it does not match. A call after the first, or after a read, changes nothing.
pub fn stamp(version: Option<&str>, commit: Option<&str>) {
    let _ = BUILD.set(Build::new(version, commit));
}

fn build() -> &'static Build {
    BUILD.get_or_init(|| Build::new(None, None))
}

/// The one version every place states.
pub fn version() -> &'static str {
    &build().version
}

pub fn commit() -> &'static str {
    &build().commit
}

/// `0.1.7 (<commit>)`: two builds of one version with different code differ here (#2414).
pub fn identity() -> &'static str {
    &build().identity
}

/// Every request Bowerbird makes names it and its version; a relay reads it back with
/// [`Version::of_agent`].
pub fn user_agent() -> &'static str {
    &build().user_agent
}

/// A version as it orders, e.g. against a relay's minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Version {
    /// `MAJOR.MINOR.PATCH`. A pre-release or build suffix (`-dev`, `+unstamped`) is dropped:
    /// it orders with its release.
    pub fn parse(text: &str) -> Option<Self> {
        let core = text.trim().split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
        let version = Self {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
        };
        parts.next().is_none().then_some(version)
    }

    /// From a `User-Agent`; `None` unless it names Bowerbird and a version.
    pub fn of_agent(agent: &str) -> Option<Self> {
        let rest = agent.strip_prefix("bowerbird/")?;
        Self::parse(rest.split(' ').next()?)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl serde::Serialize for Version {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Version {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not MAJOR.MINOR.PATCH"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #2577: a build with nothing handed in says so, and shows no count it does not know.
    #[test]
    fn a_build_with_no_version_handed_in_states_it_is_unstamped() {
        assert_eq!(
            Build::new(None, None).version,
            concat!(env!("CARGO_PKG_VERSION"), "+unstamped")
        );
        assert_eq!(
            Build::new(Some(""), None).version,
            Build::new(None, None).version
        );
        assert_eq!(Build::new(None, None).commit, "unknown");
        assert_eq!(
            Build::new(Some("0.1.7"), Some("abc")).identity,
            "0.1.7 (abc)"
        );
        assert!(env!("CARGO_PKG_VERSION").ends_with(".0"));
        assert_eq!(
            Version::parse(&Build::new(None, None).version),
            Version::parse(env!("CARGO_PKG_VERSION")),
            "an unstamped build orders as its X.Y.0"
        );
    }

    #[test]
    fn a_suffix_orders_with_its_release_and_an_agent_names_its_version() {
        assert_eq!(Version::parse("0.1.0+unstamped"), Version::parse("0.1.0"));
        assert_eq!(Version::parse("0.1.0+branch"), Version::parse("0.1.0"));
        assert!(Version::parse("0.1.1210") > Version::parse("0.1.9"));
        assert!(Version::parse("0.2.0") > Version::parse("0.1.1210"));
        assert_eq!(Version::parse("0.1"), None);
        assert_eq!(Version::parse("0.1.0.4"), None);
        assert_eq!(
            Version::of_agent(&Build::new(Some("0.1.7"), None).user_agent),
            Version::parse("0.1.7")
        );
        assert_eq!(Version::of_agent("curl/8.0"), None);
    }
}
