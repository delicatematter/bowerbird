//! The info hashes and the file list a torrent file carries, read from its bencoded `info`
//! dictionary.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use sha1::{Digest, Sha1};
use sha2::Sha256;

use crate::plugin::DownloadFile;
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
    /// torrent: no `info`, a dictionary repeating a key, or an `info` with neither `pieces` (v1)
    /// nor `meta version` 2.
    pub fn of(torrent: &[u8]) -> Option<Self> {
        let info = info(torrent)?;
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
    /// the torrent by.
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

/// The files a torrent holds, each path under its `name`: v1's `files` or `length`, else
/// v2's `file tree`. `None` when it is not a torrent, a file entry does not read, or the paths
/// come to more than [`MAX_PATH_BYTES`].
pub fn torrent_files(torrent: &[u8]) -> Option<Vec<DownloadFile>> {
    let info = info(torrent)?;
    let name = PathBuf::from(text(dict_value(info, b"name")?)?);
    let mut room = MAX_PATH_BYTES;
    if let Some(files) = dict_value(info, b"files") {
        let mut found = Vec::new();
        for file in items(files)? {
            room = room.checked_sub(name.as_os_str().len())?;
            let mut path = name.clone();
            for piece in items(dict_value(file, b"path")?)? {
                let piece = text(piece)?;
                room = room.checked_sub(piece.len() + 1)?;
                path.push(piece);
            }
            let bytes = int(dict_value(file, b"length")?)?;
            found.push(DownloadFile { path, bytes });
        }
        return Some(found);
    }
    if let Some(length) = dict_value(info, b"length") {
        let bytes = int(length)?;
        return Some(vec![DownloadFile { path: name, bytes }]);
    }
    let mut found = Vec::new();
    tree_files(
        dict_value(info, b"file tree")?,
        &name,
        0,
        &mut room,
        &mut found,
    )?;
    Some(found)
}

/// As [`torrent_files`]. `None` too where a download client could find other files in the same
/// torrent: a path part that is no plain name, a second name for a path, a file that is only
/// padding or a link, or two lists that differ.
pub fn unambiguous_torrent_files(torrent: &[u8]) -> Option<Vec<DownloadFile>> {
    let info = info(torrent)?;
    let second_name = |dict, key: &[u8], second: &[u8]| {
        dict_value(dict, second).is_some_and(|other| dict_value(dict, key) != Some(other))
    };
    if !plain_name(string(dict_value(info, b"name")?, 0)?.0)
        || second_name(info, b"name", b"name.utf-8")
        || !on_disk(info)
    {
        return None;
    }
    let (files, length) = (dict_value(info, b"files"), dict_value(info, b"length"));
    if files.is_some() && length.is_some() {
        return None;
    }
    for file in files.map_or(Some(Vec::new()), items)? {
        let path = items(dict_value(file, b"path")?)?;
        let plain = |part: &&[u8]| string(part, 0).is_some_and(|(part, _)| plain_name(part));
        if path.is_empty()
            || !path.iter().all(plain)
            || second_name(file, b"path", b"path.utf-8")
            || !on_disk(file)
        {
            return None;
        }
    }
    let listed = torrent_files(torrent)?;
    if let Some(tree) = dict_value(info, b"file tree") {
        // A torrent of one file has no folder: its tree holds just the file's name.
        let folder = match length {
            Some(_) => PathBuf::new(),
            None => PathBuf::from(text(dict_value(info, b"name")?)?),
        };
        let mut found = Vec::new();
        tree_files(tree, &folder, 0, &mut { MAX_PATH_BYTES }, &mut found)?;
        if !plain_tree(tree)? || found != listed {
            return None;
        }
    }
    Some(listed)
}

/// Whether `name` is one path part, which every reader takes as it is written.
fn plain_name(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..")
        && !name.contains(&b'/')
        && std::str::from_utf8(name).is_ok()
}

/// Whether a file entry is a file of its own: `attr` marks padding with `p` and a link with `l`.
fn on_disk(file: &[u8]) -> bool {
    let attr = dict_value(file, b"attr");
    dict_value(file, b"symlink path").is_none()
        && attr.is_none_or(|attr| {
            string(attr, 0).is_some_and(|(attr, _)| !attr.contains(&b'p') && !attr.contains(&b'l'))
        })
}

/// Whether every name in the v2 `file tree` is plain and every file one of its own.
fn plain_tree(tree: &[u8]) -> Option<bool> {
    for (key, value) in entries(tree)? {
        let plain = if key.is_empty() {
            on_disk(value)
        } else {
            plain_name(key) && plain_tree(value)?
        };
        if !plain {
            return Some(false);
        }
    }
    Some(true)
}

/// A v2 `file tree`: a folder maps names to folders, and a file is the entry under `""`.
fn tree_files(
    tree: &[u8],
    path: &std::path::Path,
    depth: usize,
    room: &mut usize,
    found: &mut Vec<DownloadFile>,
) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    for (key, value) in entries(tree)? {
        // Each entry copies the path so far, a folder's too.
        *room = room.checked_sub(path.as_os_str().len() + key.len() + 1)?;
        if key.is_empty() {
            let bytes = int(dict_value(value, b"length")?)?;
            let path = path.to_path_buf();
            found.push(DownloadFile { path, bytes });
        } else {
            let name = String::from_utf8_lossy(key);
            tree_files(value, &path.join(name.as_ref()), depth + 1, room, found)?;
        }
    }
    Some(())
}

