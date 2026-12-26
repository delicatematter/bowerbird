//! Text to and from a download client.

pub(crate) fn base64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// `said`, unless it is empty or quotes a link, which could carry a passkey.
pub(crate) fn printable(said: &str) -> Option<&str> {
    let quotes = said.contains("://") || said.contains("magnet:");
    (!said.is_empty() && !quotes).then_some(said)
}
