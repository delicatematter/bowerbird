//! The info hashes a torrent file carries, read from its bencoded `info` dictionary.

use sha1::{Digest, Sha1};
use sha2::Sha256;

use crate::release::InfoHash;

/// A v1 torrent has a SHA-1 info hash, a v2 one a SHA-256 info hash, a hybrid both. The
/// v2 hash is held cut to 20 bytes, as libtorrent and qBittorrent show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorrentHashes {
    V1(InfoHash),
    V2(InfoHash),
    Hybrid { v1: InfoHash, v2: InfoHash },
}

impl TorrentHashes {
    /// Hashes the `info` dictionary exactly as the file holds it. `None` when it is not a
    /// torrent: no `info`, or one with neither `pieces` (v1) nor `meta version` 2.
    pub fn of(torrent: &[u8]) -> Option<Self> {
        let info = dict_value(torrent, b"info")?;
        let v2 = (dict_value(info, b"meta version") == Some(b"i2e")).then(|| {
            let digest = Sha256::digest(info);
            let mut cut = [0; 20];
            cut.copy_from_slice(&digest[..20]);
            InfoHash::from(cut)
        });
        let v1 = dict_value(info, b"pieces")
            .map(|_| InfoHash::from(<[u8; 20]>::from(Sha1::digest(info))));
        match (v1, v2) {
            (Some(v1), Some(v2)) => Some(Self::Hybrid { v1, v2 }),
            (Some(v1), None) => Some(Self::V1(v1)),
            (None, Some(v2)) => Some(Self::V2(v2)),
            (None, None) => None,
        }
    }

    /// The v2 hash where there is one: libtorrent's `get_best`, the id qBittorrent lists
    /// the torrent by (#457).
    pub fn best(&self) -> &InfoHash {
        match self {
            Self::V1(hash) | Self::V2(hash) | Self::Hybrid { v2: hash, .. } => hash,
        }
    }

    /// A listed hash is 40 hex digits: v1 or cut v2.
    pub fn matches(&self, listed: &InfoHash) -> bool {
        match self {
            Self::V1(hash) | Self::V2(hash) => hash == listed,
            Self::Hybrid { v1, v2 } => v1 == listed || v2 == listed,
        }
    }
}

/// Deep enough for any real torrent, shallow enough that a hostile file cannot overflow
/// the stack.
const MAX_DEPTH: usize = 32;

/// The raw bytes of `wanted`'s value in the dictionary `dict`.
fn dict_value<'a>(dict: &'a [u8], wanted: &[u8]) -> Option<&'a [u8]> {
    if dict.first() != Some(&b'd') {
        return None;
    }
    let mut at = 1;
    while dict.get(at) != Some(&b'e') {
        let (key, value_start) = string(dict, at)?;
        let value_end = skip(dict, value_start, 0)?;
        if key == wanted {
            return dict.get(value_start..value_end);
        }
        at = value_end;
    }
    None
}

/// A byte string at `at`: its contents and the index after it.
fn string(data: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let colon = at + data.get(at..)?.iter().position(|&b| b == b':')?;
    let len: usize = std::str::from_utf8(&data[at..colon]).ok()?.parse().ok()?;
    let end = colon.checked_add(1)?.checked_add(len)?;
    Some((data.get(colon + 1..end)?, end))
}

/// The index after the value at `at`.
fn skip(data: &[u8], at: usize, depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    match data.get(at)? {
        b'i' => Some(at + data.get(at..)?.iter().position(|&b| b == b'e')? + 1),
        b'l' | b'd' => {
            let mut next = at + 1;
            while *data.get(next)? != b'e' {
                next = skip(data, next, depth + 1)?;
            }
            Some(next + 1)
        }
        b'0'..=b'9' => string(data, at).map(|(_, end)| end),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent(info: &[u8]) -> Vec<u8> {
        let mut torrent = b"d4:info".to_vec();
        torrent.extend_from_slice(info);
        torrent.push(b'e');
        torrent
    }

    fn hash(hex: &str) -> InfoHash {
        hex.parse().unwrap()
    }

    #[test]
    fn a_v1_torrent_hashes_the_info_bytes_as_written() {
        let mut info = b"d6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
        info.extend_from_slice(&[0; 20]);
        info.push(b'e');
        let mut torrent = b"d8:announce14:http://t.local7:comment3:hi!4:info".to_vec();
        torrent.extend_from_slice(&info);
        torrent.extend_from_slice(b"3:zzzli1eee");
        // Computed independently with Python's hashlib over `info`.
        let v1 = hash("1a3c30ac00d8304cde81bb6bdc5679b22ccfd8c8");
        assert_eq!(TorrentHashes::of(&torrent), Some(TorrentHashes::V1(v1)));
    }

    #[test]
    fn a_v2_torrent_is_known_by_its_cut_sha256() {
        let info = b"d12:meta versioni2e4:name5:a.mkv12:piece lengthi16384ee";
        let full = Sha256::digest(info);
        let cut: String = full[..20].iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            TorrentHashes::of(&torrent(info)),
            Some(TorrentHashes::V2(hash(&cut)))
        );
    }

    #[test]
    fn a_hybrid_matches_either_hash_and_is_best_known_by_v2() {
        let mut info = b"d12:meta versioni2e4:name5:a.mkv6:pieces20:".to_vec();
        info.extend_from_slice(&[0; 20]);
        info.push(b'e');
        let hybrid = TorrentHashes::of(&torrent(&info)).unwrap();
        let TorrentHashes::Hybrid { v1, v2 } = &hybrid else {
            panic!("not read as a hybrid: {hybrid:?}");
        };
        assert!(hybrid.matches(v1) && hybrid.matches(v2));
        assert_eq!(hybrid.best(), v2);
        assert!(!hybrid.matches(&hash("000102030405060708090a0b0c0d0e0f10111213")));
    }

    #[test]
    fn rejects_broken_or_hostile_torrents() {
        assert_eq!(TorrentHashes::of(b"<html>not a torrent</html>"), None);
        assert_eq!(TorrentHashes::of(b"d4:infod4:name"), None);
        assert_eq!(TorrentHashes::of(b"d4:info99999999999999999999999:x"), None);
        let v1_without_pieces = b"d4:infod4:name5:a.mkvee";
        assert_eq!(TorrentHashes::of(v1_without_pieces), None);
        let deep = format!("d4:info{}", "l".repeat(10_000));
        assert_eq!(TorrentHashes::of(deep.as_bytes()), None);
    }
}