/// A v1 torrent's pieces: one SHA-1 for each run of `piece_bytes` over its files, end to end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentPieces {
    piece_bytes: u64,
    hashes: Vec<[u8; 20]>,
}

impl TorrentPieces {
    /// `None` for a v2-only torrent, or one that does not read.
    pub fn of(torrent: &[u8]) -> Option<Self> {
        let info = info(torrent)?;
        let piece_bytes = int(dict_value(info, b"piece length")?)?;
        let (pieces, _) = string(dict_value(info, b"pieces")?, 0)?;
        let (hashes, rest) = pieces.as_chunks::<20>();
        (piece_bytes > 0 && rest.is_empty()).then(|| Self {
            piece_bytes,
            hashes: hashes.to_vec(),
        })
    }

    pub fn piece_bytes(&self) -> u64 {
        self.piece_bytes
    }

    /// The bytes of the pieces that touch a file not held: what a client has to download. `None`
    /// when `files` are not what the pieces were made of.
    pub fn to_fetch(&self, files: &[PieceFile]) -> Option<u64> {
        let total = self.total(files)?;
        let (mut at, mut counted, mut bytes) = (0, 0, 0);
        for file in files {
            let end = at + file.bytes;
            if file.held.is_none() && file.bytes > 0 {
                // A piece across two such files counts once.
                let first = (at / self.piece_bytes).max(counted);
                let after = end.div_ceil(self.piece_bytes);
                if first < after {
                    let stop = after.saturating_mul(self.piece_bytes).min(total);
                    bytes += stop - first * self.piece_bytes;
                    counted = after;
                }
            }
            at = end;
        }
        Some(bytes)
    }

    /// The size of `files` together, when it takes exactly these pieces.
    fn total(&self, files: &[PieceFile]) -> Option<u64> {
        let mut total: u64 = 0;
        for file in files {
            total = total.checked_add(file.bytes)?;
        }
        let pieces = total.div_ceil(self.piece_bytes);
        (usize::try_from(pieces) == Ok(self.hashes.len())).then_some(total)
    }

    /// Whether `files`, in the torrent's order, hold every piece but those that touch a file not
    /// held ([`Self::to_fetch`]). Reads each held one to its end; false once `stop` is set.
    pub fn held_by(&self, files: &[PieceFile], stop: &AtomicBool) -> io::Result<bool> {
        if self.total(files).is_none() {
            return Ok(false);
        }
        let mut hashes = self.hashes.iter();
        let mut piece = Sha1::new();
        let mut left = self.piece_bytes;
        // The piece being read lacks bytes, so nothing can prove it.
        let mut lacks = false;
        let mut buffer = vec![0; READ_BYTES];
        for file in files {
            let Some(path) = &file.held else {
                let mut bytes = file.bytes;
                if bytes > 0 {
                    piece.reset();
                }
                while bytes > 0 {
                    let step = bytes.min(left);
                    bytes -= step;
                    left -= step;
                    lacks = left > 0;
                    if left == 0 {
                        hashes.next();
                        left = self.piece_bytes;
                    }
                }
                continue;
            };
            let mut open = File::open(path)?;
            if open.metadata()?.len() != file.bytes {
                return Ok(false);
            }
            // Never past the listed size, in case the file grows.
            let mut unread = file.bytes;
            while unread > 0 {
                if stop.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let most = left.min(unread);
                let most = usize::try_from(most).map_or(READ_BYTES, |most| most.min(READ_BYTES));
                let read = open.read(&mut buffer[..most])?;
                if read == 0 {
                    return Ok(false);
                }
                piece.update(&buffer[..read]);
                left -= read as u64;
                unread -= read as u64;
                if left == 0 {
                    let hash = hashes.next();
                    let found = <[u8; 20]>::from(piece.finalize_reset());
                    if !std::mem::take(&mut lacks) && hash != Some(&found) {
                        return Ok(false);
                    }
                    left = self.piece_bytes;
                }
            }
        }
        let ended = left == self.piece_bytes || lacks;
        Ok(ended || hashes.next() == Some(&piece.finalize().into()))
    }
}

