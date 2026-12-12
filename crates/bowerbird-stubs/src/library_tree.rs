//! A library tree matching a generated catalogue: tiny Matroska files under a films Root
//! and a shows Root, named the ways real libraries are, plus some junk a scan should leave
//! unrecognised.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use jiff::civil::Date;

use crate::catalogue::{Catalogue, Episode, Film, Show, fold};
use crate::generated_catalogue::{GeneratedCatalogue, Rng};
use crate::mkv;

/// What [`write_library_tree`] wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibraryTree {
    /// Films and shows with a file in the tree: the Titles a scan adopts.
    pub films: u64,
    pub shows: u64,
    pub videos: u64,
    /// Files that are not a catalogue video: extras, samples, notes.
    pub junk: u64,
    /// The files' length; on disk each takes at least one filesystem block.
    pub bytes: u64,
}

/// Radarr's quality names and the picture size each claims.
const QUALITIES: &[(&str, &str, u32, u32)] = &[
    ("Bluray-1080p", "1080p.BluRay.x264", 1920, 1080),
    ("WEBDL-1080p", "1080p.WEB-DL.DDP5.1.H.264", 1920, 1080),
    ("WEBDL-720p", "720p.WEB-DL.DDP5.1.x264", 1280, 720),
    ("Remux-2160p", "2160p.UHD.BluRay.REMUX.HDR.HEVC", 3840, 2160),
    ("DVD", "DVDRip.x264", 720, 576),
];

const GROUPS: &[&str] = &["PLUME", "TWIG", "NESTLE", "MOSS", "BOWER"];

/// Writes the tree for `generated` as of `today` under `films` and `shows`, which are
/// created if missing. Files already there are overwritten, others left alone.
pub fn write_library_tree(
    generated: &GeneratedCatalogue,
    today: Date,
    films: &Path,
    shows: &Path,
) -> io::Result<LibraryTree> {
    let catalogue = generated.build(today);
    let mut writer = Writer {
        rng: Rng::new(generated.seed, 10),
        tree: LibraryTree::default(),
    };
    writer.films(&catalogue, films)?;
    writer.shows(&catalogue, shows)?;
    Ok(writer.tree)
}

struct Writer {
    rng: Rng,
    tree: LibraryTree,
}

/// A folder or file name: Radarr writes `: ` as ` - ` and drops what filesystems refuse.
fn safe(name: &str) -> String {
    name.replace(": ", " - ")
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect()
}

/// `Mañana: Silent River` → `Manana.Silent.River`, as scene names spell it. `&` → `and`
/// matches `bowerbird_core::comparable` and `catalogue::normalize`: change all three.
fn dotted(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let c = fold(c);
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if c == '&' {
            out.push_str("and");
        } else if (c.is_whitespace() || matches!(c, '-' | '.')) && !out.ends_with('.') {
            out.push('.');
        }
    }
    out.trim_matches('.').to_owned()
}

