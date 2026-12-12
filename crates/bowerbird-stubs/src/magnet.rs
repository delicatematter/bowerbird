//! The Indexer stub hands out magnets, and the torrent client stub reads back from one
//! the files to leave. The file list rides in `x.file`, BEP 9's room for experiments,
//! so neither stub keeps state about the other.

use std::fmt::Write as _;
use std::path::{Component, Path};
use std::time::Duration;

use sha1::{Digest, Sha1};
use url::form_urlencoded;

use crate::mkv;
use crate::rar::{self, RarMember};

const FILE: &str = "x.file";
const PACK: &str = "x.pack";

/// How a Download's videos arrive: loose, or in a stored RAR set as scene releases do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pack {
    #[default]
    Loose,
    Rar,
    /// A RAR set behind a password nobody has: what spam "releases" look like.
    EncryptedRar,
}

impl Pack {
    fn as_str(self) -> &'static str {
        match self {
            Self::Loose => "loose",
            Self::Rar => "rar",
            Self::EncryptedRar => "encrypted-rar",
        }
    }
}

/// How the torrent client stub mistreats a Release whose name ends in its group
/// (`-STALL`, `-NOSEEDS`, `-ERROR`, `-SAMPLE`, `-REJECT`), so Bowerbird's recovery can
/// be watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misbehaviour {
    /// Downloading forever, no data.
    Stall,
    /// Got some data, then lost its seeders: downloading forever, no progress.
    NoSeeds,
    /// qBittorrent's `error` state at once.
    Error,
    /// Completes with only a sample in it.
    Sample,
    /// Never added: `Fails.`, as for a torrent qBittorrent cannot read.
    Reject,
}

impl Misbehaviour {
    pub(crate) const ALL: [Self; 5] = [
        Self::Stall,
        Self::NoSeeds,
        Self::Error,
        Self::Sample,
        Self::Reject,
    ];

    pub fn group(self) -> &'static str {
        match self {
            Self::Stall => "STALL",
            Self::NoSeeds => "NOSEEDS",
            Self::Error => "ERROR",
            Self::Sample => "SAMPLE",
            Self::Reject => "REJECT",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|m| name.ends_with(&format!("-{}", m.group())))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Magnet {
    /// 40 lowercase hex characters, as qBittorrent reports `hash`.
    pub hash: String,
    pub name: String,
    /// `xl`, the Release's size as the Indexer gave it.
    pub bytes: u64,
    /// Video files to leave on completion; empty means one named after the Release.
    pub files: Vec<String>,
    pub pack: Pack,
}

impl Magnet {
    /// The hash is the name's SHA-1: the same Release always gets the same hash.
    pub fn new(name: &str, bytes: u64, files: Vec<String>, pack: Pack) -> Self {
        let mut hash = String::with_capacity(40);
        for byte in Sha1::digest(name.as_bytes()) {
            let _ = write!(hash, "{byte:02x}");
        }
        Self {
            hash,
            name: name.to_owned(),
            bytes,
            files,
            pack,
        }
    }

    pub fn link(&self) -> String {
        let mut query = form_urlencoded::Serializer::new(String::new());
        query.append_pair("dn", &self.name);
        query.append_pair("xl", &self.bytes.to_string());
        for file in &self.files {
            query.append_pair(FILE, file);
        }
        if self.pack != Pack::Loose {
            query.append_pair(PACK, self.pack.as_str());
        }
        format!("magnet:?xt=urn:btih:{}&{}", self.hash, query.finish())
    }

