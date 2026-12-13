//! A core dump would write every Secret's plaintext to disk.

use std::io;

use rustix::process::{Resource, Rlimit, setrlimit};

/// Core dumps off for good: the hard limit falls too. On Linux the process is also made
/// not dumpable, since a core pattern that pipes to a handler ignores the limit.
pub fn forbid_core_dumps() -> io::Result<()> {
    setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )?;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_zero_and_stays() {
        forbid_core_dumps().unwrap();
        let limit = rustix::process::getrlimit(Resource::Core);
        assert_eq!((limit.current, limit.maximum), (Some(0), Some(0)));
        // Root may raise a hard limit.
        if !rustix::process::geteuid().is_root() {
            let raise = Rlimit {
                current: Some(1),
                maximum: Some(1),
            };
            assert!(setrlimit(Resource::Core, raise).is_err());
        }
    }
}
