//! The name and year a Title's video files give, for when its folder's name finds nothing.

use std::path::Path;

use bowerbird_core::plugin::Parser;
use bowerbird_core::title::comparable;
use bowerbird_core::{Kind, ParsedRelease};
use bowerbird_profiles::parser::{FilmParser, ShowParser};

/// What the names of a Title's video files say it is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesName {
    /// Every file that gives a name gives this one. `year` only when every file that
    /// gives a year gives the same one.
    One { name: String, year: Option<u16> },
    /// Files give different names, as a folder holding two shows: each name once, the most
    /// common first.
    Several(Vec<String>),
    /// No file gives a name.
    Nothing,
}

/// The name and year the files at `paths` give. Only the file name is read, never a folder.
/// One file that disagrees makes it `Several`: a wrong Title is worse than asking.
pub fn files_name<'a>(kind: Kind, paths: impl IntoIterator<Item = &'a str>) -> FilesName {
    let parsed: Vec<ParsedRelease> = paths
        .into_iter()
        .filter_map(|path| Path::new(path).file_name()?.to_str())
        .map(|file| {
            if kind.is_show() {
                ShowParser.parse_file(file)
            } else {
                FilmParser.parse_file(file)
            }
        })
        .collect();
    of_parsed(&parsed)
}

/// [`files_name`] over file names already parsed.
pub(crate) fn of_parsed<'a>(parsed: impl IntoIterator<Item = &'a ParsedRelease>) -> FilesName {
    // (comparable name, name as the first file gave it, files, years given)
    let mut names: Vec<(String, String, usize, Vec<u16>)> = Vec::new();
    for parsed in parsed {
        let Some(name) = parsed.title().map(str::trim).filter(|n| !n.is_empty()) else {
            continue;
        };
        let key = comparable(name);
        if key.is_empty() {
            continue;
        }
        let at = match names.iter().position(|(k, ..)| *k == key) {
            Some(at) => at,
            None => {
                names.push((key, name.to_owned(), 0, Vec::new()));
                names.len() - 1
            }
        };
        let entry = &mut names[at];
        entry.2 += 1;
        entry.3.extend(parsed.year);
    }
    match names.as_mut_slice() {
        [] => FilesName::Nothing,
        [(_, name, _, years)] => {
            // Adjacent repeats only, which is enough: any disagreement leaves two entries.
            years.dedup();
            let year = match years.as_slice() {
                [year] => Some(*year),
                _ => None,
            };
            FilesName::One {
                name: std::mem::take(name),
                year,
            }
        }
        several => {
            several.sort_by_key(|(_, _, files, _)| std::cmp::Reverse(*files));
            FilesName::Several(
                several
                    .iter_mut()
                    .map(|e| std::mem::take(&mut e.1))
                    .collect(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str, year: Option<u16>) -> FilesName {
        FilesName::One {
            name: name.into(),
            year,
        }
    }

    #[test]
    fn reads_the_name_and_year_the_files_agree_on() {
        let cases: [(Kind, &[&str], FilesName); 7] = [
            (
                Kind::Show,
                &[
                    "Copper Street/Season 01/Copper.Street.2005.S01E01.720p.HDTV.x264-GRP.mkv",
                    "Copper Street/Season 01/Copper.Street.2005.S01E02.720p.HDTV.x264-GRP.mkv",
                ],
                one("Copper Street", Some(2005)),
            ),
            (
                Kind::Show,
                &[
                    "Lantern Files/Season 1/The Lantern Files - S01E01 - Pilot.mkv",
                    "Lantern Files/Season 1/The.Lantern.Files.S01E02.1080p.WEB-DL.mkv",
                ],
                one("The Lantern Files", None),
            ),
            (
                Kind::Film,
                &["Night Raid 2 ()/Night Raid Second Strike (2024).mkv"],
                one("Night Raid Second Strike", Some(2024)),
            ),
            (
                Kind::Show,
                &[
                    "Mixed/Copper.Street.2005.S01E01.mkv",
                    "Mixed/Harbour.Lights.S01E01.mkv",
                    "Mixed/Harbour.Lights.S01E02.mkv",
                ],
                FilesName::Several(vec!["Harbour Lights".into(), "Copper Street".into()]),
            ),
            (
                Kind::Show,
                &[
                    "Depot/The.Depot.2015.S01E01.mkv",
                    "Depot/The.Depot.2016.S02E01.mkv",
                ],
                one("The Depot", None),
            ),
            (Kind::Show, &["Depot/S01E01.mkv"], FilesName::Nothing),
            (Kind::Show, &[], FilesName::Nothing),
        ];
        for (kind, paths, expected) in cases {
            assert_eq!(
                files_name(kind, paths.iter().copied()),
                expected,
                "{paths:?}"
            );
        }
    }
}
