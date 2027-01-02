//! A film or show a scan found that no Title has. A scan lists it under one path, a film's file
//! or a show's folder, and only [`crate::unmatched::LibraryAdopt`] makes a Title of it.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::{
    ExternalIds, FileNumbering, Kind, LibraryPath, Numbering, ParsedRelease, PartNumber, Quality,
    Resolution, Revision,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::Identified;
use crate::media_file::{FoundEpisode, FoundFilm, FoundShow, Piece};

/// What the names on disk say a `not_imported` path is, as library_unmatched serves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundOnDisk {
    /// Film or show.
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// Read from the folder's name, or in or beside the file.
    pub ids: ExternalIds,
    pub files: u32,
    pub bytes: u64,
    /// Those of its files, highest first.
    pub resolutions: Vec<Resolution>,
    /// By season, 0 the specials. Episodes named by air date or absolute number are not in it.
    pub seasons: BTreeMap<u32, SeasonOnDisk>,
    /// The air dates episodes are named by.
    pub aired: BTreeSet<String>,
    /// The absolute numbers episodes are named by.
    pub absolute: BTreeSet<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SeasonOnDisk {
    pub episodes: u32,
    /// Their numbers.
    pub numbers: BTreeSet<u32>,
    pub bytes: u64,
    /// Those of its files, highest first.
    pub resolutions: Vec<Resolution>,
}

/// [`FoundOnDisk`] with its files, as stored for the import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredFound {
    kind: Kind,
    name: String,
    year: Option<u16>,
    ids: ExternalIds,
    numbering: Numbering,
    /// A film's in the order they play.
    files: Vec<StoredFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredFile {
    path: LibraryPath,
    bytes: u64,
    quality: Quality,
    revision: Revision,
    /// None for a film.
    parts: Vec<FileNumbering>,
}

impl StoredFound {
    pub(crate) fn film(film: FoundFilm) -> Self {
        let parsed = film.film.parsed;
        let first = Piece {
            path: film.path,
            bytes: film.bytes,
        };
        let files = std::iter::once(first).chain(film.pieces.into_iter().flatten());
        Self {
            kind: Kind::Film,
            name: film.film.name,
            year: Some(film.film.year),
            ids: film.folder_ids.unwrap_or(film.ids),
            numbering: Numbering::Seasons,
            files: files
                .map(|file| StoredFile {
                    path: file.path,
                    bytes: file.bytes,
                    quality: parsed.quality,
                    revision: parsed.revision,
                    parts: Vec::new(),
                })
                .collect(),
        }
    }

    /// `show` with none of its episodes yet.
    pub(crate) fn show(show: &FoundShow) -> Self {
        Self {
            kind: Kind::Show,
            name: show.name.clone(),
            year: show.year,
            ids: show.folder_ids.clone().unwrap_or_default(),
            numbering: show.numbering,
            files: Vec::new(),
        }
    }

    pub(crate) fn add(&mut self, episode: FoundEpisode) {
        self.files.push(StoredFile {
            path: episode.path,
            bytes: episode.bytes,
            quality: episode.quality,
            revision: episode.revision,
            parts: episode.parts,
        });
    }