/// One file of a torrent as its pieces run over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceFile {
    pub bytes: u64,
    /// Where its bytes are on disk, if they are.
    pub held: Option<PathBuf>,
}

const READ_BYTES: usize = 1 << 20;

/// Every path repeats the torrent's name, so a long name times many files is far more than
/// the torrent file itself. A pack of 20,000 files at 200 bytes each needs a quarter of it.
const MAX_PATH_BYTES: usize = 16_000_000;

/// Deep enough for any real torrent, shallow enough that a hostile file cannot overflow
/// the stack.
const MAX_DEPTH: usize = 32;

/// The `info` dictionary. `None` when the torrent does not read to its end or a dictionary in
/// it repeats a key: another reader could take the other value.
fn info(torrent: &[u8]) -> Option<&[u8]> {
    skip(torrent, 0, 0)?;
    dict_value(torrent, b"info")
}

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

/// Each key of the dictionary `dict` with its value's raw bytes.
fn entries(dict: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    if dict.first() != Some(&b'd') {
        return None;
    }
    let mut found = Vec::new();
    let mut at = 1;
    while *dict.get(at)? != b'e' {
        let (key, value_start) = string(dict, at)?;
        let value_end = skip(dict, value_start, 0)?;
        found.push((key, dict.get(value_start..value_end)?));
        at = value_end;
    }
    Some(found)
}

/// The raw bytes of each item of the list `list`.
fn items(list: &[u8]) -> Option<Vec<&[u8]>> {
    if list.first() != Some(&b'l') {
        return None;
    }
    let mut found = Vec::new();
    let mut at = 1;
    while *list.get(at)? != b'e' {
        let end = skip(list, at, 0)?;
        found.push(list.get(at..end)?);
        at = end;
    }
    Some(found)
}

