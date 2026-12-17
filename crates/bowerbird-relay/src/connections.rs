//! A bound on open connections, so silent ones cannot use up every file descriptor and stop
//! accept. A TLS handshake in progress counts from accept on. Who holds them is not known:
//! the relay keeps no network address, and a flood is for the service in front.

/// Assumes the deploy files' open-file limit of 65,536 and leaves 4,096 for cache files,
/// upstream connections and the metrics listener. Under a lower limit, such as a plain
/// `cargo run` or `docker run` with 1,024, descriptors run out before this bound does.
pub const TOTAL: usize = 65_536 - 4_096;
