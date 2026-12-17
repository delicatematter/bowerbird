//! Which Bowerbird this binary is: what `system_info` and `--version` report.

use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Passed in rather than read from git: a dirty local tree would report a commit it does not
/// match. Cargo rebuilds when the variable changes.
pub const COMMIT: &str = match option_env!("BOWERBIRD_COMMIT") {
    Some(commit) => commit,
    None => "unknown",
};

static IDENTITY: LazyLock<String> = LazyLock::new(|| format!("{VERSION} ({COMMIT})"));

/// `0.1.0 (<commit>)`: two builds of one version with different code differ here (#2414).
pub fn identity() -> &'static str {
    &IDENTITY
}
