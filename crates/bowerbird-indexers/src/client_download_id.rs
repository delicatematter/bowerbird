//! The id qBittorrent gives a torrent, which its 5.0 and 5.1 add call does not answer
//! with, so Bowerbird works it out before adding. A v1 torrent's id is its info hash. A
//! v2 or hybrid torrent's is its SHA-256 info hash cut to 20 bytes (libtorrent's
//! `get_best`), and `torrents/info?hashes=` finds it by nothing else: seen on 5.3.1.
//! Transmission and Deluge answer with their own id, so there this only checks what the link gave.
//! rTorrent knows a torrent by its v1 info hash alone, a hybrid too, and answers an add with
//! nothing.

use std::collections::BTreeSet;

use bowerbird_core::plugin::{ClientDownloadId, FetchedLink, TorrentFile};
use bowerbird_core::{InfoHash, OperationError, TorrentHashes};
use url::form_urlencoded;

/// From `xt=urn:btmh:1220…` (v2) before `xt=urn:btih:` (v1, hex or base32), as a hybrid
/// magnet carries both. `None` when it has neither.
pub(crate) fn from_magnet(magnet: &str) -> Option<ClientDownloadId> {
    let topics = topics(magnet)?;
    // `1220` is a sha2-256 multihash, the only kind a v2 torrent has.
    let v2 = topics.iter().find_map(|pair| {
        let hex = pair.strip_prefix("xt=urn:btmh:1220")?;
        let rest = hex.get(40..)?;
        if rest.len() != 24 || !rest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        hex[..40].parse::<InfoHash>().ok().map(Into::into)
    });
    v2.or_else(|| v1_of(&topics))
}

/// Its v1 info hash; `None` for one with only a v2 hash.
pub(crate) fn v1_from_magnet(magnet: &str) -> Option<ClientDownloadId> {
    v1_of(&topics(magnet)?)
}

/// Each id a client can know it by, for [`bowerbird_core::plugin::DownloadClient::ids_of`]: v1
/// first.
pub(crate) fn all_of(fetched: &FetchedLink) -> Vec<ClientDownloadId> {
    let (best, v1) = match fetched {
        FetchedLink::Magnet(magnet) => (
            from_magnet(magnet.expose()),
            v1_from_magnet(magnet.expose()),
        ),
        FetchedLink::Torrent(torrent) => (from_torrent(&torrent.0), v1_from_torrent(&torrent.0)),
    };
    let best = best.filter(|best| v1.as_ref() != Some(best));
    v1.into_iter().chain(best).collect()
}

fn topics(magnet: &str) -> Option<Vec<String>> {
    let query = magnet.strip_prefix("magnet:?")?;
    // `:` may arrive percent-encoded.
    let decoded = |pair: &str| pair.replace("%3A", ":").replace("%3a", ":");
    Some(query.split('&').map(decoded).collect())
}

fn v1_of(topics: &[String]) -> Option<ClientDownloadId> {
    (topics.iter()).find_map(|pair| v1_hash(pair.strip_prefix("xt=urn:btih:")?))
}

/// In hex or base32.
fn v1_hash(value: &str) -> Option<ClientDownloadId> {
    if let Ok(hash) = value.parse::<InfoHash>() {
        return Some(hash.into());
    }
    if value.len() != 32 {
        return None;
    }
    let bytes = <[u8; 20]>::try_from(base32(value)?.as_slice()).ok()?;
    Some(InfoHash::from(bytes).into())
}

/// Whether a magnet names more than one v1 torrent, in any spelling a client may read
/// (`xt.1=`, `XT=`, percent-encoded): which one the client takes is not known before the add.
pub(crate) fn names_two(magnet: &str) -> bool {
    let query = magnet.split_once('?').map_or("", |(_, query)| query);
    let query = query.replace(';', "&");
    let hashes: BTreeSet<String> = form_urlencoded::parse(query.as_bytes())
        .filter_map(|(name, value)| {
            let name = name.to_ascii_lowercase();
            if name != "xt" && !name.starts_with("xt.") {
                return None;
            }
            let value = value.trim().to_ascii_lowercase();
            let hash = value.strip_prefix("urn:btih:")?;
            Some(v1_hash(hash).map_or_else(|| hash.to_owned(), |id| id.to_string()))
        })
        .collect();
    hashes.len() > 1
}