    pub fn parse(link: &str) -> Option<Self> {
        let query = link.trim().strip_prefix("magnet:?")?;
        let mut hash = None;
        let mut name = None;
        let mut bytes = 0;
        let mut files = Vec::new();
        let mut pack = Pack::Loose;
        for (key, value) in form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "xt" => {
                    let value = value.strip_prefix("urn:btih:")?;
                    if value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
                        hash = Some(value.to_ascii_lowercase());
                    }
                }
                "dn" => name = Some(value.into_owned()),
                "xl" => bytes = value.parse().unwrap_or(0),
                FILE => files.push(value.into_owned()),
                PACK => {
                    pack = [Pack::Rar, Pack::EncryptedRar]
                        .into_iter()
                        .find(|p| p.as_str() == value)
                        .unwrap_or_default();
                }
                _ => {}
            }
        }
        let hash = hash?;
        // The torrent client stub writes and deletes these under the save path.
        let one_name = |name: &str| {
            let mut components = Path::new(name).components();
            matches!(components.next(), Some(Component::Normal(_)))
                && components.next().is_none()
                && !name.contains(['/', '\\'])
        };
        if !name.as_deref().is_none_or(one_name) || !files.iter().all(|f| one_name(f)) {
            return None;
        }
        Some(Self {
            name: name.unwrap_or_else(|| hash.clone()),
            hash,
            bytes,
            files,
            pack,
        })
    }

    /// What completion leaves, relative to the save path: always in a folder named after
    /// the Release, as most torrents are.
    pub fn video_files(&self) -> Vec<String> {
        let files = if Misbehaviour::of(&self.name) == Some(Misbehaviour::Sample) {
            vec![format!("{}-sample.mkv", self.name)]
        } else if self.files.is_empty() {
            vec![format!("{}.mkv", self.name)]
        } else {
            self.files.clone()
        };
        files
            .into_iter()
            .map(|file| format!("{}/{file}", self.name))
            .collect()
    }

    /// What completion leaves, path and bytes: a tiny Matroska file per video whose
    /// picture size is the one its name claims, packed as `pack` says.
    pub fn payload(&self) -> Vec<(String, Vec<u8>)> {
        let videos: Vec<(String, Vec<u8>)> = self
            .video_files()
            .into_iter()
            .map(|path| {
                let bytes = tiny_video(&path);
                (path, bytes)
            })
            .collect();
        let encrypted = match self.pack {
            Pack::Loose => return videos,
            Pack::Rar => false,
            Pack::EncryptedRar => true,
        };
        let members: Vec<RarMember<'_>> = videos
            .iter()
            .map(|(path, bytes)| RarMember {
                name: path.rsplit('/').next().unwrap_or(path),
                bytes,
                encrypted,
            })
            .collect();
        let total: usize = videos.iter().map(|(_, bytes)| bytes.len()).sum();
        // Three volumes in the old `.rar`, `.r00`, `.r01` naming, as scene sets are.
        let volumes = rar::stored(&members, total.div_ceil(3));
        let stem = self.name.to_ascii_lowercase();
        volumes
            .into_iter()
            .enumerate()
            .map(|(index, bytes)| {
                let name = match index {
                    0 => format!("{stem}.rar"),
                    n => format!("{stem}.r{:02}", n - 1),
                };
                (format!("{}/{name}", self.name), bytes)
            })
            .collect()
    }
}

/// An episode runs 47 minutes, a film two hours; the picture is the resolution the name
/// claims, 1080p when it claims none.
fn tiny_video(path: &str) -> Vec<u8> {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let episode = EPISODE.is_match(&name);
    let minutes = if episode { 47 } else { 121 };
    let (width, height) = [
        ("2160p", (3840, 2160)),
        ("1080p", (1920, 1080)),
        ("720p", (1280, 720)),
        ("576p", (720, 576)),
        ("480p", (720, 480)),
    ]
    .into_iter()
    .find(|(tag, _)| name.contains(tag))
    .map_or((1920, 1080), |(_, size)| size);
    mkv::tiny(Duration::from_secs(minutes * 60), width, height)
}

static EPISODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    #[allow(clippy::expect_used, reason = "a constant pattern")]
    regex::Regex::new(r"s\d{1,3}e\d{1,4}| - \d{1,4}\b").expect("valid regex")
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_magnet_round_trips_with_its_files() {
        let files = vec![
            "Show.S01E01.1080p.BluRay.x264-TWIG.mkv".to_owned(),
            "Show.S01E02.1080p.BluRay.x264-TWIG.mkv".to_owned(),
        ];
        let magnet = Magnet::new("Show.S01.1080p.BluRay.x264-TWIG", 2 << 30, files, Pack::Rar);
        let parsed = Magnet::parse(&magnet.link()).unwrap();
        assert_eq!(parsed, magnet);
        assert_eq!(parsed.hash.len(), 40, "a v1 hash");
        assert_eq!(
            parsed.video_files()[1],
            "Show.S01.1080p.BluRay.x264-TWIG/Show.S01E02.1080p.BluRay.x264-TWIG.mkv"
        );
    }

    #[test]
    fn without_files_one_is_named_after_the_release() {
        let magnet =
            Magnet::parse(&Magnet::new("Dune.2021.1080p", 0, Vec::new(), Pack::Loose).link())
                .unwrap();
        assert_eq!(
            magnet.video_files(),
            ["Dune.2021.1080p/Dune.2021.1080p.mkv"]
        );
        assert!(
            Magnet::parse("magnet:?dn=no-hash").is_none(),
            "needs a hash"
        );
    }

    #[test]
    fn a_packed_magnet_leaves_rar_volumes() {
        let magnet = Magnet::new(
            "Alien.1979.1080p.BluRay.x264-PLUME",
            0,
            Vec::new(),
            Pack::Rar,
        );
        let names: Vec<String> = magnet.payload().into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "Alien.1979.1080p.BluRay.x264-PLUME/alien.1979.1080p.bluray.x264-plume.rar",
                "Alien.1979.1080p.BluRay.x264-PLUME/alien.1979.1080p.bluray.x264-plume.r00",
                "Alien.1979.1080p.BluRay.x264-PLUME/alien.1979.1080p.bluray.x264-plume.r01",
            ]
        );
    }

    #[test]
    fn a_name_that_leaves_its_folder_is_refused() {
        let hash = "0".repeat(40);
        for dn in ["..", "a/b", "/etc", "a%5Cb"] {
            let link = format!("magnet:?xt=urn:btih:{hash}&dn={dn}");
            assert!(Magnet::parse(&link).is_none(), "dn={dn}");
        }
        let link = format!("magnet:?xt=urn:btih:{hash}&dn=ok&x.file=..%2F.zshrc");
        assert!(Magnet::parse(&link).is_none(), "x.file");
    }
}
