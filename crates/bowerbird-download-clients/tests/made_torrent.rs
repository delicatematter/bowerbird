//! Torrents of made-up bytes, for the clients run against a real program.
#![allow(dead_code, reason = "each test program uses part of it")]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use bowerbird_core::id::{ReleaseId, TrackerId};
use bowerbird_core::{Access, DownloadLink, ExternalIds, Release};
use sha1::{Digest, Sha1};
use sha2::Sha256;

pub const PIECE: usize = 16_384;

pub fn bytes(seed: &str, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 20);
    let mut block = Sha1::digest(seed.as_bytes());
    while out.len() < len {
        out.extend_from_slice(&block);
        block = Sha1::digest(block);
    }
    out.truncate(len);
    out
}

fn string(text: &[u8]) -> Vec<u8> {
    let mut out = format!("{}:", text.len()).into_bytes();
    out.extend_from_slice(text);
    out
}

/// A trackerless single-file torrent, its `info` keys in bencode's order. Hybrid needs
/// `data` within one 16 KiB block, whose SHA-256 is then the v2 pieces root.
pub fn torrent(name: &str, data: &[u8], hybrid: bool) -> Vec<u8> {
    let length = format!("i{}e", data.len()).into_bytes();
    let pieces: Vec<u8> = data.chunks(PIECE).flat_map(Sha1::digest).collect();
    let mut info = b"d".to_vec();
    if hybrid {
        assert!(data.len() <= PIECE, "one block");
        let mut leaf = b"d0:d6:length".to_vec();
        leaf.extend_from_slice(&length);
        leaf.extend_from_slice(b"11:pieces root");
        leaf.extend_from_slice(&string(&Sha256::digest(data)));
        leaf.extend_from_slice(b"ee");
        info.extend_from_slice(b"9:file treed");
        info.extend_from_slice(&string(name.as_bytes()));
        info.extend_from_slice(&leaf);
        info.push(b'e');
    }
    info.extend_from_slice(b"6:length");
    info.extend_from_slice(&length);
    if hybrid {
        info.extend_from_slice(b"12:meta versioni2e");
    }
    info.extend_from_slice(b"4:name");
    info.extend_from_slice(&string(name.as_bytes()));
    info.extend_from_slice(format!("12:piece lengthi{PIECE}e6:pieces").as_bytes());
    info.extend_from_slice(&string(&pieces));
    info.push(b'e');
    let mut torrent = b"d4:info".to_vec();
    torrent.extend_from_slice(&info);
    torrent.push(b'e');
    torrent
}

/// `torrent` as another Tracker has it: a `source` of its own, so another info hash over the same
/// file.
pub fn also_on(source: &str, torrent: &[u8]) -> Vec<u8> {
    let info = torrent.strip_suffix(b"ee").unwrap();
    let source = format!("6:source{}:{source}ee", source.len());
    [info, source.as_bytes()].concat()
}

pub fn release() -> Release {
    Release {
        id: ReleaseId::of(&TrackerId::new("live"), "live"),
        tracker_id: TrackerId::new("live"),
        name: "live".into(),
        link: DownloadLink::marked("http://tracker/live.torrent", &Access::default()),
        bytes: None,
        seeders: None,
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        category_language: None,
        added_dub: None,
        category: None,
        site_id: None,
    }
}