/// The byte string `value` as text; a name that is not UTF-8 keeps what reads.
fn text(value: &[u8]) -> Option<String> {
    let (bytes, _) = string(value, 0)?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn int(value: &[u8]) -> Option<u64> {
    std::str::from_utf8(value.strip_prefix(b"i")?.strip_suffix(b"e")?)
        .ok()?
        .parse()
        .ok()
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
        b'd' => {
            let mut keys = HashSet::new();
            let mut next = at + 1;
            while *data.get(next)? != b'e' {
                let (key, value) = string(data, next)?;
                if !keys.insert(key) {
                    return None;
                }
                next = skip(data, value, depth + 1)?;
            }
            Some(next + 1)
        }
        b'l' => {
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
    fn a_torrent_lists_its_files_under_its_name() {
        let names = |torrent: &[u8]| {
            let files = torrent_files(torrent).unwrap();
            (files.into_iter())
                .map(|file| (file.path.display().to_string(), file.bytes))
                .collect::<Vec<_>>()
        };
        let mut v1 =
            b"d5:filesld6:lengthi7e4:pathl8:Show.mkveed6:lengthi3e4:pathl6:Sample5:s.mkveee"
                .to_vec();
        v1.extend_from_slice(b"4:name4:Pack6:pieces20:");
        v1.extend_from_slice(&[0; 20]);
        v1.push(b'e');
        assert_eq!(
            names(&torrent(&v1)),
            [
                ("Pack/Show.mkv".to_owned(), 7),
                ("Pack/Sample/s.mkv".to_owned(), 3)
            ]
        );
        let single = b"d6:lengthi12e4:name5:a.mkv6:pieces0:e";
        assert_eq!(names(&torrent(single)), [("a.mkv".to_owned(), 12)]);
        let v2 = b"d9:file treed5:a.mkvd0:d6:lengthi5eee3:subd5:b.mkvd0:d6:lengthi6eeeee12:meta versioni2e4:name4:Packe";
        assert_eq!(
            names(&torrent(v2)),
            [
                ("Pack/a.mkv".to_owned(), 5),
                ("Pack/sub/b.mkv".to_owned(), 6)
            ]
        );
        assert_eq!(torrent_files(b"d4:infod4:name1:ae"), None);
        let deep = format!("d4:infod4:name1:a9:file tree{}", "d1:a".repeat(100));
        assert_eq!(torrent_files(deep.as_bytes()), None);
    }

    /// Each of these is `Pack/sub/a.mkv` to `torrent_files`, and other files to some client.
    #[test]
    fn a_torrent_another_reader_could_read_otherwise_is_ambiguous() {
        let multi = |file: &str, more: &str| {
            torrent(format!("d5:filesld6:lengthi7e{file}ee{more}6:pieces0:e").as_bytes())
        };
        let (path, name) = ("4:pathl3:sub5:a.mkve", "4:name4:Pack");
        let tree = |tree: &str| format!("9:file treed{tree}e{name}");
        let same_tree = "3:subd5:a.mkvd0:d6:lengthi7eeee";
        for (case, torrent, clear) in [
            ("plain", multi(path, name), true),
            (
                "the same twice",
                multi(
                    &format!("{path}10:path.utf-8l3:sub5:a.mkve"),
                    &format!("{name}10:name.utf-84:Pack"),
                ),
                true,
            ),
            ("executable", multi(&format!("4:attr1:x{path}"), name), true),
            ("the same tree", multi(path, &tree(same_tree)), true),
            ("a slash", multi("4:pathl9:sub/a.mkve", name), false),
            (
                "an empty part",
                multi("4:pathl3:sub0:5:a.mkve", name),
                false,
            ),
            ("a dot", multi("4:pathl3:sub1:.5:a.mkve", name), false),
            ("dots", multi("4:pathl3:sub2:..5:a.mkve", name), false),
            ("no path", multi("4:pathle", name), false),
            (
                "another path",
                multi(&format!("{path}10:path.utf-8l5:b.mkve"), name),
                false,
            ),
            (
                "another name",
                multi(path, &format!("{name}10:name.utf-84:Else")),
                false,
            ),
            ("a slash in the name", multi(path, "4:name5:Pack/"), false),
            ("no name", multi(path, "4:name0:"), false),
            ("padding", multi(&format!("4:attr1:p{path}"), name), false),
            ("a link", multi(&format!("4:attr2:xl{path}"), name), false),
            (
                "a link's target",
                multi(&format!("{path}12:symlink pathl1:be"), name),
                false,
            ),
            (
                "one file too",
                multi(path, &format!("6:lengthi7e{name}")),
                false,
            ),
            (
                "another tree",
                multi(path, &tree("5:b.mkvd0:d6:lengthi7eee")),
                false,
            ),
            (
                "a slash in the tree",
                multi(path, &tree("9:sub/a.mkvd0:d6:lengthi7eee")),
                false,
            ),
            (
                "padding in the tree",
                multi(path, &tree("3:subd5:a.mkvd0:d4:attr1:p6:lengthi7eeee")),
                false,
            ),
        ] {
            let files = unambiguous_torrent_files(&torrent);
            assert!(torrent_files(&torrent).is_some(), "{case}: reads");
            assert_eq!(files.is_some(), clear, "{case}");
        }
        let single = |more: &str| torrent(format!("d{more}6:lengthi7e4:name1:ae").as_bytes());
        assert!(unambiguous_torrent_files(&single("")).is_some());
        assert_eq!(unambiguous_torrent_files(&single("4:attr1:p")), None);
        for (case, tree, clear) in [
            ("the same file", "1:ad0:d6:lengthi7eee", true),
            ("another name", "1:bd0:d6:lengthi7eee", false),
            ("another size", "1:ad0:d6:lengthi8eee", false),
            ("a folder", "1:ad1:ad0:d6:lengthi7eeee", false),
            ("no name", "0:d6:lengthi7ee", false),
            (
                "a file more",
                "1:ad0:d6:lengthi7eee1:bd0:d6:lengthi7eee",
                false,
            ),
        ] {
            let files = unambiguous_torrent_files(&single(&format!("9:file treed{tree}e")));
            assert_eq!(files.is_some(), clear, "one file, {case}");
        }
    }

    /// Two files over three pieces, the second piece across both.
    #[test]
    fn only_the_very_same_bytes_hold_a_torrents_pieces() {
        let folder = tempfile::tempdir().unwrap();
        let (film, extra) = (b"0123456789".to_vec(), b"abcde".to_vec());
        let mut pieces = Vec::new();
        for piece in [film.as_slice(), &extra].concat().chunks(6) {
            pieces.extend_from_slice(&Sha1::digest(piece));
        }
        let torrent_of = |piece_bytes: &str, pieces: &[u8]| {
            let mut info = format!("d12:piece lengthi{piece_bytes}e6:pieces{}:", pieces.len());
            info.insert_str(1, "4:name4:Pack");
            let mut info = info.into_bytes();
            info.extend_from_slice(pieces);
            info.push(b'e');
            torrent(&info)
        };
        let pieces_of = |bytes: &[u8]| TorrentPieces::of(&torrent_of("6", bytes)).unwrap();
        let held = |film: &[u8], extra: &[u8], named: (u64, u64), pieces: &TorrentPieces| {
            let write = |name: &str, data: &[u8], bytes| {
                let path = folder.path().join(name);
                std::fs::write(&path, data).unwrap();
                let held = Some(path);
                PieceFile { bytes, held }
            };
            let files = [write("film", film, named.0), write("extra", extra, named.1)];
            pieces.held_by(&files, &AtomicBool::new(false)).unwrap()
        };
        let all = pieces_of(&pieces);
        let short = pieces_of(&pieces[..40]);
        let long = pieces_of(&[pieces.as_slice(), &[0; 20]].concat());
        for (case, film, extra, named, pieces, whole) in [
            (
                "the same",
                &b"0123456789"[..],
                &b"abcde"[..],
                (10, 5),
                &all,
                true,
            ),
            (
                "a byte in the first",
                b"x123456789",
                b"abcde",
                (10, 5),
                &all,
                false,
            ),
            (
                "a byte across both",
                b"0123456789",
                b"xbcde",
                (10, 5),
                &all,
                false,
            ),
            (
                "the last byte",
                b"0123456789",
                b"abcdx",
                (10, 5),
                &all,
                false,
            ),
            (
                "a file cut short",
                b"0123456789",
                b"abcd",
                (10, 5),
                &all,
                false,
            ),
            (
                "more files than pieces",
                b"0123456789",
                b"abcde",
                (10, 5),
                &short,
                false,
            ),
            (
                "more pieces than files",
                b"0123456789",
                b"abcde",
                (10, 5),
                &long,
                false,
            ),
        ] {
            assert_eq!(held(film, extra, named, pieces), whole, "{case}");
        }
        let gone = [PieceFile {
            held: Some(folder.path().join("gone")),
            bytes: 15,
        }];
        assert!(all.held_by(&gone, &AtomicBool::new(false)).is_err());
        for (piece_bytes, pieces) in [("0", &pieces[..]), ("6", &pieces[..30])] {
            assert_eq!(TorrentPieces::of(&torrent_of(piece_bytes, pieces)), None);
        }
    }

    /// The files of a torrent in order, a `-` before one not held, over pieces of 4 bytes. What is
    /// wrong is the byte at `wrong` of all of them end to end.
    #[test]
    fn only_the_pieces_that_touch_a_missing_file_are_left_to_fetch() {
        let folder = tempfile::tempdir().unwrap();
        for (case, files, wrong, to_fetch, held) in [
            ("nothing missing", &["aaaaaa", "bb"][..], None, 0, true),
            ("missing before", &["-aaaaaa", "bbbbbb"], None, 8, true),
            (
                "missing between",
                &["aaaaaa", "-bb", "cccccc"],
                None,
                4,
                true,
            ),
            ("missing after", &["aaaaaa", "-bb"], None, 4, true),
            (
                "missing at the short end",
                &["aaaaaaaa", "-b"],
                None,
                1,
                true,
            ),
            (
                "whole pieces missing",
                &["aaaaa", "-bbbbbbbb", "cccc"],
                None,
                12,
                true,
            ),
            (
                "two in one piece",
                &["aaaaa", "-b", "-c", "dddd"],
                None,
                4,
                true,
            ),
            ("two apart", &["-a", "bbbbbbbb", "-c"], None, 6, true),
            (
                "a tiny one between two parts",
                &["aaaaaa", "-b", "cccccc"],
                None,
                4,
                true,
            ),
            ("an empty one", &["aaa", "-", "bbbbb"], None, 0, true),
            ("every file missing", &["-aaaaaa", "-bb"], None, 8, true),
            (
                "a wrong byte beside an empty one",
                &["aaa", "-", "bbbbb"],
                Some(1),
                0,
                false,
            ),
            (
                "a wrong byte before the shared piece",
                &["aaaaaa", "-bb"],
                Some(3),
                4,
                false,
            ),
            (
                "a wrong byte in the shared piece",
                &["aaaaaa", "-bb"],
                Some(4),
                4,
                true,
            ),
            (
                "a wrong byte after it",
                &["-aa", "bbbbbb"],
                Some(4),
                4,
                false,
            ),
            (
                "a wrong byte in the short end",
                &["-aa", "bbbbb"],
                Some(6),
                4,
                false,
            ),
            (
                "a wrong byte in a short end shared",
                &["bbbbb", "-a"],
                Some(4),
                2,
                true,
            ),
        ] {
            let bytes = |file: &str| file.trim_start_matches('-').as_bytes().to_vec();
            let all: Vec<u8> = files.iter().flat_map(|file| bytes(file)).collect();
            let pieces = TorrentPieces {
                piece_bytes: 4,
                hashes: (all.chunks(4))
                    .map(|piece| Sha1::digest(piece).into())
                    .collect(),
            };
            let mut at = 0;
            let mut laid = Vec::new();
            for (number, file) in files.iter().enumerate() {
                let mut data = bytes(file);
                if let Some(wrong) = wrong.and_then(|wrong: usize| wrong.checked_sub(at))
                    && let Some(byte) = data.get_mut(wrong)
                {
                    *byte ^= 1;
                }
                at += data.len();
                let path = folder.path().join(number.to_string());
                std::fs::write(&path, &data).unwrap();
                laid.push(PieceFile {
                    bytes: data.len() as u64,
                    held: (!file.starts_with('-')).then_some(path),
                });
            }
            assert_eq!(pieces.to_fetch(&laid), Some(to_fetch), "{case}");
            let found = pieces.held_by(&laid, &AtomicBool::new(false)).unwrap();
            assert_eq!(found, held, "{case}");

            // Sizes the pieces were not made of, also past what a number can hold.
            for bytes in [100, u64::MAX] {
                let mut other = laid.clone();
                other.push(PieceFile { bytes, held: None });
                assert_eq!(pieces.to_fetch(&other), None, "{case}: {bytes} more");
                let found = pieces.held_by(&other, &AtomicBool::new(false)).unwrap();
                assert!(!found, "{case}: {bytes} more");
            }
        }
    }

    /// Under 1 MB of torrent whose paths would come to 100 MB, in v1 and in v2.
    #[test]
    fn a_file_list_past_the_path_cap_is_not_read() {
        let name = "a".repeat(100_000);
        for (count, read) in [(50, true), (1_000, false)] {
            let v1 = format!(
                "d4:infod5:filesl{}e4:name{}:{name}ee",
                "d6:lengthi1e4:pathl1:aee".repeat(count),
                name.len()
            );
            let tree: String = (0..count)
                .map(|n| format!("4:{n:04}d0:d6:lengthi1eee"))
                .collect();
            let v2 = format!("d4:infod9:file treed{tree}e4:name{}:{name}ee", name.len());
            for torrent in [v1, v2] {
                let files = torrent_files(torrent.as_bytes()).map(|files| files.len());
                assert_eq!(files, read.then_some(count));
            }
        }
    }

    #[test]
    fn a_torrent_with_a_repeated_key_is_refused() {
        for info in [
            "d6:lengthi1e4:name1:a4:name1:b6:pieces0:e",
            "d5:filesld6:lengthi1e6:lengthi2e4:pathl1:aeee4:name1:a6:pieces0:e",
            "d9:file treed1:ad0:d6:lengthi1eee1:ad0:d6:lengthi2eeee12:meta versioni2e4:name1:ae",
        ] {
            let torrent = torrent(info.as_bytes());
            assert_eq!(TorrentHashes::of(&torrent), None, "{info}");
            assert_eq!(torrent_files(&torrent), None, "{info}");
        }
        let info = "d6:lengthi1e4:name1:a6:pieces0:e";
        assert!(TorrentHashes::of(&torrent(info.as_bytes())).is_some());
        let twice = format!("d4:info{info}4:info{info}e");
        assert_eq!(TorrentHashes::of(twice.as_bytes()), None);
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
