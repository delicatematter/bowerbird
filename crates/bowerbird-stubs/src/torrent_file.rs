//! Torrent files for the Indexer Stubs to hand out and the torrent client Stub to read.
//! The magnet rides inside `info` as `x-magnet`, so the file list and packing reach the
//! client Stub as they do in a magnet; the id is the v1 info hash, as qBittorrent's is.

use std::fmt::Write as _;

use sha1::{Digest, Sha1};

use crate::magnet::Magnet;

const MAGNET_KEY: &[u8] = b"x-magnet";

/// A v1 torrent file for `magnet`, announcing to `announce` (where a private tracker puts
/// its passkey) when given.
pub(crate) fn torrent_file(magnet: &Magnet, announce: Option<&str>) -> Vec<u8> {
    let mut info = Vec::new();
    info.extend_from_slice(b"d");
    string(&mut info, b"length");
    int(&mut info, magnet.bytes.max(1));
    string(&mut info, b"name");
    string(&mut info, magnet.name.as_bytes());
    string(&mut info, b"piece length");
    int(&mut info, 1 << 18);
    string(&mut info, b"pieces");
    string(&mut info, &[0; 20]);
    string(&mut info, MAGNET_KEY);
    string(&mut info, magnet.link().as_bytes());
    info.extend_from_slice(b"e");

    let mut file = b"d".to_vec();
    if let Some(announce) = announce {
        string(&mut file, b"announce");
        string(&mut file, announce.as_bytes());
    }
    string(&mut file, b"info");
    file.extend_from_slice(&info);
    file.extend_from_slice(b"e");
    file
}

/// The magnet a [`torrent_file`] carries, its hash the file's v1 info hash.
pub(crate) fn magnet_of(torrent: &[u8]) -> Option<Magnet> {
    let info = dict_value(torrent, b"info")?;
    let link = std::str::from_utf8(string_value(dict_value(info, MAGNET_KEY)?)?).ok()?;
    let mut magnet = Magnet::parse(link)?;
    let mut hash = String::with_capacity(40);
    for byte in Sha1::digest(info) {
        let _ = write!(hash, "{byte:02x}");
    }
    magnet.hash = hash;
    Some(magnet)
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}

fn int(out: &mut Vec<u8>, n: u64) {
    out.extend_from_slice(format!("i{n}e").as_bytes());
}

/// The bytes of the value under `key` in the dictionary `dict` starts with.
fn dict_value<'a>(dict: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut at = 1;
    if dict.first() != Some(&b'd') {
        return None;
    }
    while dict.get(at)? != &b'e' {
        let key_end = value_end(dict, at, 0)?;
        let found = string_value(&dict[at..key_end])?;
        let end = value_end(dict, key_end, 0)?;
        if found == key {
            return Some(&dict[key_end..end]);
        }
        at = end;
    }
    None
}

fn string_value(value: &[u8]) -> Option<&[u8]> {
    let colon = value.iter().position(|&b| b == b':')?;
    Some(&value[colon + 1..])
}

/// Where the bencoded value at `at` ends. Only Stub files are read, but a depth bound
/// keeps a hostile one from overflowing the stack.
fn value_end(bytes: &[u8], at: usize, depth: usize) -> Option<usize> {
    if depth > 32 {
        return None;
    }
    match bytes.get(at)? {
        b'i' => Some(at + bytes[at..].iter().position(|&b| b == b'e')? + 1),
        b'l' | b'd' => {
            let mut next = at + 1;
            while bytes.get(next)? != &b'e' {
                next = value_end(bytes, next, depth + 1)?;
            }
            Some(next + 1)
        }
        b'0'..=b'9' => {
            let colon = at + bytes[at..].iter().position(|&b| b == b':')?;
            let len: usize = std::str::from_utf8(&bytes[at..colon]).ok()?.parse().ok()?;
            let end = colon + 1 + len;
            (end <= bytes.len()).then_some(end)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::magnet::Pack;

    #[test]
    fn a_torrent_file_carries_its_magnet_under_its_info_hash() {
        let files = vec!["Show.S01E01.1080p.WEB-TWIG.mkv".to_owned()];
        let magnet = Magnet::new("Show.S01.1080p.WEB-TWIG", 3 << 30, files, Pack::Rar);
        let file = torrent_file(&magnet, Some("http://t/announce/key"));
        let read = magnet_of(&file).unwrap();
        assert_ne!(read.hash, magnet.hash, "the info hash, not the name's");
        assert_eq!(read.hash.len(), 40);
        assert_eq!(
            Magnet {
                hash: magnet.hash.clone(),
                ..read
            },
            magnet
        );
        assert_eq!(magnet_of(b"d4:infoi1ee"), None);
    }
}
