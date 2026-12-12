//! Episodes: each Part of a show is one video file.

use bowerbird_core::FileNumbering;
use bowerbird_core::plugin::{DownloadFile, FileMatch, Matcher, Parser};
use bowerbird_core::{Kind, ParsedRelease, Part, PartNumber, Title};
use bowerbird_parser::ShowParser;

use crate::film_matcher::{FilmMatcher, Unmatchable, is_video};

/// Gives each Part the largest video whose name holds its season and number, or its air
/// date. A lone video for a lone Part is taken whatever its name says: a single-episode
/// download often names only the show.
#[derive(Debug, Clone, Copy, Default)]
pub struct EpisodeMatcher;

impl EpisodeMatcher {
    /// The Parts a file in a show's Library folder holds, from its parsed name. `season`
    /// is the season folder it sits in; the name's own season wins. Absolute numbers count
    /// only for anime: elsewhere a bare number is too often something else.
    pub fn identify(
        &self,
        kind: Kind,
        season: Option<u32>,
        parsed: &ParsedRelease,
    ) -> Result<Vec<FileNumbering>, Unmatchable> {
        let season = parsed.seasons.first().copied().or(season);
        if let (Some(season), false) = (season, parsed.numbers.is_empty()) {
            let numbered = |number| FileNumbering::Numbered(PartNumber { season, number });
            return Ok(parsed.numbers.iter().copied().map(numbered).collect());
        }
        if let Some(date) = &parsed.air_date {
            return Ok(vec![FileNumbering::Aired(date.clone())]);
        }
        if kind == Kind::Anime && !parsed.absolute_numbers.is_empty() {
            let absolute = parsed.absolute_numbers.iter().copied();
            return Ok(absolute.map(FileNumbering::Absolute).collect());
        }
        Err(Unmatchable::NoEpisode)
    }
}

impl Matcher for EpisodeMatcher {
    fn match_files(&self, _: &Title, parts: &[Part], files: &[DownloadFile]) -> Vec<FileMatch> {
        let videos: Vec<&DownloadFile> = files.iter().filter(|f| is_video(&f.path)).collect();
        if let ([part], [video]) = (parts, videos.as_slice()) {
            return vec![FileMatch {
                path: video.path.clone(),
                part_id: part.id.clone(),
            }];
        }
        let named: Vec<(&DownloadFile, ParsedRelease)> = videos
            .iter()
            .map(|file| {
                let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                (*file, ShowParser.parse(&name))
            })
            .collect();
        let mut matches = Vec::new();
        for part in parts {
            let holding = named.iter().filter(|(_, parsed)| {
                let numbered = part.season.is_some_and(|s| parsed.seasons.contains(&s))
                    && part.number.is_some_and(|n| parsed.numbers.contains(&n));
                let aired = parsed.air_date.is_some() && parsed.air_date == part.release_dates.air;
                numbered || aired
            });
            if let Some((file, _)) = holding.max_by_key(|(file, _)| file.bytes) {
                matches.push(FileMatch {
                    path: file.path.clone(),
                    part_id: part.id.clone(),
                });
            }
        }
        matches
    }
}

/// `FilmMatcher` for a film, `EpisodeMatcher` for every show Kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct KindMatcher;

impl Matcher for KindMatcher {
    fn match_files(&self, title: &Title, parts: &[Part], files: &[DownloadFile]) -> Vec<FileMatch> {
        match title.kind {
            Kind::Film => FilmMatcher.match_files(title, parts, files),
            Kind::Show | Kind::DailyShow | Kind::Anime => {
                EpisodeMatcher.match_files(title, parts, files)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{ExternalIds, PartState};

    use super::*;

    fn part_id(n: i64) -> PartId {
        format!("part_{n:017}").parse().unwrap()
    }

    fn part(id: i64, season: u32, number: u32) -> Part {
        Part {
            id: part_id(id),
            title_id: TitleId::generate(),
            state: PartState::Missing,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
        }
    }

    fn file(path: &str, bytes: u64) -> DownloadFile {
        DownloadFile {
            path: PathBuf::from(path),
            bytes,
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
        }
    }

    fn matched(parts: &[Part], files: &[DownloadFile]) -> Vec<(i64, String)> {
        let found = KindMatcher.match_files(&title(), parts, files);
        found
            .into_iter()
            .map(|m| {
                let number = m.part_id.as_str().trim_start_matches("part_").parse();
                (number.unwrap(), m.path.display().to_string())
            })
            .collect()
    }

    #[test]
    fn matches_episodes_by_their_numbers() {
        let lone = [
            file("/dl/x/sample.mkv", 1),
            file("/dl/x/severance.mkv", 100),
        ];
        assert_eq!(
            matched(&[part(1, 1, 1)], &lone),
            [(1, "/dl/x/severance.mkv".to_owned())],
            "one Part, one video: whatever its name"
        );
        let two = [
            file("/dl/S01/Severance.S01E01.1080p.mkv", 100),
            file("/dl/S01/Severance.S01E02.1080p.mkv", 90),
        ];
        assert_eq!(
            matched(&[part(2, 1, 2)], &two),
            [(2, "/dl/S01/Severance.S01E02.1080p.mkv".to_owned())]
        );
        assert_eq!(matched(&[part(3, 2, 1)], &two), [], "no file holds S02E01");
    }
}