/// What `read` makes of a torrent file: hashing one of many MB is CPU work.
pub(crate) async fn reading<T: Send + 'static>(
    torrent: &TorrentFile,
    read: impl FnOnce(&[u8]) -> T + Send + 'static,
) -> Result<T, OperationError> {
    let torrent = torrent.clone();
    bowerbird_core::blocking(move || read(&torrent.0)).await
}

pub(crate) fn from_torrent(torrent: &[u8]) -> Option<ClientDownloadId> {
    TorrentHashes::of(torrent).map(|hashes| hashes.best().clone().into())
}

/// Its v1 info hash; `None` for a v2-only one too.
pub(crate) fn v1_from_torrent(torrent: &[u8]) -> Option<ClientDownloadId> {
    match TorrentHashes::of(torrent)? {
        TorrentHashes::V1(v1) | TorrentHashes::Hybrid { v1, .. } => Some(v1.into()),
        TorrentHashes::V2(_) => None,
    }
}

/// RFC 4648 base32, upper or lower case, no padding: 32 characters to 20 bytes.
fn base32(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 5 / 8);
    let mut buffer: u64 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        let value = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u64::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bowerbird_core::FilledLink;
    use bowerbird_core::plugin::TorrentFile;

    const HEX: &str = "000102030405060708090a0b0c0d0e0f10111213";

    fn id(hex: &str) -> Option<ClientDownloadId> {
        Some(ClientDownloadId::new(hex))
    }

    /// `hybrid.torrent`, the `hash` qBittorrent 5.3.1 listed it under, and its v1 hash,
    /// which `torrents/info?hashes=` did not find it by.
    const HYBRID_ID: &str = "602f7198cfee101a40796987732d1c833e1118c3";
    const HYBRID_V2: &str = "602f7198cfee101a40796987732d1c833e1118c3f05ec6cfbfb073eae733741d";
    const HYBRID_V1: &str = "47e8a054d3445a93326b108bc638bd214459bee6";

    fn recorded(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/qbittorrent/recorded-5.3.1/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(path).unwrap()
    }

    #[test]
    fn magnet_in_hex_or_base32() {
        let hex = format!("magnet:?dn=a&xt=urn:btih:{}&tr=x", HEX.to_uppercase());
        assert_eq!(from_magnet(&hex), id(HEX));
        let base32 = "magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT";
        assert_eq!(from_magnet(base32), id(HEX));
        let encoded = format!("magnet:?xt=urn%3Abtih%3A{HEX}");
        assert_eq!(from_magnet(&encoded), id(HEX));
    }

    #[test]
    fn a_hybrid_magnet_is_known_by_its_v2_hash() {
        let hybrid = format!("magnet:?xt=urn:btih:{HYBRID_V1}&xt=urn:btmh:1220{HYBRID_V2}");
        assert_eq!(from_magnet(&hybrid), id(HYBRID_ID));
        let v2_only = format!("magnet:?xt=urn:btmh:1220{}", HYBRID_V2.to_uppercase());
        assert_eq!(from_magnet(&v2_only), id(HYBRID_ID));
    }

    #[test]
    fn a_v1_hash_is_found_beside_a_v2_one_and_never_made_of_it() {
        let v2 = format!("xt=urn:btmh:1220{HYBRID_V2}");
        let hybrid = format!("magnet:?{v2}&xt=urn:btih:{HYBRID_V1}");
        assert_eq!(v1_from_magnet(&hybrid), id(HYBRID_V1));
        assert_eq!(v1_from_magnet(&format!("magnet:?{v2}")), None);
        assert_eq!(v1_from_torrent(&recorded("hybrid.torrent")), id(HYBRID_V1));
        let v2_only = b"d4:infod12:meta versioni2e4:name1:aee";
        assert!(from_torrent(v2_only).is_some());
        assert_eq!(v1_from_torrent(v2_only), None);
    }

    #[test]
    fn a_magnet_names_one_v1_hash() {
        let one = format!("magnet:?xt=urn:btih:{HEX}");
        for (rest, two) in [
            (String::new(), false),
            (format!("&dn=xt=urn:btih:{HYBRID_V1}"), false),
            (format!("&xt=urn:btih:{}", HEX.to_uppercase()), false),
            (
                "&xt.2=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT".into(),
                false,
            ),
            (format!("&xt=urn:btmh:1220{HYBRID_V2}"), false),
            (format!("&xt=urn:btih:{HYBRID_V1}"), true),
            (format!("&xt.1=urn:btih:{HYBRID_V1}"), true),
            (format!("&XT=URN:BTIH:{HYBRID_V1}"), true),
            (format!(";xt=urn:btih:{HYBRID_V1}"), true),
            (format!("&%78t=urn%3Abt%69h%3a{HYBRID_V1}"), true),
        ] {
            assert_eq!(names_two(&format!("{one}{rest}")), two, "{rest}");
        }
    }

    #[test]
    fn the_v1_hash_comes_first_and_names_the_folder() {
        let magnet =
            |topics: &str| FetchedLink::Magnet(FilledLink::received(format!("magnet:?{topics}")));
        let (v1, v2) = (
            format!("xt=urn:btih:{HYBRID_V1}"),
            format!("xt=urn:btmh:1220{HYBRID_V2}"),
        );
        let torrent = |bytes: &[u8]| FetchedLink::Torrent(TorrentFile(bytes.to_vec()));
        let v2_only = b"d4:infod12:meta versioni2e4:name1:aee";
        let v2_id = from_torrent(v2_only).unwrap();
        for (case, fetched, ids) in [
            ("v1", magnet(&v1), vec![HYBRID_V1]),
            (
                "hybrid",
                magnet(&format!("{v2}&{v1}")),
                vec![HYBRID_V1, HYBRID_ID],
            ),
            ("v2", magnet(&v2), vec![HYBRID_ID]),
            ("no hash", magnet("dn=a"), vec![]),
            (
                "hybrid file",
                torrent(&recorded("hybrid.torrent")),
                vec![HYBRID_V1, HYBRID_ID],
            ),
            ("v2 file", torrent(v2_only), vec![v2_id.as_str()]),
        ] {
            let ids: Vec<_> = ids.into_iter().map(ClientDownloadId::new).collect();
            assert_eq!(all_of(&fetched), ids, "{case}");
        }
    }

    #[test]
    fn magnet_without_a_whole_hash() {
        assert_eq!(from_magnet("magnet:?xt=urn:btmh:1220abcd"), None);
        assert_eq!(from_magnet("https://example.org/a.torrent"), None);
    }

    #[test]
    fn a_hybrid_torrent_is_known_by_its_truncated_v2_hash() {
        let listed: serde_json::Value =
            serde_json::from_slice(&recorded("torrents_info_hybrid.json")).unwrap();
        assert_eq!(listed[0]["hash"], HYBRID_ID, "the id qBittorrent lists");
        let hybrid = recorded("hybrid.torrent");
        assert_eq!(from_torrent(&hybrid), id(HYBRID_ID));
        let hashes = TorrentHashes::of(&hybrid).unwrap();
        assert!(
            hashes.matches(&HYBRID_V1.parse().unwrap()),
            "listed by its v1 hash"
        );
        assert!(
            hashes.matches(&HYBRID_ID.parse().unwrap()),
            "listed by its cut v2 hash"
        );
    }
}