impl Writer {
    fn write(&mut self, path: &Path, bytes: &[u8], video: bool) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
        self.tree.bytes += bytes.len() as u64;
        if video {
            self.tree.videos += 1;
        } else {
            self.tree.junk += 1;
        }
        Ok(())
    }

    fn video(&mut self, path: &Path, minutes: u64, width: u32, height: u32) -> io::Result<()> {
        let bytes = mkv::tiny(Duration::from_secs(minutes * 60), width, height);
        self.write(path, &bytes, true)
    }

    fn films(&mut self, catalogue: &Catalogue, root: &Path) -> io::Result<()> {
        fs::create_dir_all(root)?;
        let mut named: HashMap<&str, u32> = HashMap::new();
        for film in &catalogue.films {
            *named.entry(film.title).or_default() += 1;
        }
        let on_disk = catalogue.films.iter().filter(|film| film.on_disk);
        for film in on_disk {
            self.film(root, film, named[film.title] > 1)?;
            self.tree.films += 1;
        }
        // What a scan should leave unrecognised or skip.
        self.write(&root.join(".DS_Store"), b"\0\0\0\x01Bud1", false)?;
        self.write(&root.join("Thumbs.db"), b"\0", false)?;
        self.write(&root.join("notes.txt"), b"films to rip\n", false)?;
        let home = mkv::tiny(Duration::from_secs(4 * 60), 1920, 1080);
        self.write(&root.join("VID_20190614_183022.mkv"), &home, false)?;
        self.write(&root.join("Holiday Videos/beach day.mkv"), &home, false)?;
        Ok(())
    }

    /// A title `shared` with another film always gets its year, or the two would write
    /// one path.
    fn film(&mut self, root: &Path, film: &Film, shared: bool) -> io::Result<()> {
        let (quality, scene, width, height) = *self.rng.pick(QUALITIES);
        let group = *self.rng.pick(GROUPS);
        let minutes = self.rng.between(85, 150);
        let name = safe(film.title);
        let year = film.year();
        let folder = format!("{name} ({year})");
        match self.rng.below(100) {
            96.. if shared => {
                let file = format!("{folder}/{folder}.mkv");
                self.video(&root.join(file), minutes, width, height)?;
            }
            // Radarr's own naming.
            0..=39 => {
                let file = format!("{folder}/{folder} [{quality}].mkv");
                self.video(&root.join(file), minutes, width, height)?;
            }
            40..=54 => {
                let file = format!("{folder}/{folder}.mkv");
                self.video(&root.join(file), minutes, width, height)?;
                self.write(
                    &root.join(format!("{folder}/movie.nfo")),
                    b"<movie/>\n",
                    false,
                )?;
            }
            // A scene release kept as downloaded.
            55..=76 => {
                let release = format!("{}.{year}.{scene}-{group}", dotted(film.title));
                let file = format!("{release}/{release}.mkv");
                self.video(&root.join(file), minutes, width, height)?;
                if self.rng.chance(30) {
                    let sample = mkv::tiny(Duration::from_secs(60), width, height);
                    let path = format!("{release}/Sample/{}-sample.mkv", release.to_lowercase());
                    self.write(&root.join(path), &sample, false)?;
                }
            }
            // Loose in the Root.
            77..=84 => {
                let file = format!("{folder}.mkv");
                self.video(&root.join(file), minutes, width, height)?;
            }
            // With extras beside it.
            85..=91 => {
                let file = format!("{folder}/{folder} [{quality}].mkv");
                self.video(&root.join(file), minutes, width, height)?;
                let extra = mkv::tiny(Duration::from_secs(6 * 60), width, height);
                let path = format!("{folder}/Featurettes/Making of {name}.mkv");
                self.write(&root.join(path), &extra, false)?;
            }
            // In pieces, each under `FEATURE_LENGTH`, so the scan joins them.
            92..=95 => {
                for piece in 1..=2 {
                    let file = format!("{folder}/{folder} - cd{piece}.mkv");
                    self.video(&root.join(file), minutes.min(118) / 2, width, height)?;
                }
            }
            // No year in the names: the container says.
            _ => {
                let bytes = mkv::tagged(
                    Duration::from_secs(minutes * 60),
                    width,
                    height,
                    film.title,
                    &[("DATE_RELEASED", &year.to_string())],
                );
                self.write(&root.join(format!("{name}/{name}.mkv")), &bytes, true)?;
            }
        }
        Ok(())
    }

    fn shows(&mut self, catalogue: &Catalogue, root: &Path) -> io::Result<()> {
        fs::create_dir_all(root)?;
        for show in &catalogue.shows {
            let mut episodes = show.seasons.iter().flat_map(|s| &s.episodes);
            if episodes.any(|e| e.on_disk) {
                let named_alike = catalogue.shows.iter().filter(|o| o.name == show.name);
                self.show(root, show, named_alike.count() > 1)?;
                self.tree.shows += 1;
            }
        }
        self.write(&root.join(".DS_Store"), b"\0\0\0\x01Bud1", false)?;
        self.write(&root.join("tv shows to find.txt"), b"\n", false)?;
        Ok(())
    }

    /// A name `shared` with another show always gets its year, as a person keeps two
    /// such shows apart.
    fn show(&mut self, root: &Path, show: &Show, shared: bool) -> io::Result<()> {
        let name = safe(show.name);
        // Some show folders carry no year, as Sonarr's default does not.
        let folder = if self.rng.chance(60) || shared {
            format!("{name} ({})", show.year())
        } else {
            name.clone()
        };
        let scene_style = self.rng.chance(25);
        let short_seasons = self.rng.chance(30);
        let (_, scene, width, height) = *self.rng.pick(QUALITIES);
        let group = *self.rng.pick(GROUPS);
        let minutes = self.rng.between(22, 60);
        for season in &show.seasons {
            let season_folder = if short_seasons {
                format!("{folder}/Season {}", season.number)
            } else {
                format!("{folder}/Season {:02}", season.number)
            };
            let mut episodes = season.episodes.iter().filter(|e| e.on_disk).peekable();
            while let Some(episode) = episodes.next() {
                // Now and then two episodes share a file.
                let next: Option<&Episode> = episodes
                    .next_if(|next| next.number == episode.number + 1 && self.rng.chance(2));
                let numbers = match next {
                    Some(next) => format!(
                        "S{:02}E{:02}-E{:02}",
                        episode.season, episode.number, next.number
                    ),
                    None => format!("S{:02}E{:02}", episode.season, episode.number),
                };
                let file = if scene_style {
                    format!("{}.{numbers}.{scene}-{group}.mkv", dotted(show.name))
                } else {
                    format!("{name} - {numbers} - {}.mkv", safe(&episode.name))
                };
                let path = root.join(format!("{season_folder}/{file}"));
                self.video(&path, minutes, width, height)?;
            }
        }
        if self.rng.chance(15) {
            let file = format!("{folder}/Specials/{name} - S00E01 - Behind the Scenes.mkv");
            self.video(&root.join(file), minutes, width, height)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_names_fold_accents_of_either_case() {
        assert_eq!(dotted("Été: Burning Hunter"), "Ete.Burning.Hunter");
        assert_eq!(dotted("Archive & Echo"), "Archive.and.Echo");
        assert_eq!(safe("Été: Burning Hunter"), "Été - Burning Hunter");
    }

    #[test]
    fn the_tree_holds_the_catalogue_on_disk_and_some_junk() {
        let dir = tempfile::tempdir().unwrap();
        let generated = GeneratedCatalogue {
            films: 40,
            shows: 6,
            ..GeneratedCatalogue::default()
        };
        let today: Date = "2026-12-11".parse().unwrap();
        let (films, shows) = (dir.path().join("films"), dir.path().join("shows"));
        let tree = write_library_tree(&generated, today, &films, &shows).unwrap();
        let catalogue = generated.build(today);
        let on_disk = catalogue.films.iter().filter(|f| f.on_disk).count() as u64;
        let episodes = catalogue
            .shows
            .iter()
            .flat_map(|s| &s.seasons)
            .flat_map(|s| &s.episodes)
            .filter(|e| e.on_disk)
            .count() as u64;
        // Pieces add a file, two-episode files take one away, specials add one.
        assert!(tree.videos >= on_disk, "{tree:?}");
        assert!(tree.videos <= on_disk * 2 + episodes + 6, "{tree:?}");
        assert!(tree.junk >= 7, "{tree:?}");
        assert!(
            tree.bytes < (tree.videos + tree.junk) * 1024,
            "tiny: {tree:?}"
        );
        let again = write_library_tree(&generated, today, &films, &shows).unwrap();
        assert_eq!(again, tree, "the same seed writes the same tree");
    }
}
