//! The Indexer stub hands out magnets, and the torrent client stub reads back from one
//! the files to leave. The file list rides in `x.file`, BEP 9's room for experiments,
//! so neither stub keeps state about the other.

use std::fmt::Write as _;
use std::path::{Component, Path};

use sha1::{Digest, Sha1};
use url::form_urlencoded;

const FILE: &str = "x.file";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Magnet {
    /// 40 lowercase hex characters, as qBittorrent reports `hash`.
    pub hash: String,
    pub name: String,
    /// `xl`, the Release's size as the Indexer gave it.
    pub bytes: u64,
    /// Video files to leave on completion; empty means one named after the Release.
    pub files: Vec<String>,
}

impl Magnet {
    /// The hash is the name's SHA-1: the same Release always gets the same hash.
    pub fn new(name: &str, bytes: u64, files: Vec<String>) -> Self {
        let mut hash = String::with_capacity(40);
        for byte in Sha1::digest(name.as_bytes()) {
            let _ = write!(hash, "{byte:02x}");
        }
        Self {
            hash,
            name: name.to_owned(),
            bytes,
            files,
        }
    }

    pub fn link(&self) -> String {
        let mut query = form_urlencoded::Serializer::new(String::new());
        query.append_pair("dn", &self.name);
        query.append_pair("xl", &self.bytes.to_string());
        for file in &self.files {
            query.append_pair(FILE, file);
        }
        format!("magnet:?xt=urn:btih:{}&{}", self.hash, query.finish())
    }

    pub fn parse(link: &str) -> Option<Self> {
        let query = link.trim().strip_prefix("magnet:?")?;
        let mut hash = None;
        let mut name = None;
        let mut bytes = 0;
        let mut files = Vec::new();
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
        })
    }

    /// What completion leaves, relative to the save path: always in a folder named after
    /// the Release, as most torrents are.
    pub fn video_files(&self) -> Vec<String> {
        let files = if self.files.is_empty() {
            vec![format!("{}.mkv", self.name)]
        } else {
            self.files.clone()
        };
        files
            .into_iter()
            .map(|file| format!("{}/{file}", self.name))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_magnet_round_trips_with_its_files() {
        let files = vec![
            "Show.S01E01.1080p.BluRay.x264-TWIG.mkv".to_owned(),
            "Show.S01E02.1080p.BluRay.x264-TWIG.mkv".to_owned(),
        ];
        let magnet = Magnet::new("Show.S01.1080p.BluRay.x264-TWIG", 2 << 30, files);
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
        let magnet = Magnet::parse(&Magnet::new("Dune.2021.1080p", 0, Vec::new()).link()).unwrap();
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