    /// Adds the files another part of the same scan found.
    pub(crate) fn extend(&mut self, more: Self) {
        self.files.extend(more.files);
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// Whether what its names say `is_it` ([`bowerbird_titles::want::told_by_name`]).
    pub(crate) fn named(
        &self,
        is_it: impl Fn(Kind, &str, Option<u16>, &ExternalIds) -> bool,
    ) -> bool {
        is_it(self.kind, &self.name, self.year, &self.ids)
    }

    pub(crate) fn numbering(&self) -> Numbering {
        self.numbering
    }

    /// A film's files, in the order they play; `None` for a show.
    pub(crate) fn film_paths(&self) -> Option<Vec<LibraryPath>> {
        (self.kind == Kind::Film).then(|| self.paths().cloned().collect())
    }

    pub(crate) fn paths(&self) -> impl Iterator<Item = &LibraryPath> {
        self.files.iter().map(|file| &file.path)
    }

    /// Keeps the files `bytes_of` still finds, at the size it gives. A film short of one of
    /// its files keeps none.
    pub(crate) fn still_there(&mut self, bytes_of: impl Fn(&LibraryPath) -> Option<u64>) {
        let had = self.files.len();
        self.files.retain_mut(|file| {
            bytes_of(&file.path).is_some_and(|bytes| {
                file.bytes = bytes;
                true
            })
        });
        if self.kind == Kind::Film && self.files.len() < had {
            self.files.clear();
        }
    }

    /// Takes out the file at `path`, imported on its own; true once none is left.
    pub(crate) fn take_out(&mut self, path: &LibraryPath) -> bool {
        self.files.retain(|file| file.path != *path);
        self.files.is_empty()
    }

    /// As the scan found it, for `media_file::adopt`; a show's `folder` is its listed path.
    /// Any ids found count as the folder's: looked for by name again, it joins only a Title
    /// carrying them.
    pub(crate) fn into_found(self, folder: &LibraryPath) -> (Vec<FoundFilm>, Vec<FoundShow>) {
        let folder_ids = (self.ids != ExternalIds::default()).then(|| self.ids.clone());
        if self.kind == Kind::Show {
            let episodes = (self.files.into_iter())
                .map(|file| FoundEpisode {
                    path: file.path,
                    bytes: file.bytes,
                    parts: file.parts,
                    quality: file.quality,
                    revision: file.revision,
                })
                .collect();
            let show = FoundShow {
                folder: folder.clone(),
                numbering: self.numbering,
                name: self.name,
                year: self.year,
                folder_ids,
                episodes,
            };
            return (Vec::new(), vec![show]);
        }
        let mut files = self.files.into_iter();
        let Some(first) = files.next() else {
            return Default::default();
        };
        let pieces: Vec<Piece> = files
            .map(|file| Piece {
                path: file.path,
                bytes: file.bytes,
            })
            .collect();
        let film = FoundFilm {
            path: first.path,
            bytes: first.bytes,
            pieces: (!pieces.is_empty()).then_some(pieces),
            film: Identified {
                name: self.name,
                year: self.year.unwrap_or_default(),
                parsed: ParsedRelease {
                    quality: first.quality,
                    revision: first.revision,
                    ..ParsedRelease::default()
                },
            },
            ids: self.ids,
            folder_ids,
        };
        (vec![film], Vec::new())
    }

    pub(crate) fn served(&self) -> FoundOnDisk {
        let mut by_season: BTreeMap<u32, (BTreeSet<PartNumber>, Vec<&StoredFile>)> =
            BTreeMap::new();
        let mut aired = BTreeSet::new();
        let mut absolute = BTreeSet::new();
        for file in &self.files {
            for part in &file.parts {
                let at = match part {
                    FileNumbering::Numbered(at) => at,
                    FileNumbering::Aired(day) => {
                        aired.insert(day.clone());
                        continue;
                    }
                    FileNumbering::Absolute(number) => {
                        absolute.insert(*number);
                        continue;
                    }
                };
                let (episodes, files) = by_season.entry(at.season).or_default();
                episodes.insert(*at);
                if files.last().is_none_or(|last| last.path != file.path) {
                    files.push(file);
                }
            }
        }
        let seasons = (by_season.into_iter())
            .map(|(season, (episodes, files))| {
                let on_disk = SeasonOnDisk {
                    episodes: u32::try_from(episodes.len()).unwrap_or(u32::MAX),
                    numbers: episodes.iter().map(|at| at.number).collect(),
                    bytes: files.iter().map(|file| file.bytes).sum(),
                    resolutions: resolutions(files.into_iter()),
                };
                (season, on_disk)
            })
            .collect();
        FoundOnDisk {
            kind: self.kind,
            name: self.name.clone(),
            year: self.year,
            ids: self.ids.clone(),
            files: u32::try_from(self.files.len()).unwrap_or(u32::MAX),
            bytes: self.files.iter().map(|file| file.bytes).sum(),
            resolutions: resolutions(self.files.iter()),
            seasons,
            aired,
            absolute,
        }
    }
}

/// Each resolution `files` have, highest first.
fn resolutions<'a>(files: impl Iterator<Item = &'a StoredFile>) -> Vec<Resolution> {
    let mut found: Vec<Resolution> = files.filter_map(|file| file.quality.resolution).collect();
    found.sort_unstable_by(|a, b| b.cmp(a));
    found.dedup();
    found
}
